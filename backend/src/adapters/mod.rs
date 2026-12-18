//! Adapters: concrete implementations of the ports (outbound) plus the
//! inbound HTTP adapter exposing the application services over HTTP.

pub mod clock;
pub mod http;
pub mod jwt;
pub mod memory;
pub mod password;
pub mod postgres;
