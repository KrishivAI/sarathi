// SPDX-License-Identifier: Apache-2.0
//! TypeScript functions as tools.

use std::sync::Arc;

use sarathi::tools::{BoxFuture, CallContext, Tool, ToolSpec};
use sarathi_binding::rules::cut;
use serde::Deserialize;
use serde_json::Value;

use crate::callback::{Callback, ask};

/// A tool as its options describe it.
#[derive(Clone)]
pub(crate) struct Definition {
    pub(crate) spec: ToolSpec,
    /// The input field that permission rules look at.
    pub(crate) subject: Option<String>,
}

/// A tool for one session: its definition and its function.
pub(crate) struct Bridge {
    pub(crate) definition: Definition,
    pub(crate) callback: Arc<dyn Callback>,
}

/// What the wrapper of a tool answers.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Answer {
    /// The result.
    Ok(String),
    /// The text of a `ToolError`, which the model reads as it is.
    Error(String),
    /// Any other error: its class and message.
    Thrown(String),
}

impl Tool for Bridge {
    fn spec(&self) -> ToolSpec {
        self.definition.spec.clone()
    }

    fn subject(&self, input: &Value) -> Option<String> {
        let value = input.get(self.definition.subject.as_ref()?)?;
        let text = value.as_str().map(str::to_owned);
        Some(text.unwrap_or_else(|| value.to_string()))
    }

    fn call<'a>(
        &'a self,
        input: &'a Value,
        cx: &'a CallContext,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let answer = ask(&*self.callback, input.to_string(), &cx.stop).await;
            match answer.as_deref().map(serde_json::from_str) {
                Ok(Ok(Answer::Ok(text))) => Ok(text),
                Ok(Ok(Answer::Error(text))) => Err(text),
                Ok(Ok(Answer::Thrown(text))) => Err(cut(text)),
                Ok(Err(_)) | Err(_) => Err("the tool stopped without a result".to_owned()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::fake::Fake;

    fn tool(answer: &str) -> Bridge {
        let answer = answer.to_owned();
        Bridge {
            definition: Definition {
                spec: ToolSpec::new("t", "d", json!({"type": "object"})),
                subject: Some("path".to_owned()),
            },
            callback: Fake::new(move |_| Some(answer.clone())),
        }
    }

    async fn call(answer: &str) -> Result<String, String> {
        let cx = CallContext::new(serde_json::from_str("\"c1\"").unwrap());
        tool(answer).call(&json!({}), &cx).await
    }

    #[tokio::test]
    async fn only_an_unexpected_error_is_cut() {
        let long = "x".repeat(2001);
        assert_eq!(call(r#"{"ok":"3"}"#).await.unwrap(), "3");
        let own = call(&json!({"error": long}).to_string()).await;
        assert_eq!(own.unwrap_err(), long);
        let thrown = call(&json!({"thrown": long}).to_string()).await;
        assert_eq!(thrown.unwrap_err().len(), 2003);
        let broken = call("").await;
        assert_eq!(broken.unwrap_err(), "the tool stopped without a result");
    }

    #[test]
    fn the_subject_is_an_input_field_as_text() {
        let tool = tool("");
        assert_eq!(tool.subject(&json!({"path": "/a"})).unwrap(), "/a");
        assert_eq!(tool.subject(&json!({"path": 2})).unwrap(), "2");
        assert_eq!(tool.subject(&json!({})), None);
    }
}
