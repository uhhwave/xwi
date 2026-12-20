//! Formats and authoring inputs for xWI.
//!
//! The pieces here are the writer side of the contract with the C++ runtime:
//!
//! - [`plan`] — the compiled binary plan (`specs/plan-format.md`)
//! - [`index`] — the payload index, archive footer, slice header (`specs/archive.md`)
//! - [`manifest`] — `xwi.toml`, theme and locale files (`specs/manifest.md`)
//! - [`compile`] — manifest + payload directory → [`plan::Plan`]
//! - [`dat`] — `unins000.dat` written at install time (`specs/build-and-sign.md`)
//!
//! Everything is pure Rust with no OS calls so the same code runs in tests on
//! any host and in CI.

pub mod archive;
pub mod compile;
pub mod dat;
pub mod error;
pub mod index;
pub mod locale;
pub mod manifest;
pub mod paths;
pub mod pe;
pub mod plan;
pub mod theme;
pub mod verify;
pub mod wire;

pub use error::{FormatError, Result};
pub use plan::Plan;
