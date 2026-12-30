//! The normalized gateway model: the request, stream, collected answer and capability types that
//! every front door and provider maps to and from.
//!
//! A field added later that can hold message content, tool arguments, a file name, a URL or opaque
//! state must use [`Content`] or [`JsonContent`], so its `Debug` output never prints it.

mod content;
mod request;
mod stream;

pub use content::{Content, JsonContent};
pub use request::*;
pub use stream::*;

/// The wire format a request or an answer speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireFormat {
    OpenAiChat,
    OpenAiResponses,
    AnthropicMessages,
}
