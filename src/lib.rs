//! Immutable, checksummed disk snapshots for ordered unsigned integer pairs.
#![forbid(unsafe_code)]
mod build;
mod format;
mod reader;
mod sort;
pub use build::build_sorted;
pub use reader::Index;
pub use sort::build_unsorted;

/// One key and its payload. Each key occurs at most once in a snapshot.
pub type Record = (u64, u64);

use std::io::{Error, ErrorKind};
fn invalid(detail: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, detail)
}
fn argument(detail: &'static str) -> Error {
    Error::new(ErrorKind::InvalidInput, detail)
}
