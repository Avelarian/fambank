//! fambank backend library.
//!
//! Hexagonal architecture: the domain core lives in [`domain`] and has no
//! dependency on any infrastructure (web, database, ...).

pub mod domain;
