//! A whole message as the SSE events the Messages API streams it in: `message_start` with no content, then each block
//! started empty and filled by deltas (`text_delta`, `thinking_delta`, `signature_delta`, `input_json_delta`, one
//! `citations_delta` per citation of a text), a block with none of those fields whole in its start, then
//! `message_delta` (with the usage's `server_tool_use`, when it has one) and `message_stop`.

use serde_json::{Value, json};

/// One SSE frame.
pub fn frame(name: &str, data: &Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// The `message_start` frame of an empty assistant message.
pub(crate) fn start_frame() -> String {
    start_frame_with(&json!(10))
}

/// The `message_start` frame of an empty assistant message whose request counted `input_tokens`.
fn start_frame_with(input_tokens: &Value) -> String {
    frame(
        "message_start",
        &json!({"type": "message_start", "message": {"id": "msg_fake", "type": "message", "role": "assistant", "model": "fake", "content": [], "stop_reason": null, "stop_sequence": null, "usage": {"input_tokens": input_tokens, "output_tokens": 1}}}),
    )
}

/// Every frame streaming `message`; its `usage.input_tokens` (10 without) goes in `message_start`.
pub fn frames(message: &Value) -> String {
    let input_tokens = message
        .get("usage")
        .and_then(|u| u.get("input_tokens"))
        .cloned()
        .unwrap_or(json!(10));
    let mut out = start_frame_with(&input_tokens);
    out.push_str(&frame("ping", &json!({"type": "ping"})));
    let blocks = message
        .get("content")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (index, block) in blocks.iter().enumerate() {
        let mut start = block.clone();
        let mut deltas = Vec::new();
        if let Some(o) = start.as_object_mut() {
            for (key, kind) in [
                ("text", "text_delta"),
                ("thinking", "thinking_delta"),
                ("signature", "signature_delta"),
            ] {
                if let Some(Value::String(text)) = o.get(key) {
                    let mut delta = serde_json::Map::new();
                    delta.insert("type".to_owned(), json!(kind));
                    delta.insert(key.to_owned(), json!(text));
                    deltas.push(Value::Object(delta));
                    o.insert(key.to_owned(), json!(""));
                }
            }
            if let Some(input) = o.get("input") {
                let text = input.to_string();
                let mid = text
                    .char_indices()
                    .nth(text.chars().count() / 2)
                    .map_or(0, |(at, _)| at);
                let (a, b) = text.split_at(mid);
                deltas.push(json!({"type": "input_json_delta", "partial_json": a}));
                deltas.push(json!({"type": "input_json_delta", "partial_json": b}));
                o.insert("input".to_owned(), json!({}));
            }
            if let Some(Value::Array(citations)) = o.get("citations") {
                for citation in citations {
                    deltas.push(json!({"type": "citations_delta", "citation": citation}));
                }
                o.insert("citations".to_owned(), json!([]));
            }
        }
        out.push_str(&frame(
            "content_block_start",
            &json!({"type": "content_block_start", "index": index, "content_block": start}),
        ));
        for delta in deltas {
            out.push_str(&frame(
                "content_block_delta",
                &json!({"type": "content_block_delta", "index": index, "delta": delta}),
            ));
        }
        out.push_str(&frame(
            "content_block_stop",
            &json!({"type": "content_block_stop", "index": index}),
        ));
    }
    let usage = message.get("usage");
    let output = usage
        .and_then(|u| u.get("output_tokens"))
        .cloned()
        .unwrap_or(json!(0));
    let mut delta_usage = json!({"output_tokens": output});
    if let (Some(server), Some(o)) = (
        usage.and_then(|u| u.get("server_tool_use")),
        delta_usage.as_object_mut(),
    ) {
        o.insert("server_tool_use".to_owned(), server.clone());
    }
    out.push_str(&frame(
        "message_delta",
        &json!({"type": "message_delta", "delta": {"stop_reason": message.get("stop_reason"), "stop_sequence": message.get("stop_sequence")}, "usage": delta_usage}),
    ));
    out.push_str(&frame("message_stop", &json!({"type": "message_stop"})));
    out
}
