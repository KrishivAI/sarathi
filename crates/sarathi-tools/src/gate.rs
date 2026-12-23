// SPDX-License-Identifier: Apache-2.0
//! The permission gate: the policy, then the host callback for an ask.

use std::sync::Arc;

use sarathi_protocol::{CallId, Decision};
use serde_json::Value;

use crate::policy::{Policy, Scope, Verdict};
use crate::rule::{Effect, Rule};
use crate::tool::{BoxFuture, ToolSpec};

/// What the host is asked.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct AskRequest {
    /// The call.
    pub call: CallId,
    /// The tool.
    pub tool: String,
    /// The call's input.
    pub input: Value,
    /// What a rule pattern would match (command, path, URL), when the tool says.
    pub subject: Option<String>,
}

impl AskRequest {
    /// An ask about `call`, with no subject.
    pub fn new(call: CallId, tool: impl Into<String>, input: Value) -> Self {
        AskRequest {
            call,
            tool: tool.into(),
            input,
            subject: None,
        }
    }

    /// Sets what a rule pattern would match.
    #[must_use]
    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }
}

/// The host's permission callback. The future may stay pending as long as the host likes (a person is deciding); the
/// run waits, and an interrupt drops the future.
pub trait GateHost: Send + Sync {
    /// Answers one ask.
    fn ask<'a>(&'a self, request: &'a AskRequest) -> BoxFuture<'a, Decision>;
}

/// Whether a call may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// Run it. `asked` is the host's answer when the host was asked (the caller logs it, source included).
    Allowed {
        /// The answer, or `None` when a rule or the mode allowed the call without asking.
        /// A resumed session repeats an "allow always" with [`Gate::allow_always`].
        asked: Option<Decision>,
    },
    /// Do not run it; the model is told this.
    Denied {
        /// What the model is told.
        reason: String,
        /// The host's answer when the host was asked and refused.
        asked: Option<Decision>,
    },
}

impl Access {
    fn allowed() -> Self {
        Access::Allowed { asked: None }
    }
    fn denied(reason: impl Into<String>) -> Self {
        Access::Denied {
            reason: reason.into(),
            asked: None,
        }
    }
}

/// A [`Policy`] plus the host that answers its asks. With no host an ask is a refusal, so a host that forgets to set
/// one fails closed.
pub struct Gate {
    policy: Policy,
    host: Option<Arc<dyn GateHost>>,
    /// The tool and input of each "allow always" on a call without a subject.
    same_input: Vec<(String, Value)>,
}

impl Gate {
    /// A gate over `policy`, asking `host` (if any).
    pub fn new(policy: Policy, host: Option<Arc<dyn GateHost>>) -> Self {
        Gate {
            policy,
            host,
            same_input: Vec::new(),
        }
    }

    /// The policy.
    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// The policy, to change its mode or add rules mid-session.
    pub fn policy_mut(&mut self) -> &mut Policy {
        &mut self.policy
    }

    /// Allows later calls of `tool` on the same `subject` for the session; with no subject, only calls without one and
    /// with the same `input`. Deny rules and plan mode still win. [`check`](Self::check) does this for an "allow
    /// always" answer; a resumed session does it again from the logged tool, subject and input.
    pub fn allow_always(&mut self, tool: &str, subject: Option<&str>, input: &Value) {
        match subject {
            Some(s) => self
                .policy
                .add(Scope::Session, Rule::exact(Effect::Allow, tool, Some(s))),
            None if !self.allows_input(tool, input) => {
                self.same_input.push((tool.to_owned(), input.clone()));
            }
            None => {}
        }
    }

    fn allows_input(&self, tool: &str, input: &Value) -> bool {
        self.same_input.iter().any(|(t, i)| t == tool && i == input)
    }

    /// Decides one call. An "allow always" answer is kept as [`allow_always`](Self::allow_always) says.
    pub async fn check(
        &mut self,
        call: &CallId,
        spec: &ToolSpec,
        input: &Value,
        subject: Option<String>,
    ) -> Access {
        match self.policy.evaluate(spec, subject.as_deref()) {
            Verdict::Allow => Access::allowed(),
            Verdict::Deny(why) => Access::denied(why),
            Verdict::Ask if subject.is_none() && self.allows_input(&spec.name, input) => {
                Access::allowed()
            }
            Verdict::Ask => {
                let Some(host) = self.host.clone() else {
                    return Access::denied(format!(
                        "`{}` needs permission and there is no one to ask",
                        spec.name
                    ));
                };
                let req = AskRequest {
                    call: call.clone(),
                    tool: spec.name.clone(),
                    input: input.clone(),
                    subject: subject.clone(),
                };
                let answer = host.ask(&req).await;
                match &answer {
                    Decision::AllowOnce => Access::Allowed {
                        asked: Some(answer),
                    },
                    Decision::AllowAlways => {
                        self.allow_always(&spec.name, subject.as_deref(), input);
                        Access::Allowed {
                            asked: Some(answer),
                        }
                    }
                    Decision::Deny { reason } => Access::Denied {
                        reason: reason.to_string(),
                        asked: Some(answer.clone()),
                    },
                    // A decision this version does not know is not a yes.
                    _ => Access::Denied {
                        reason: "the host's answer was not understood".to_owned(),
                        asked: Some(answer),
                    },
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::Mode;
    use crate::testutil::{YieldOnce, block_on};
    use serde_json::json;
    use std::sync::Mutex;

    struct Host {
        answer: Decision,
        seen: Mutex<Vec<AskRequest>>,
    }
    impl GateHost for Host {
        fn ask<'a>(&'a self, request: &'a AskRequest) -> BoxFuture<'a, Decision> {
            self.seen.lock().unwrap().push(request.clone());
            let a = self.answer.clone();
            Box::pin(async move {
                YieldOnce(false).await;
                a
            })
        }
    }

    fn host(answer: Decision) -> Arc<Host> {
        Arc::new(Host {
            answer,
            seen: Mutex::new(Vec::new()),
        })
    }
    fn spec() -> ToolSpec {
        ToolSpec::new("bash", "d", json!({}))
    }
    fn id() -> CallId {
        "c1".into()
    }

    #[test]
    fn an_ask_waits_for_the_host() {
        let h = host(Decision::AllowOnce);
        let mut g = Gate::new(Policy::new(Mode::Default), Some(h.clone()));
        let r = block_on(g.check(&id(), &spec(), &json!({"cmd":"ls"}), Some("ls".into())));
        assert!(matches!(
            r,
            Access::Allowed {
                asked: Some(Decision::AllowOnce),
                ..
            }
        ));
        let seen = h.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].subject.as_deref(), Some("ls"));
    }

    #[test]
    fn allow_always_is_remembered_but_deny_rules_still_win() {
        let h = host(Decision::AllowAlways);
        let mut g = Gate::new(Policy::default(), Some(h.clone()));
        let first = block_on(g.check(&id(), &spec(), &json!({}), Some("ls".into())));
        assert!(matches!(
            &first,
            Access::Allowed {
                asked: Some(Decision::AllowAlways)
            }
        ));
        assert!(matches!(
            block_on(g.check(&id(), &spec(), &json!({}), Some("ls".into()))),
            Access::Allowed { asked: None, .. }
        ));
        assert_eq!(
            h.seen.lock().unwrap().len(),
            1,
            "the second call is not asked"
        );
        block_on(g.check(&id(), &spec(), &json!({}), Some("rm x".into())));
        assert_eq!(
            h.seen.lock().unwrap().len(),
            2,
            "another subject is asked again"
        );
        g.policy_mut().add(
            Scope::Organisation,
            Rule::parse(Effect::Deny, "bash").unwrap(),
        );
        assert!(matches!(
            block_on(g.check(&id(), &spec(), &json!({}), Some("ls".into()))),
            Access::Denied { .. }
        ));
    }

    #[test]
    fn allow_always_covers_its_subject_literally() {
        let h = host(Decision::AllowAlways);
        let mut g = Gate::new(Policy::default(), Some(h.clone()));
        for subject in ["ls *.r?", "ls *.r?", "ls main.rs"] {
            block_on(g.check(&id(), &spec(), &json!({}), Some(subject.into())));
        }
        let seen = h.seen.lock().unwrap();
        let asked: Vec<_> = seen.iter().map(|r| r.subject.as_deref()).collect();
        assert_eq!(asked, [Some("ls *.r?"), Some("ls main.rs")]);
    }

    #[test]
    fn allow_always_without_a_subject_covers_the_same_input_only() {
        let h = host(Decision::AllowAlways);
        let mut g = Gate::new(Policy::default(), Some(h.clone()));
        let (one, two) = (json!({"n": 1}), json!({"n": 2}));
        let asks = |g: &mut Gate, spec: &ToolSpec, input: &Value, subject: Option<&str>| {
            let before = h.seen.lock().unwrap().len();
            block_on(g.check(&id(), spec, input, subject.map(Into::into)));
            h.seen.lock().unwrap().len() > before
        };
        assert!(asks(&mut g, &spec(), &one, None));
        assert!(!asks(&mut g, &spec(), &one, None), "the same call");
        assert!(asks(&mut g, &spec(), &two, None), "another input");
        assert!(asks(&mut g, &spec(), &one, Some("ls")), "now on a subject");
        let other = ToolSpec::new("edit", "d", json!({}));
        assert!(asks(&mut g, &other, &one, None), "another tool");
        g.policy_mut().add(
            Scope::Organisation,
            Rule::parse(Effect::Deny, "bash").unwrap(),
        );
        assert!(matches!(
            block_on(g.check(&id(), &spec(), &one, None)),
            Access::Denied { .. }
        ));
    }

    #[test]
    fn a_resumed_gate_repeats_an_allow_always() {
        let mut g = Gate::new(Policy::default(), None);
        g.allow_always("bash", Some("ls"), &json!({}));
        g.allow_always("bash", None, &json!({"n": 1}));
        let mut allowed = |input: Value, subject: Option<&str>| {
            matches!(
                block_on(g.check(&id(), &spec(), &input, subject.map(Into::into))),
                Access::Allowed { asked: None }
            )
        };
        assert!(allowed(json!({"any": 0}), Some("ls")));
        assert!(allowed(json!({"n": 1}), None));
        assert!(!allowed(json!({"n": 1}), Some("rm x")));
        assert!(!allowed(json!({"n": 2}), None));
    }

    #[test]
    fn a_denial_carries_the_hosts_reason_and_no_host_fails_closed() {
        let h = host(Decision::Deny {
            reason: "outside the project".into(),
        });
        let mut g = Gate::new(Policy::default(), Some(h));
        let Access::Denied { reason, asked } = block_on(g.check(&id(), &spec(), &json!({}), None))
        else {
            panic!("the host said no");
        };
        assert_eq!(reason, "outside the project");
        assert!(matches!(asked, Some(Decision::Deny { .. })));
        let mut g = Gate::new(Policy::default(), None);
        let Access::Denied { reason: why, .. } =
            block_on(g.check(&id(), &spec(), &json!({}), None))
        else {
            panic!("no host, no yes");
        };
        assert!(why.contains("no one to ask"), "{why}");
    }
}
