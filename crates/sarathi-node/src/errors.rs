// SPDX-License-Identifier: Apache-2.0
//! What an export throws: an error whose message is JSON.

use std::panic::{AssertUnwindSafe, catch_unwind};

use futures::FutureExt;
use sarathi_binding::Refused;
use sarathi_binding::rules::NotFinished;
use serde::Serialize;

/// An error on its way to the TypeScript half, which picks the class by `code`.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Fault {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<String>,
}

impl Fault {
    pub(crate) fn new(message: impl ToString) -> Self {
        Self {
            code: "error",
            message: message.to_string(),
            outcome: None,
        }
    }

    pub(crate) fn json(&self) -> String {
        // A struct of strings always has a JSON form.
        serde_json::to_string(self).unwrap_or_default()
    }
}

impl From<Refused> for Fault {
    fn from(why: Refused) -> Self {
        Self {
            code: match why {
                Refused::Busy => "busy",
                _ => "error",
            },
            ..Self::new(why)
        }
    }
}

impl From<NotFinished> for Fault {
    fn from(why: NotFinished) -> Self {
        Self {
            code: "turn",
            outcome: Some(why.outcome.clone()),
            ..Self::new(why)
        }
    }
}

/// Runs an export's body. A panic must not reach Node-API, which can end the process. Its text is left out: it could
/// quote a value.
pub(crate) fn guard<T>(body: impl FnOnce() -> Result<T, Fault>) -> Result<T, Fault> {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|_| Err(bug()))
}

/// [`guard`] for an `async` export.
pub(crate) async fn guard_async<T>(
    body: impl Future<Output = Result<T, Fault>>,
) -> Result<T, Fault> {
    let done = AssertUnwindSafe(body).catch_unwind().await;
    done.unwrap_or_else(|_| Err(bug()))
}

fn bug() -> Fault {
    Fault::new("a bug in sarathi: the call panicked")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_busy_session_has_the_code_busy() {
        assert_eq!(Fault::from(Refused::Busy).code, "busy");
        assert_eq!(Fault::from(Refused::Unfinished).code, "error");
        assert_eq!(
            Fault::new("no \"x\"").json(),
            r#"{"code":"error","message":"no \"x\""}"#
        );
    }

    #[tokio::test]
    async fn a_panic_is_an_error_without_its_text() {
        let sync = guard::<()>(|| panic!("secret")).unwrap_err();
        let later = guard_async::<()>(async { panic!("secret") }).await;
        assert_eq!(sync, bug());
        assert_eq!(later.unwrap_err(), bug());
    }
}
