// Rust 2021 | crates/core/src/error.rs | error types for model, persistence and export | all targets
use thiserror::Error;

use crate::node::NodeId;

#[derive(Debug, Error, Clone, PartialEq)]
pub enum ModelError {
    #[error("node {0} does not exist")]
    NoSuchNode(NodeId),
    #[error("node {0} cannot have children")]
    NotAContainer(NodeId),
    #[error("top-level nodes must be frames (node {0})")]
    RootMustBeFrame(NodeId),
    #[error("index {index} is out of range (length {len})")]
    BadIndex { index: usize, len: usize },
    #[error("moving node {0} there would create a cycle")]
    Cycle(NodeId),
    #[error("node id {0} is already in use")]
    DuplicateId(NodeId),
    #[error("limit exceeded: {0}")]
    LimitExceeded(&'static str),
    #[error("invalid value: {0}")]
    InvalidValue(String),
    #[error("inconsistent document: {0}")]
    Corrupt(String),
    #[error("asset '{0}' does not exist")]
    NoSuchAsset(String),
    #[error("invalid asset: {0}")]
    InvalidAsset(String),
    #[error("node {0} cannot change its kind")]
    KindChange(NodeId),
}

#[derive(Debug, Error)]
pub enum PersistError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("{0}")]
    Model(#[from] ModelError),
    #[error("not a PocketFrame project: {0}")]
    BadFormat(String),
    #[error("file is too large: {0}")]
    TooLarge(String),
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("the project has no screens to export")]
    NoScreens,
    #[error("node {0} is not a top-level screen")]
    UnknownScreen(NodeId),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}
