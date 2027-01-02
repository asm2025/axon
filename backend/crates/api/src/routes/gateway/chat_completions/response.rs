//! The `OpenAI` Chat Completions answer shapes: the collected JSON and the SSE stream.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};

use axon_core::gateway::{FinishReason, GatewayResponse, StreamEvent, TokenUsage, ToolCallKind};
use axum::response::sse::Event;
use futures_core::Stream;
use serde_json::{Value, json};

use crate::error::GatewayEnvelope;
use crate::routes::gateway::call::{StreamEnd, StreamItem, StreamReceiver};

fn finish_reason(reason: FinishReason) -> &'static str {
    match reason {
        FinishReason::Stop => "stop",
        FinishReason::Length => "length",
        FinishReason::ToolCalls => "tool_calls",
        FinishReason::ContentFilter => "content_filter",
    }
}

/// The `usage` object of a completed answer or of its final chunk.
#[must_use]
pub(crate) fn usage_json(usage: &TokenUsage) -> Value {
    let mut value = json!({
        "prompt_tokens": usage.input_tokens,
        "completion_tokens": usage.output_tokens,
        "total_tokens": usage.input_tokens.saturating_add(usage.output_tokens),
        "prompt_tokens_details": { "cached_tokens": usage.cached_input_tokens },
    });
    if let Some(reasoning) = usage.reasoning_tokens {
        value["completion_tokens_details"] = json!({ "reasoning_tokens": reasoning });
    }
    value
}

/// The `chat.completion` object of a collected answer.
#[must_use]
pub(crate) fn completion_json(
    id: &str,
    created: u64,
    model: &str,
    response: &GatewayResponse,
    usage: &TokenUsage,
) -> Value {
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut tool_calls = Vec::new();
    for part in &response.parts {
        match part {
            axon_core::gateway::ContentPart::Text { text, .. } => {
                content.push_str(text.as_str());
            }
            axon_core::gateway::ContentPart::Reasoning(part) => {
                if let Some(text) = &part.text {
                    reasoning.push_str(text.as_str());
                }
            }
            axon_core::gateway::ContentPart::ToolCall(call) => {
                let arguments = match &call.kind {
                    ToolCallKind::Function { arguments } => arguments.as_str(),
                    ToolCallKind::Freeform { input } => input.as_str(),
                };
                tool_calls.push(json!({
                    "id": call.id,
                    "type": "function",
                    "function": { "name": call.name, "arguments": arguments },
                }));
            }
            _ => {}
        }
    }
    let mut message = serde_json::Map::new();
    message.insert("role".to_owned(), Value::String("assistant".to_owned()));
    let content_value = if content.is_empty() && !tool_calls.is_empty() {
        Value::Null
    } else {
        Value::String(content)
    };
    message.insert("content".to_owned(), content_value);
    if !reasoning.is_empty() {
        message.insert("reasoning_content".to_owned(), Value::String(reasoning));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".to_owned(), Value::Array(tool_calls));
    }
    json!({
        "id": id,
        "object": "chat.completion",
        "created": created,
        "model": model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": finish_reason(response.finish_reason),
        }],
        "usage": usage_json(usage),
    })
}

fn chunk_json(id: &str, created: u64, model: &str, delta: &Value, finish: Option<&str>) -> Value {
    json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
    })
}

/// The SSE stream of one `OpenAI` Chat Completions answer.
pub(crate) struct OpenAiSse {
    items: StreamReceiver,
    include_usage: bool,
    id: String,
    model: String,
    created: u64,
    pending: VecDeque<Event>,
    finished: bool,
}

impl OpenAiSse {
    /// An adapter over `items`: `id` and `model` are the fallbacks when the answer names none.
    #[must_use]
    pub(crate) fn new(
        items: StreamReceiver,
        include_usage: bool,
        id: String,
        model: String,
        created: u64,
    ) -> Self {
        Self {
            items,
            include_usage,
            id,
            model,
            created,
            pending: VecDeque::new(),
            finished: false,
        }
    }

    fn chunk(&self, delta: &Value, finish: Option<&str>) -> Event {
        event_json(&chunk_json(
            &self.id,
            self.created,
            &self.model,
            delta,
            finish,
        ))
    }

    fn on_event(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Start { id, model } => {
                if let Some(id) = id {
                    self.id = id;
                }
                if let Some(model) = model {
                    self.model = model;
                }
                let chunk = self.chunk(&json!({ "role": "assistant" }), None);
                self.pending.push_back(chunk);
            }
            StreamEvent::TextDelta { text, .. } => {
                if !text.is_empty() {
                    let chunk = self.chunk(&json!({ "content": text.as_str() }), None);
                    self.pending.push_back(chunk);
                }
            }
            StreamEvent::ReasoningDelta { text, .. } => {
                if !text.is_empty() {
                    let chunk = self.chunk(&json!({ "reasoning_content": text.as_str() }), None);
                    self.pending.push_back(chunk);
                }
            }
            StreamEvent::ToolCallStart {
                index, id, name, ..
            } => {
                let chunk = self.chunk(
                    &json!({
                        "tool_calls": [{
                            "index": index,
                            "id": id,
                            "type": "function",
                            "function": { "name": name, "arguments": "" },
                        }]
                    }),
                    None,
                );
                self.pending.push_back(chunk);
            }
            StreamEvent::ToolCallDelta {
                index,
                arguments_delta,
            } => {
                if !arguments_delta.is_empty() {
                    let chunk = self.chunk(
                        &json!({
                            "tool_calls": [{
                                "index": index,
                                "function": { "arguments": arguments_delta.as_str() },
                            }]
                        }),
                        None,
                    );
                    self.pending.push_back(chunk);
                }
            }
            StreamEvent::Finish { reason } => {
                let chunk = self.chunk(&json!({}), Some(finish_reason(reason)));
                self.pending.push_back(chunk);
            }
            StreamEvent::Usage(_) | StreamEvent::Error { .. } => {}
        }
    }

    fn on_end(&mut self, end: StreamEnd) {
        self.finished = true;
        match end {
            StreamEnd::Done {
                usage,
                finish_reason: carried,
            } => {
                if let Some(reason) = carried {
                    let chunk = self.chunk(&json!({}), Some(finish_reason(reason)));
                    self.pending.push_back(chunk);
                }
                if self.include_usage {
                    let chunk = event_json(&json!({
                        "id": self.id,
                        "object": "chat.completion.chunk",
                        "created": self.created,
                        "model": self.model,
                        "choices": [],
                        "usage": usage_json(&usage),
                    }));
                    self.pending.push_back(chunk);
                }
                self.pending.push_back(Event::default().data("[DONE]"));
            }
            StreamEnd::Failed { error } => {
                let object = error.error_object(GatewayEnvelope::OpenAi);
                self.pending
                    .push_back(event_json(&json!({ "error": object })));
            }
        }
    }
}

fn event_json(value: &Value) -> Event {
    Event::default().data(value.to_string())
}

impl Stream for OpenAiSse {
    type Item = Result<Event, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            if let Some(event) = this.pending.pop_front() {
                return Poll::Ready(Some(Ok(event)));
            }
            if this.finished {
                return Poll::Ready(None);
            }
            match Pin::new(&mut this.items).poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => {
                    this.finished = true;
                    return Poll::Ready(None);
                }
                Poll::Ready(Some(StreamItem::Event(event))) => this.on_event(event),
                Poll::Ready(Some(StreamItem::End(end))) => this.on_end(end),
            }
        }
    }
}
