// SPDX-License-Identifier: Apache-2.0
//! The permission callback.

use std::sync::Arc;

use sarathi::protocol::{Decision, RawJson};
use sarathi::tools::{BoxFuture, StopSignal};
use sarathi_binding::Approver;

use crate::callback::{Callback, ask};

/// Asks the `permissions` function of the agent.
pub(crate) struct Permit(pub(crate) Arc<dyn Callback>);

impl Approver for Permit {
    fn decide<'a>(
        &'a self,
        tool: &'a str,
        input: &'a RawJson,
        stop: StopSignal,
    ) -> BoxFuture<'a, Decision> {
        // By hand, to keep the input's text as it is: a `Value` would round its large numbers.
        let tool = serde_json::Value::from(tool);
        let question = format!(r#"{{"tool":{tool},"input":{}}}"#, input.as_str());
        Box::pin(async move {
            match ask(&*self.0, question, &stop).await.as_deref() {
                Ok("allow") => Decision::AllowOnce,
                Ok("always") => Decision::AllowAlways,
                Ok("deny") => deny("the user denied it"),
                Ok(_) => deny("the permission callback failed"),
                Err(_) => deny("the permission callback did not answer"),
            }
        })
    }
}

fn deny(reason: &str) -> Decision {
    Decision::Deny {
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;

    async fn decide(answer: &'static str, stop: StopSignal) -> (Decision, Vec<String>) {
        let fake = Fake::new(move |_| Some(answer.to_owned()));
        let input = RawJson::string("9007199254740993");
        let decision = Permit(fake.clone()).decide("a\"b", &input, stop).await;
        (decision, fake.seen())
    }

    #[tokio::test]
    async fn only_the_three_words_decide() {
        let (decision, seen) = decide("allow", StopSignal::new()).await;
        assert_eq!(decision, Decision::AllowOnce);
        assert_eq!(seen, [r#"{"tool":"a\"b","input":"9007199254740993"}"#]);
        let always = decide("always", StopSignal::new()).await.0;
        assert_eq!(always, Decision::AllowAlways);
        let denied = decide("deny", StopSignal::new()).await.0;
        assert_eq!(denied, deny("the user denied it"));
        let failed = decide("", StopSignal::new()).await.0;
        assert_eq!(failed, deny("the permission callback failed"));
        let stopped = decide("allow", StopSignal::fired()).await.0;
        assert_eq!(stopped, deny("the permission callback did not answer"));
    }
}
