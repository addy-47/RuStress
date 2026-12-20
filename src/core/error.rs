//! Typed errors crossing the library boundary.
//!
//! Library signatures return these enums; untyped error context stays in
//! the binary-only `cli` layer and `main.rs`.

use std::fmt;
use std::io;

use thiserror::Error;

/// Configuration validation failure.
#[derive(Debug)]
pub enum ConfigError {
    /// One message per violated rule, in rule order.
    Invalid(Vec<String>),
}

impl ConfigError {
    /// The per-rule messages carried by this error.
    pub fn messages(&self) -> &[String] {
        match self {
            Self::Invalid(messages) => messages,
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(messages) => {
                write!(f, "invalid configuration:\n  - {}", messages.join("\n  - "))
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// Template compilation, rendering, and template-file failures.
#[derive(Debug, Error)]
pub enum TemplateError {
    /// The template source failed to parse.
    #[error("failed to parse template: {0}")]
    Parse(String),
    /// A named template failed to parse.
    #[error("failed to parse template '{name}': {message}")]
    ParseNamed { name: String, message: String },
    /// Rendering a compiled template failed.
    #[error("failed to render template: {0}")]
    Render(String),
    /// A compiled template could not be looked up by name.
    #[error("failed to get template: {0}")]
    Get(String),
    /// A degenerate literal directive was rejected at compile time.
    #[error("{0}")]
    InvalidLiteral(String),
    /// The compiled-template registry is at its cap.
    #[error(
        "compiled template registry is full ({cap} templates); refusing a new distinct template"
    )]
    CompiledFull { cap: usize },
    /// The parsed-template registry is at its cap.
    #[error("parsed template registry is full ({cap} templates); refusing '{name}'")]
    ParsedFull { cap: usize, name: String },
    /// A template file exceeds the per-file byte limit.
    #[error("template file '{path}' is {len} bytes, above the {limit} byte limit")]
    FileTooLarge { path: String, len: u64, limit: u64 },
    /// Reading template-file metadata failed.
    #[error("failed to read metadata for '{path}': {source}")]
    Metadata { path: String, source: io::Error },
    /// Reading a template file failed.
    #[error("failed to read file '{path}': {source}")]
    Io { path: String, source: io::Error },
    /// The template file cache is at its entry cap.
    #[error("template file cache is full ({cap} entries); refusing '{path}'")]
    CacheFull { cap: usize, path: String },
    /// The template file cache is at its aggregate byte cap.
    #[error("template file cache byte limit ({cap} bytes) exceeded by '{path}' ({bytes} bytes)")]
    CacheByteLimit { cap: u64, path: String, bytes: u64 },
}

/// Engine construction and run-lifecycle failures.
#[derive(Debug, Error)]
pub enum RunnerError {
    /// The configuration failed validation.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A template failed to compile or render.
    #[error(transparent)]
    Template(#[from] TemplateError),
    /// Compiling the script command failed.
    #[error("failed to compile script template: {source}")]
    ScriptTemplate { source: TemplateError },
    /// Compiling the request URL template failed.
    #[error("failed to compile url template: {source}")]
    UrlTemplate { source: TemplateError },
    /// Compiling a header template failed.
    #[error("failed to compile header '{name}' template: {source}")]
    HeaderTemplate { name: String, source: TemplateError },
    /// Compiling the request body template failed.
    #[error("failed to compile body template: {source}")]
    BodyTemplate { source: TemplateError },
    /// Loading an `@file` request body failed.
    #[error("failed to load body file '{path}': {source}")]
    BodyFile { path: String, source: TemplateError },
    /// Building the HTTP client failed.
    #[error("failed to build HTTP client: {0}")]
    ClientBuild(String),
    /// The HTTP method is not a valid method token.
    #[error("invalid HTTP method '{0}'")]
    InvalidMethod(String),
    /// A header name is not a valid header name.
    #[error("invalid header name '{name}'")]
    InvalidHeaderName { name: String },
    /// A static header value is invalid.
    #[error("invalid header value for '{name}': {message}")]
    InvalidHeaderValue { name: String, message: String },
    /// Rendering a templated request part failed.
    #[error("template render failed: {source}")]
    Render { source: TemplateError },
    /// The request URL could not be parsed.
    #[error("invalid request url: {message}")]
    InvalidUrl { message: String },
    /// The request URL is empty.
    #[error("request url is empty")]
    EmptyUrl,
    /// A run is already in progress on the controller.
    #[error("a run is already in progress")]
    AlreadyRunning,
    /// The run ended from a process shutdown signal after draining.
    #[error("shutdown requested by SIGINT/SIGTERM")]
    SignalShutdown,
    /// An underlying I/O failure (terminal, dummy server).
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Report-export failures.
#[derive(Debug, Error)]
pub enum ExportError {
    /// Writing the destination file failed.
    #[error("failed to write export '{path}': {source}")]
    Io { path: String, source: io::Error },
    /// Writing CSV failed.
    #[error("csv export: {0}")]
    Csv(String),
    /// Serializing JSON failed.
    #[error("json export: {0}")]
    Json(String),
}
