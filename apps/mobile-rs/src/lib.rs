#![forbid(unsafe_code)]
#![deny(unreachable_pub)]
#![allow(clippy::result_large_err)]

//! PhotoX mobile (Android + iOS). Wiring lives in root files; `ui` is pure
//! presentation, `app` is the controller, `ports` are the seams, `infra`
//! implements them, and `photox-core` holds the wire protocol.

pub mod app;
#[cfg(all(feature = "e2e", any(target_os = "android", target_os = "ios")))]
pub mod e2e;
pub mod infra;
pub mod launch;
pub mod model;
pub mod platform;
pub mod ports;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
pub mod ui;

pub use model::*;
pub use photox_core as core;
