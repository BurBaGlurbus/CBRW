//! Numbers that packets use for maps and game modes.
//!
//! `MapManager` and `GameModeManager` number their lists at startup, so these are the list
//! positions in the 1.362 build, not values stored in the assets. The Unity scene of each
//! map is matched by name; the rewrite's map files are named after that scene.

/// A map that a host can load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetMap {
    /// Unity build index of the scene, the `level{scene}` this project imports.
    pub scene: u32,
    pub name: &'static str,
}

/// `GameModeData.GameModeType`, which the rules check instead of the mode number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModeKind {
    Waiting,
    RedLightGreenLight,
    SteppingStones,
    Tag,
    HideAndSeek,
    BombTag,
    LightsOut,
    FallingPlatforms,
    KingOfTheHill,
    TileDrive,
    HatKing,
    Race,
    BustlingButtons,
    Practice,
    DeathFromAbove,
    BlockDrop,
    SnowBrawl,
    DodgeBall,
    CrabFight,
}

/// A game mode that a host can start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetMode {
    pub kind: ModeKind,
    pub name: &'static str,
    /// `GameModeData.modeTime`: seconds of play after the freeze.
    pub seconds: f32,
}

/// The Dorm, where every lobby starts (`MapManager.defaultMap`).
pub const DORM: i32 = 6;
/// The Waiting Room (`GameModeManager.defaultMode`).
pub const WAITING_ROOM: i32 = 0;

const fn map(scene: u32, name: &'static str) -> NetMap {
    NetMap { scene, name }
}

const fn mode(kind: ModeKind, name: &'static str, seconds: f32) -> NetMode {
    NetMode {
        kind,
        name,
        seconds,
    }
}

/// Every map, indexed by its network number.
pub const MAPS: [NetMap; 62] = [
    map(14, "Bitter Beach"),
    map(7, "Blueline"),
    map(18, "Cocky Containers"),
    map(50, "Color Climb"),
    map(51, "Crusty Rocks"),
    map(3, "Desert"),
    map(2, "Dorm"),
    map(12, "Funky Field"),
    map(5, "Glass Jump"),
    map(59, "Hasty Hill"),
    map(21, "Icy Crack"),
    map(6, "Icy Islands"),
    map(52, "Icy Rocks"),
    map(49, "Islands"),
    map(36, "Karlson"),
    map(62, "Lanky Lava"),
    map(54, "Lava Lake"),
    map(4, "Plains"),
    map(24, "Playground"),
    map(57, "Playground2"),
    map(44, "Return to Monke"),
    map(58, "Sandstorm"),
    map(46, "Slippery Slope"),
    map(60, "Small Color Climb"),
    map(45, "Small Glass Jump"),
    map(61, "Small Hill"),
    map(35, "Small Icy Islands"),
    map(15, "Small Islands"),
    map(69, "Small Playground"),
    map(34, "Snowtop"),
    map(8, "Splat"),
    map(41, "Splot"),
    map(9, "Sunny Saloon"),
    map(25, "Toxic Train"),
    map(63, "Twisted Towers"),
    map(42, "Mini Monke"),
    map(56, "Small Beach"),
    map(22, "Small Saloon"),
    map(33, "Small Containers"),
    map(26, "Tiny Town 2"),
    map(68, "Tiny Town"),
    map(67, "Dodgy Fields"),
    map(29, "Dodgy Ice"),
    map(13, "Dodgy Snow"),
    map(28, "Dodgy Streets"),
    map(16, "Sandy Islands"),
    map(17, "Small Sandy Islands"),
    map(19, "Cheeky Chamber"),
    map(31, "Lava Drop"),
    map(38, "Lava Dump"),
    map(32, "Peaceful Platform"),
    map(39, "Salty Island"),
    map(40, "Skybox"),
    map(43, "Saucy Stage"),
    map(47, "Lava Climb"),
    map(20, "Macaroni Mountain"),
    map(48, "Sussy Sandcastle"),
    map(11, "Sussy Slope"),
    map(10, "Sandy Stones"),
    map(64, "Crabfields"),
    map(65, "Crabheat"),
    map(66, "Crabland"),
];

/// Every mode, indexed by its network number.
pub const MODES: [NetMode; 19] = [
    mode(ModeKind::Waiting, "Waiting Room", 20.0),
    mode(ModeKind::RedLightGreenLight, "Red Light Green Light", 120.0),
    mode(ModeKind::KingOfTheHill, "King of The Hill", 120.0),
    mode(ModeKind::SteppingStones, "Stepping Stones", 140.0),
    mode(ModeKind::Tag, "Tag", 120.0),
    mode(ModeKind::HideAndSeek, "Hide and Seek", 90.0),
    mode(ModeKind::BombTag, "Bomb Tag", 120.0),
    mode(ModeKind::LightsOut, "Lights out", 90.0),
    mode(ModeKind::FallingPlatforms, "The Floor Is Lava", 140.0),
    mode(ModeKind::TileDrive, "Tile Drive", 120.0),
    mode(ModeKind::HatKing, "Hat King", 120.0),
    mode(ModeKind::Race, "Race", 150.0),
    mode(ModeKind::BustlingButtons, "Bustling Buttons", 250.0),
    mode(ModeKind::Practice, "Practice", 20.0),
    mode(ModeKind::DeathFromAbove, "Death From Above", 250.0),
    mode(ModeKind::BlockDrop, "Block Drop", 250.0),
    mode(ModeKind::SnowBrawl, "Snow Brawl", 120.0),
    mode(ModeKind::DodgeBall, "Dodgeball", 120.0),
    mode(ModeKind::CrabFight, "Crab Fight", 150.0),
];

fn at<T: Copy>(list: &[T], number: i32) -> Option<T> {
    list.get(usize::try_from(number).ok()?).copied()
}

/// The map with this network number.
pub fn net_map(number: i32) -> Option<NetMap> {
    at(&MAPS, number)
}

/// The mode with this network number.
pub fn net_mode(number: i32) -> Option<NetMode> {
    at(&MODES, number)
}

/// The network number of the map in Unity scene `level{scene}`.
pub fn map_number_of_scene(scene: u32) -> Option<i32> {
    let index = MAPS.iter().position(|map| map.scene == scene)?;
    i32::try_from(index).ok()
}
