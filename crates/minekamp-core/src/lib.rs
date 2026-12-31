//! Core domain and application state for MineKamp.
//!
//! This crate must remain independent of GPUI and any rendering concerns.

mod app_state;
mod demo;
pub mod error;
pub mod java;
pub mod loaders;
mod map;
pub mod players;
pub mod process;
pub mod profile;
pub mod storage;
pub mod vanilla;

pub use app_state::*;
pub use demo::now_unix;
pub use error::{CoreError, CoreResult};
pub use java::*;
pub use map::*;
pub use players::*;
pub use process::*;
pub use profile::*;
pub use storage::Database;
pub use vanilla::*;
