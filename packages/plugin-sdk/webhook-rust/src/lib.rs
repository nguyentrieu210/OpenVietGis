//! Platform-operated delivery of the OpenVietGIS event journal and the legacy
//! partner-operated activity relay. Native replacement for
//! `packages/plugin-sdk/{native_webhook_worker,webhook_relay}.py`: same environment
//! variables, SQLite state schema, signed payload bytes, ordering and retry policy.
//!
//! UNVERIFIED: written without being compiled or run. The Python workers stay the
//! documented production path until this crate passes its tests and an operator-run
//! side-by-side comparison on a synthetic receiver.

pub mod core;
pub mod fault;
pub mod http;
pub mod net;
pub mod runner;
pub mod url;
