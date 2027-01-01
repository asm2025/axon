//! Core types shared by every crate: ids, clock, id generator, identity enums, actor and owner scope,
//! and the `/api/v1` wire types.

mod clock;
pub mod gateway;
mod id_generator;
mod identity;
mod ids;
mod names;
mod scope;
pub mod wire;

pub use clock::{Clock, ManualClock, SystemClock};
pub use id_generator::{IdGenerator, SequentialIdGenerator, SystemIdGenerator};
pub use identity::*;
pub use ids::*;
pub use names::{NameError, clean_alias, clean_model_id, clean_name};
pub use scope::OwnerScope;
