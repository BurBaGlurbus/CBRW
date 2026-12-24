//! Core reusable Crab Game player controller, camera shake, settings, network, and voice chat
//! library.

pub mod files;
pub mod net;
pub mod online;
pub mod player;
pub mod voice;

#[path = "settings/config.rs"]
pub mod settings;

// Convenience top-level re-exports for downstream callers and integration tests.
pub use player::{capsule_mesh, controller, shake};
