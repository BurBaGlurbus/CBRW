//! What the host's rules have to know about the loaded map. Positions keep the axes of the
//! packets.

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
    /// `GlassBreak`: a false stepping stone that breaks when somebody steps on it.
    Stone,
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

    /// Whether nothing hides a player here from the statue of Red Light Green Light.
    fn statue_sees(&self, _player: Vec3) -> bool {
        true
    }

    /// The tile of Tile Drive that a player here touches.
    fn tile(&self, _player: Vec3) -> Option<i32> {
        None
    }

    /// The ground straight below.
    fn below(&self, position: Vec3) -> Vec3 {
        position
    }
}
