//! What the host's rules have to know about the loaded map. Positions keep the axes of the
//! packets.

use super::super::packet::PlayerId;
use bevy::math::Vec3;
use fastrand::Rng;

/// Where a player may appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnArea {
    /// Any spawn zone of the map.
    Anywhere,
    /// The side of team 0 (negative z) or team 1 in Dodgeball.
    Side(usize),
    /// A platform of The Floor Is Lava; 0 is in the middle.
    Platform(usize),
}

/// An object of the map that players can use (`SharedObject`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MapObject {
    /// `LobbyReadyInteract`.
    ReadyButton,
    /// `SnowballPile`.
    SnowPile(Vec3),
    /// `GlassBreak`: a stepping stone, which breaks under a player if it is a false one. Its
    /// place in the list of the stones is not its number as an object.
    Stone(i32),
    /// Everything that nobody can use.
    Other,
}

/// The map as the host's own game has built it.
pub trait World {
    /// A random place on the ground of a spawn area.
    fn ground(&mut self, area: SpawnArea, random: &mut Rng) -> Option<Vec3>;

    /// The objects of the map with their network numbers.
    fn objects(&self) -> Vec<(i32, MapObject)> {
        Vec::new()
    }

    /// Living players below this height die (`KillPlayerOutOfBounds`).
    fn kill_height(&self) -> Option<f32> {
        None
    }

    /// Whether a player here has reached the goal, stands on the hill or is out of the
    /// statue's sight (`RedLightSafeZone`).
    fn is_safe(&self, _player: Vec3) -> bool {
        false
    }

    /// Whether nothing and nobody hides this player, who is here, from the statue of Red
    /// Light Green Light.
    fn statue_sees(&self, _player: PlayerId, _at: Vec3) -> bool {
        true
    }

    /// The tiles of Tile Drive that a player here touches.
    fn tiles(&self, _player: Vec3) -> Vec<i32> {
        Vec::new()
    }

    /// The ground straight below.
    fn below(&self, position: Vec3) -> Vec3 {
        position
    }
}
