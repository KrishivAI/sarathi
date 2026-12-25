// SPDX-License-Identifier: Apache-2.0
//! [`AgentBuilder`]: a session's [`Driver`] from a model, a system prompt and tools, with safe defaults.

use std::fmt;
use std::sync::Arc;

use sarathi_context::ContextProfile;
use sarathi_core::driver::{
    DenyAsks, Driver, DriverConfig, DriverError, Handle, ModelCaller, PermissionHost, Spill,
};
use sarathi_core::gate::EvidenceKinds;
use sarathi_core::toolbox::{BadSchema, PlanNameTaken, ToolboxTools};
use sarathi_core::{Completion, Limits, ModelProfile};
use sarathi_log::{LogStore, MemoryStore, SessionId};
use sarathi_tools::{Hook, Hooks, Mode, Policy, Rule, Scope, Tool, ToolError, ToolSet, Toolbox};

/// The driver an [`AgentBuilder`] builds.
pub type Agent<C, T = ToolSet, S = MemoryStore, P = DenyAsks> = Driver<S, C, ToolboxTools<T>, P>;

/// Why an [`AgentBuilder`] built nothing.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// A tool could not be added (its name is taken).
    #[error(transparent)]
    Tool(ToolError),
    /// A tool's input schema is not usable.
    #[error(transparent)]
    Schema(#[from] BadSchema),
    /// A tool has the name of the completion gate's plan tool.
    #[error(transparent)]
    PlanName(#[from] PlanNameTaken),
    /// The completion gate was asked for, and no tool gives evidence, so no plan could ever be met.
    #[error("the completion gate needs a tool that gives evidence (`ToolSpec::evidence`)")]
    NoEvidence,
    /// The session could not be started or resumed.
    #[error(transparent)]
    Driver(#[from] DriverError),
}

/// What has the last word on a finish.
enum Finish {
    /// The model does.
    Model,
    /// The gate over the tools' evidence.
    Gate,
    /// The host's own check.
    Host(Arc<dyn Completion>),
}

/// The settings whose types do not change with the builder's.
struct Settings {
    system: Box<str>,
    mode: Mode,
    rules: Vec<(Scope, Rule)>,
    hooks: Hooks,
    profile: ModelProfile,
    limits: Limits,
    context: Option<ContextProfile>,
    spill: Option<Spill>,
    finish: Finish,
    /// The first tool that could not be added, reported by the build.
    bad_tool: Option<ToolError>,
}

/// Builds a session's [`Driver`] from a model, a system prompt and tools.
///
/// The defaults are the careful ones: the log is kept in memory, the mode is [`Mode::Default`] (a call that is not
/// read-only is asked about), and every ask is refused ([`DenyAsks`]). A host opens up what it means to, with
/// [`rule`](Self::rule), [`mode`](Self::mode) or [`permissions`](Self::permissions).
///
/// [`build`](Self::build) starts a session, [`resume`](Self::resume) goes on with one from the store. Both return the
/// driver itself, so nothing of its API is hidden.
#[must_use = "a builder does nothing until `build` or `resume`"]
pub struct AgentBuilder<C, T = ToolSet, S = MemoryStore, P = DenyAsks> {
    caller: C,
    toolbox: T,
    store: S,
    permissions: P,
    settings: Settings,
}

impl<C, T, S, P> fmt::Debug for AgentBuilder<C, T, S, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentBuilder")
            .field("mode", &self.settings.mode)
            .field("limits", &self.settings.limits)
            .finish_non_exhaustive()
    }
}

impl<C: ModelCaller> AgentBuilder<C> {
    /// An agent on `caller` with the system prompt `system` and no tools yet ([`tool`](Self::tool) adds them).
    pub fn new(caller: C, system: impl Into<Box<str>>) -> Self {
        AgentBuilder::with_toolbox(caller, system, ToolSet::new())
    }
}

impl<C: ModelCaller, T: Toolbox> AgentBuilder<C, T> {
    /// An agent whose tools are the host's own `toolbox`.
    pub fn with_toolbox(caller: C, system: impl Into<Box<str>>, toolbox: T) -> Self {
        AgentBuilder {
            caller,
            toolbox,
            store: MemoryStore::default(),
            permissions: DenyAsks,
            settings: Settings {
                system: system.into(),
                mode: Mode::Default,
                rules: Vec::new(),
                hooks: Hooks::new(),
                profile: ModelProfile::native(),
                limits: Limits::default(),
                context: None,
                spill: None,
                finish: Finish::Model,
                bad_tool: None,
            },
        }
    }
}

impl<C, S, P> AgentBuilder<C, ToolSet, S, P> {
    /// Adds a tool. A name already taken is reported by the build.
    pub fn tool(mut self, tool: impl Tool + 'static) -> Self {
        if let Err(e) = self.toolbox.add(tool) {
            self.settings.bad_tool.get_or_insert(e);
        }
        self
    }
}

impl<C, T, S, P> AgentBuilder<C, T, S, P> {
    /// Keeps the session log in `store`.
    pub fn store<S2: LogStore>(self, store: S2) -> AgentBuilder<C, T, S2, P> {
        AgentBuilder {
            caller: self.caller,
            toolbox: self.toolbox,
            store,
            permissions: self.permissions,
            settings: self.settings,
        }
    }

    /// Sends asks to `host`.
    pub fn permissions<P2: PermissionHost>(self, host: P2) -> AgentBuilder<C, T, S, P2> {
        AgentBuilder {
            caller: self.caller,
            toolbox: self.toolbox,
            store: self.store,
            permissions: host,
            settings: self.settings,
        }
    }

    /// The permission mode.
    pub fn mode(mut self, mode: Mode) -> Self {
        self.settings.mode = mode;
        self
    }

    /// Adds a permission rule.
    pub fn rule(mut self, scope: Scope, rule: Rule) -> Self {
        self.settings.rules.push((scope, rule));
        self
    }

    /// Adds a hook. Hooks run in the order they were added. A stop hook can send the model back to work when it wants
    /// to end the run.
    pub fn hook(mut self, hook: Arc<dyn Hook>) -> Self {
        self.settings.hooks.add(hook);
        self
    }

    /// How the model's steps are read ([`ModelProfile::native`] unless set).
    pub fn profile(mut self, profile: ModelProfile) -> Self {
        self.settings.profile = profile;
        self
    }

    /// The limits every turn runs under.
    pub fn limits(mut self, limits: Limits) -> Self {
        self.settings.limits = limits;
        self
    }

    /// Keeps requests within the model's context window.
    pub fn context(mut self, profile: ContextProfile) -> Self {
        self.settings.context = Some(profile);
        self
    }

    /// Spills large tool output.
    pub fn spill(mut self, spill: Spill) -> Self {
        self.settings.spill = Some(spill);
        self
    }

    /// Sends a finish through the host's own check. Replaces [`completion_gate`](Self::completion_gate).
    pub fn completion(mut self, completion: Arc<dyn Completion>) -> Self {
        self.settings.finish = Finish::Host(completion);
        self
    }

    /// Accepts a finish only when the model's plan is met by evidence from the tools ([`sarathi_core::gate`]). The
    /// kinds of evidence are those the tools declare. Replaces [`completion`](Self::completion).
    ///
    /// The plan is kept in memory: a resumed session starts without one.
    pub fn completion_gate(mut self) -> Self {
        self.settings.finish = Finish::Gate;
        self
    }
}

impl<C, T, S, P> AgentBuilder<C, T, S, P>
where
    C: ModelCaller,
    T: Toolbox,
    S: LogStore,
    P: PermissionHost,
{
    /// Starts a new session.
    ///
    /// # Errors
    ///
    /// [`BuildError`] when the tools or the gate do not fit together, or the store refuses the new log.
    pub async fn build(self) -> Result<(Agent<C, T, S, P>, Handle), BuildError> {
        let (config, tools) = assemble(self.toolbox, self.settings)?;
        Ok(Driver::new(config, self.store, self.caller, tools, self.permissions).await?)
    }

    /// Goes on with `session` from the store. The system prompt, the tools and the model settings must be those the
    /// session was started with. A turn a restart cut short is open: see [`Driver::in_turn`] and
    /// [`Driver::continue_turn`].
    ///
    /// # Errors
    ///
    /// [`BuildError`] when the tools or the gate do not fit together, or the session cannot be resumed.
    pub async fn resume(
        self,
        session: SessionId,
    ) -> Result<(Agent<C, T, S, P>, Handle), BuildError> {
        let (config, tools) = assemble(self.toolbox, self.settings)?;
        Ok(Driver::resume(
            config,
            self.store,
            session,
            self.caller,
            tools,
            self.permissions,
        )
        .await?)
    }
}

/// The driver's config and tools.
fn assemble<T: Toolbox>(
    toolbox: T,
    settings: Settings,
) -> Result<(DriverConfig, ToolboxTools<T>), BuildError> {
    if let Some(e) = settings.bad_tool {
        return Err(BuildError::Tool(e));
    }
    let mut policy = Policy::new(settings.mode);
    for (scope, rule) in settings.rules {
        policy.add(scope, rule);
    }
    let mut tools = ToolboxTools::new(toolbox, policy, settings.hooks);
    let completion: Option<Arc<dyn Completion>> = match settings.finish {
        Finish::Model => None,
        Finish::Host(completion) => Some(completion),
        Finish::Gate => {
            let kinds: Vec<String> = tools
                .specs()
                .iter()
                .filter_map(|s| s.evidence.clone())
                .collect();
            if kinds.is_empty() {
                return Err(BuildError::NoEvidence);
            }
            let (gated, gate) = tools.with_gate(EvidenceKinds::new(kinds))?;
            tools = gated;
            Some(Arc::new(gate))
        }
    };
    // After the gate, which adds its plan tool.
    let mut config = DriverConfig::new(settings.profile, tools.defs()?, settings.system)
        .with_limits(settings.limits);
    if let Some(profile) = settings.context {
        config = config.with_context(profile);
    }
    if let Some(spill) = settings.spill {
        config = config.with_spill(spill);
    }
    if let Some(completion) = completion {
        config = config.with_completion(completion);
    }
    Ok((config, tools))
}
