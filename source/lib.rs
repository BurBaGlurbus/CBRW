//! Core reusable Crab Game player controller, camera shake, settings, and network library.

pub mod net;
pub mod online;
pub mod player;

#[path = "settings/config.rs"]
pub mod settings;

// Convenience top-level re-exports for downstream callers and integration tests.
pub use player::{capsule_mesh, controller, shake};
