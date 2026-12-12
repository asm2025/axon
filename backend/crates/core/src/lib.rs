//! Core types shared by every crate: ids, clock, id generator, identity enums, actor and owner scope.

mod clock;
mod id_generator;

pub use clock::{Clock, ManualClock, SystemClock};
pub use id_generator::{IdGenerator, SequentialIdGenerator, SystemIdGenerator};
