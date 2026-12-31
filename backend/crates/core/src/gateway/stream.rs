//! Streamed gateway events and the bounded collector that builds a complete answer.

use std::collections::BTreeMap;

use super::{Content, ContentPart, OpaqueState, ReasoningPart, ToolCallKind, ToolCallPart};

/// The kind of a tool call when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolCallStartKind {
    Function,
    Freeform,
}

/// Why the model stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinishReason {
    Stop,
    Length,
    ToolCalls,
    ContentFilter,
}

/// Token counts of one call. `input_tokens` includes the cached tokens read and written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub reasoning_tokens: Option<u64>,
    pub estimated: bool,
}

impl TokenUsage {
    /// Input tokens that came from neither a cache read nor a cache write.
    #[must_use]
    pub fn uncached_input_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_sub(self.cached_input_tokens)
            .saturating_sub(self.cache_creation_input_tokens)
    }
}

/// One event of a normalized answer stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    Start {
        id: Option<String>,
        model: Option<String>,
    },
    TextDelta {
        text: Content,
        opaque: Option<OpaqueState>,
    },
    ReasoningDelta {
        text: Content,
        redacted: bool,
        opaque: Option<OpaqueState>,
    },
    ToolCallStart {
        index: u32,
        id: String,
        name: String,
        namespace: Option<String>,
        kind: ToolCallStartKind,
        opaque: Option<OpaqueState>,
    },
    ToolCallDelta {
        index: u32,
        arguments_delta: Content,
    },
    Usage(TokenUsage),
    Finish {
        reason: FinishReason,
    },
    Error {
        code: String,
        message: Content,
    },
}

impl StreamEvent {
    /// Whether the event is the first text, reasoning or tool call of an answer.
    #[must_use]
    pub fn is_content_start(&self) -> bool {
        match self {
            Self::ToolCallStart { .. } => true,
            Self::TextDelta { text, .. } => !text.is_empty(),
            Self::ReasoningDelta { text, opaque, .. } => !text.is_empty() || opaque.is_some(),
            _ => false,
        }
    }
}

/// A complete answer collected from stream events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewayResponse {
    pub id: Option<String>,
    pub model: Option<String>,
    pub parts: Vec<ContentPart>,
    pub usage: Option<TokenUsage>,
    pub finish_reason: FinishReason,
}

/// Why collecting an answer failed. Its `Display` never includes a stream's error message.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CollectError {
    #[error("the stream ended with the error {code}")]
    StreamError { code: String, message: Content },
    #[error("the collected answer is larger than {limit} bytes")]
    TooLarge { limit: usize },
    #[error("arguments arrived for the tool call {index}, which never started")]
    UnknownToolCall { index: u32 },
    #[error("the stream ended before the answer was complete")]
    Incomplete,
}

#[derive(Clone, Copy)]
enum OpenPart {
    Text(usize),
    Reasoning { index: usize, redacted: bool },
}

/// What each part of a collected answer counts toward the cap besides its text, so that many tiny
/// or empty parts cannot outgrow it.
pub const PART_OVERHEAD_BYTES: usize = 256;

const _: () = assert!(size_of::<ContentPart>() <= PART_OVERHEAD_BYTES);

/// Collects stream events into one bounded answer.
pub struct StreamCollector {
    max_bytes: usize,
    bytes: usize,
    parts: Vec<ContentPart>,
    tool_index: BTreeMap<u32, usize>,
    open: Option<OpenPart>,
    id: Option<String>,
    model: Option<String>,
    usage: Option<TokenUsage>,
    finish_reason: Option<FinishReason>,
}

impl StreamCollector {
    /// A collector of at most `max_bytes`: all text, ids and names, and [`PART_OVERHEAD_BYTES`] for
    /// each part.
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            bytes: 0,
            parts: Vec::new(),
            tool_index: BTreeMap::new(),
            open: None,
            id: None,
            model: None,
            usage: None,
            finish_reason: None,
        }
    }

    /// Folds one event into the answer.
    ///
    /// # Errors
    ///
    /// Returns `StreamError` for `StreamEvent::Error`, `TooLarge` past `max_bytes`, and
    /// `UnknownToolCall` for a delta of an index that never started.
    pub fn push(&mut self, event: StreamEvent) -> Result<(), CollectError> {
        match event {
            StreamEvent::Start { id, model } => {
                self.charge(id.as_ref().map_or(0, String::len))?;
                self.charge(model.as_ref().map_or(0, String::len))?;
                self.id = id;
                self.model = model;
            }
            StreamEvent::TextDelta { text, opaque } => self.text_delta(text, opaque)?,
            StreamEvent::ReasoningDelta {
                text,
                redacted,
                opaque,
            } => self.reasoning_delta(text, redacted, opaque)?,
            StreamEvent::ToolCallStart {
                index,
                id,
                name,
                namespace,
                kind,
                opaque,
            } => self.tool_start(index, id, name, namespace, kind, opaque)?,
            StreamEvent::ToolCallDelta {
                index,
                arguments_delta,
            } => self.tool_delta(index, &arguments_delta)?,
            StreamEvent::Usage(usage) => self.usage = Some(usage),
            StreamEvent::Finish { reason } => self.finish_reason = Some(reason),
            StreamEvent::Error { code, message } => {
                return Err(CollectError::StreamError { code, message });
            }
        }
        Ok(())
    }

    /// The collected answer, or `Incomplete` when no `Finish` event arrived.
    ///
    /// # Errors
    ///
    /// Returns `CollectError::Incomplete` without a `Finish` event.
    pub fn finish(self) -> Result<GatewayResponse, CollectError> {
        let Some(finish_reason) = self.finish_reason else {
            return Err(CollectError::Incomplete);
        };
        Ok(GatewayResponse {
            id: self.id,
            model: self.model,
            parts: self.parts,
            usage: self.usage,
            finish_reason,
        })
    }

    fn charge(&mut self, bytes: usize) -> Result<(), CollectError> {
        let total = self.bytes.saturating_add(bytes);
        if total > self.max_bytes {
            return Err(CollectError::TooLarge {
                limit: self.max_bytes,
            });
        }
        self.bytes = total;
        Ok(())
    }

    fn charge_opaque(&mut self, opaque: Option<&OpaqueState>) -> Result<(), CollectError> {
        opaque.map_or(Ok(()), |opaque| {
            self.charge(opaque.provider.len())?;
            self.charge(opaque.value.len())
        })
    }

    fn text_delta(
        &mut self,
        text: Content,
        opaque: Option<OpaqueState>,
    ) -> Result<(), CollectError> {
        if text.is_empty() && opaque.is_none() {
            return Ok(());
        }
        self.charge(text.len())?;
        self.charge_opaque(opaque.as_ref())?;
        if let Some(OpenPart::Text(index)) = self.open
            && let Some(ContentPart::Text {
                text: existing,
                opaque: slot,
                ..
            }) = self.parts.get_mut(index)
        {
            existing.push_str(text.as_str());
            if let Some(value) = opaque {
                *slot = Some(value);
                self.open = None;
            }
            return Ok(());
        }
        self.charge(PART_OVERHEAD_BYTES)?;
        let index = self.parts.len();
        let closed = opaque.is_some();
        self.parts.push(ContentPart::Text {
            text,
            cache_control: None,
            opaque,
        });
        self.open = if closed {
            None
        } else {
            Some(OpenPart::Text(index))
        };
        Ok(())
    }

    fn reasoning_delta(
        &mut self,
        text: Content,
        redacted: bool,
        opaque: Option<OpaqueState>,
    ) -> Result<(), CollectError> {
        if text.is_empty() && opaque.is_none() {
            return Ok(());
        }
        self.charge(text.len())?;
        self.charge_opaque(opaque.as_ref())?;
        if let Some(OpenPart::Reasoning {
            index,
            redacted: open_redacted,
        }) = self.open
            && open_redacted == redacted
            && let Some(ContentPart::Reasoning(part)) = self.parts.get_mut(index)
        {
            if !text.is_empty() {
                match &mut part.text {
                    Some(existing) => existing.push_str(text.as_str()),
                    None => part.text = Some(text),
                }
            }
            if let Some(value) = opaque {
                part.opaque = Some(value);
                self.open = None;
            }
            return Ok(());
        }
        self.charge(PART_OVERHEAD_BYTES)?;
        let index = self.parts.len();
        let closed = opaque.is_some();
        let part_text = if text.is_empty() { None } else { Some(text) };
        self.parts.push(ContentPart::Reasoning(ReasoningPart {
            text: part_text,
            redacted,
            cache_control: None,
            opaque,
        }));
        self.open = if closed {
            None
        } else {
            Some(OpenPart::Reasoning { index, redacted })
        };
        Ok(())
    }

    fn tool_start(
        &mut self,
        index: u32,
        id: String,
        name: String,
        namespace: Option<String>,
        kind: ToolCallStartKind,
        opaque: Option<OpaqueState>,
    ) -> Result<(), CollectError> {
        self.charge(PART_OVERHEAD_BYTES)?;
        self.charge(id.len())?;
        self.charge(name.len())?;
        if let Some(namespace) = &namespace {
            self.charge(namespace.len())?;
        }
        self.charge_opaque(opaque.as_ref())?;
        let kind = match kind {
            ToolCallStartKind::Function => ToolCallKind::Function {
                arguments: Content::default(),
            },
            ToolCallStartKind::Freeform => ToolCallKind::Freeform {
                input: Content::default(),
            },
        };
        let position = self.parts.len();
        self.parts.push(ContentPart::ToolCall(ToolCallPart {
            id,
            name,
            namespace,
            kind,
            cache_control: None,
            opaque,
        }));
        self.tool_index.insert(index, position);
        self.open = None;
        Ok(())
    }

    fn tool_delta(&mut self, index: u32, delta: &Content) -> Result<(), CollectError> {
        let Some(&position) = self.tool_index.get(&index) else {
            return Err(CollectError::UnknownToolCall { index });
        };
        self.charge(delta.len())?;
        if let Some(ContentPart::ToolCall(part)) = self.parts.get_mut(position) {
            match &mut part.kind {
                ToolCallKind::Function { arguments } => arguments.push_str(delta.as_str()),
                ToolCallKind::Freeform { input } => input.push_str(delta.as_str()),
            }
        }
        Ok(())
    }
}
