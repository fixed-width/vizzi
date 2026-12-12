//! Service operation searches and compatibility exports for Compose readers.
pub mod operations;
pub use crate::architecture::compose::{
    Link, MAX_BYTES, MAX_VARIABLE_BYTES, ServiceMap, compose, configured, configured_in,
};
