//! The Spotify web player, run and driven by the app: the browser it runs in
//! (`chrome`), the DevTools connection (`cdp`), the bridge's protocol
//! (`bridge`), the session that keeps them (`session`), the process's one
//! engine (`engine`), the one-time login import (`import`), where files live
//! (`paths`), what the bridge answers (`model`) and the data the engine asks
//! Spotify for itself (`web`).

pub mod bridge;
pub mod cdp;
pub mod chrome;
pub mod demo;
pub mod engine;
pub mod import;
pub mod model;
pub mod paths;
pub mod session;
pub mod web;

pub use model::*;
pub use session::{Session, Snapshot};
