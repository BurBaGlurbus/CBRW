//! Crab Game 1.362's voice chat. The original uses the library Dissonance, which sends its own
//! messages over Steam, beside those of the game (`crate::net`).
//!
//! Every player decides whom they speak to: whoever is near enough. A listener plays
//! everything that arrives.

pub mod babble;
pub mod clean;
pub mod filter;
pub mod microphone;
pub mod playback;
pub mod resample;
pub mod session;
pub mod speech;
pub mod wire;
