// SPDX-License-Identifier: Apache-2.0
//! Token estimates for providers that have no count call. Good enough to decide when to shorten a conversation, not
//! for a bill: a caller marks the number as an estimate.

use crate::wire::types::{ChatRequest, Part};

/// What one image is counted as. Its real cost depends on its size in pixels, which a URL does not tell.
const IMAGE_TOKENS: u64 = 1_600;

/// What a message, a tool call or a tool definition costs besides its text.
const ITEM_TOKENS: u64 = 4;

/// An estimate of the tokens in `text`: four ASCII characters to a token, and one token for every other character.
/// The second part is high for most scripts, on purpose: a caller that shortens too early loses less than one that
/// sends too much.
pub fn text_tokens(text: &str) -> u64 {
    let (mut ascii, mut other) = (0_u64, 0_u64);
    for c in text.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    ascii.div_ceil(4) + other
}

/// An estimate of the input tokens of `request`: its messages, tool calls, tool results, images and tool definitions.
pub fn request_tokens(request: &ChatRequest) -> u64 {
    let messages: u64 = request
        .messages
        .iter()
        .map(|m| {
            let content: u64 = m
                .content
                .iter()
                .map(|p| match p {
                    Part::Text(t) => text_tokens(t),
                    Part::Image(_) => IMAGE_TOKENS,
                })
                .sum();
            let calls: u64 = m
                .tool_calls
                .iter()
                .map(|c| ITEM_TOKENS + text_tokens(&c.name) + text_tokens(&c.arguments))
                .sum();
            let name = m.name.as_deref().map_or(0, text_tokens);
            ITEM_TOKENS + content + calls + name
        })
        .sum();
    let tools: u64 = request
        .tools
        .iter()
        .map(|t| {
            let description = t.description.as_deref().map_or(0, text_tokens);
            let parameters = text_tokens(&t.wire_parameters().to_string());
            ITEM_TOKENS + text_tokens(&t.name) + description + parameters
        })
        .sum();
    messages + tools
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::types::Tool;

    #[test]
    fn a_freeform_tool_counts_the_schema_it_is_sent_with() {
        let mut request = ChatRequest::new("m", Vec::new());
        let mut count = |freeform, parameters| {
            request.tools = vec![Tool {
                name: "abcd".into(),
                description: None,
                parameters,
                strict: None,
                freeform,
            }];
            request_tokens(&request)
        };
        let sent = Tool::freeform_parameters();
        let expected = ITEM_TOKENS + 1 + text_tokens(&sent.to_string());
        assert_eq!(count(true, serde_json::Value::Null), expected);
        assert_eq!(count(false, sent), expected);
    }
}
