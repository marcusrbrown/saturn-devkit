//! Read, write and run Sega Saturn memory over a USB DataLink.

pub mod link;
pub mod memory;
mod packet;

pub use link::{Error, Link};
pub use memory::RangeError;
pub use packet::Corruption;
