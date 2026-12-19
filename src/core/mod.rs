//! Core domain types, configuration, and error boundaries.
//!
//! This module owns the types that every other subsystem depends on. It contains
//! no behaviour beyond validation and serialization of the load-test contract.

pub mod config;
pub mod config_file;
pub mod constants;
pub mod duration;
pub mod error;
pub mod persist;
pub mod result;
pub mod snapshot;
pub mod threshold;

pub use config::{Config, Mode, SandboxMode, Stage};
pub use error::{ConfigError, ExportError, RunnerError, TemplateError};
pub use result::ExperimentResult;
pub use snapshot::StatsSnapshot;
pub use threshold::{Threshold, ThresholdResult};
