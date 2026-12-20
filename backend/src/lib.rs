//! fambank backend library crate.
//!
//! Hexagonal architecture: the domain core lives in [`domain`], the
//! outbound ports in [`ports`], and the concrete adapters (Postgres) in
//! [`adapters`].

pub mod adapters;
pub mod application;
pub mod domain;
pub mod ports;
