//! Crab Game 1.362's network protocol, so this client can play in real Steam lobbies.
//!
//! The original uses Steam for everything: a Steam lobby holds the players and the room
//! settings, and `SteamNetworkingMessages` carries packets. The lobby owner is the host and
//! decides who spawns, what is picked up and who is hit, but every player sends their own
//! position and view direction straight to every other player.

pub(crate) mod budget;
pub mod client;
pub(crate) mod clock;
pub mod convert;
pub mod facts;
pub mod hands;
pub mod host;
pub mod items;
pub mod journal;
pub mod lobby;
pub mod loot;
pub mod movement;
pub mod outfit;
pub mod packet;
pub mod round;
pub mod session;
#[cfg(feature = "steam")]
pub mod steam;
pub mod tables;
mod text;
pub mod transport;
pub mod wardrobe;
pub mod wire;
