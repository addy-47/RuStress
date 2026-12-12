//! Built-in target HTTP server used to exercise RuStress without external services.

pub mod server;

pub use server::{BIG_BODY_BYTES, DummyServer};
