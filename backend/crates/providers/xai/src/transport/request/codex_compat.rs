//! Minimal Codex wire compatibility for xAI Responses.
//!
//! The client config disables `web_search` and multi-agent tool groups, so the
//! gateway only has to drop replay-only reasoning and clear empty tool choices.

use serde_json::{Map, Value};

use super::GrokRequestEncodeError;

const CODEX_METADATA_KEY: &str = "x-codex-turn-metadata";
const UNSUPPORTED_TOOL_TYPES: [&str; 3] = ["namespace", "web_search", "custom"];

pub(crate) fn sanitize(body: &mut Map<String, Value>) -> Result<(), GrokRequestEncodeError> {
    if !is_codex_request(body) {
        return Ok(());
    }
    reject_unsupported_tools(body)?;
    strip_client_managed_reasoning(body);
    clear_empty_tool_choice(body);
    Ok(())
}

fn is_codex_request(body: &Map<String, Value>) -> bool {
    let Some(metadata) = body.get("client_metadata").and_then(Value::as_object) else {
        return false;
    };
    let has_turn_metadata = metadata
        .get(CODEX_METADATA_KEY)
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty());
    let has_turn_identity = metadata
        .get("thread_id")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
        && metadata
            .get("turn_id")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
    has_turn_metadata || has_turn_identity
}

fn reject_unsupported_tools(body: &Map<String, Value>) -> Result<(), GrokRequestEncodeError> {
    let Some(tools) = body.get("tools").and_then(Value::as_array) else {
        return Ok(());
    };
    let has_unsupported = tools.iter().any(|tool| {
        tool.get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| UNSUPPORTED_TOOL_TYPES.contains(&kind))
    });
    if has_unsupported {
        return Err(GrokRequestEncodeError::CodexConfigRequired);
    }
    Ok(())
}

fn strip_client_managed_reasoning(body: &mut Map<String, Value>) {
    if body.get("store").and_then(Value::as_bool) == Some(true)
        || body.get("previous_response_id").is_some()
    {
        return;
    }
    let Some(input) = body.get_mut("input").and_then(Value::as_array_mut) else {
        return;
    };
    let before = input.len();
    input.retain(|item| item.get("type").and_then(Value::as_str) != Some("reasoning"));
    let dropped = before.saturating_sub(input.len());
    if dropped > 0 {
        tracing::debug!(target: "xai_codex_compat", dropped, "dropped client-managed reasoning items");
    }
}

fn clear_empty_tool_choice(body: &mut Map<String, Value>) {
    let empty = body
        .get("tools")
        .and_then(Value::as_array)
        .is_none_or(|tools| tools.is_empty());
    if empty {
        body.remove("tool_choice");
        body.remove("parallel_tool_calls");
        tracing::debug!(target: "xai_codex_compat", "cleared empty tool choice");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn codex_body() -> Map<String, Value> {
        json!({
            "model": "grok-4.7",
            "store": false,
            "client_metadata": {
                "thread_id": "thread-1",
                "turn_id": "turn-1",
                "x-codex-turn-metadata": "{\"request_kind\":\"turn\"}"
            },
            "input": [
                {"type": "message", "role": "user", "content": "hello"},
                {"type": "reasoning", "encrypted_content": "blob"},
                {"type": "function_call", "name": "exec_command", "arguments": "{}"}
            ],
            "reasoning": {"effort": "high"},
            "tools": [{"type": "function", "name": "exec_command", "parameters": {"type": "object"}}],
            "tool_choice": "auto",
            "parallel_tool_calls": true
        })
        .as_object()
        .expect("object")
        .clone()
    }

    #[test]
    fn rejects_codex_namespace_web_search_and_custom_tools() {
        for kind in UNSUPPORTED_TOOL_TYPES {
            let mut body = codex_body();
            body.insert(
                "tools".to_owned(),
                json!([{ "type": kind, "name": "tool" }]),
            );
            assert_eq!(
                sanitize(&mut body),
                Err(GrokRequestEncodeError::CodexConfigRequired)
            );
        }
    }

    #[test]
    fn strips_client_managed_reasoning_and_keeps_top_level_reasoning() {
        let mut body = codex_body();
        sanitize(&mut body).expect("sanitize");
        let input = body.get("input").and_then(Value::as_array).expect("input");
        assert!(
            !input
                .iter()
                .any(|item| item.get("type").and_then(Value::as_str) == Some("reasoning"))
        );
        assert_eq!(
            body.get("reasoning")
                .and_then(|value| value.get("effort"))
                .and_then(Value::as_str),
            Some("high")
        );
    }

    #[test]
    fn keeps_reasoning_for_native_continuation() {
        let mut body = codex_body();
        body.insert("store".to_owned(), json!(true));
        body.insert("previous_response_id".to_owned(), json!("resp-1"));
        sanitize(&mut body).expect("sanitize");
        let input = body.get("input").and_then(Value::as_array).expect("input");
        assert!(
            input
                .iter()
                .any(|item| item.get("type").and_then(Value::as_str) == Some("reasoning"))
        );
    }

    #[test]
    fn clears_tool_choice_when_tools_empty() {
        let mut body = codex_body();
        body.insert("tools".to_owned(), json!([]));
        sanitize(&mut body).expect("sanitize");
        assert!(body.get("tool_choice").is_none());
        assert!(body.get("parallel_tool_calls").is_none());
    }

    #[test]
    fn leaves_non_codex_requests_untouched() {
        let mut body = codex_body();
        body.remove("client_metadata");
        body.insert(
            "tools".to_owned(),
            json!([{ "type": "namespace", "name": "multi_agent_v1" }]),
        );
        body.insert(
            "input".to_owned(),
            json!([{"type": "reasoning", "encrypted_content": "blob"}]),
        );
        let before = body.clone();
        sanitize(&mut body).expect("sanitize");
        assert_eq!(body, before);
    }
}
