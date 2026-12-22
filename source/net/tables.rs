//! Numbers that packets use for maps and game modes.
//!
//! `MapManager` and `GameModeManager` number their lists at startup, so these are the list
//! positions in the 1.362 build, not values stored in the assets. The Unity scene of each
//! map is matched by name; the rewrite's map files are named after that scene.

/// `Map.MapSize`: for how many players a map is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapSize {
    Small,
    Medium,
    Large,
    Any,
}

/// A map that a host can load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetMap {
    /// Unity build index of the scene, the `level{scene}` this project imports.
    pub scene: u32,
    pub name: &'static str,
    pub size: MapSize,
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
    /// `modeTime`: what the clocks in the map show until the round begins, however long it
    /// will be.
    pub shown_seconds: f32,
    /// `shortModeTime`, `mediumModeTime` and `longModeTime` of `GameModeData`.
    seconds: [f32; 3],
}

impl NetMode {
    /// Seconds of play after the freeze when this many players start (`GameMode.Init`
    /// `0x105C880`).
    pub fn seconds(&self, players: usize) -> f32 {
        match players {
            0..5 => self.seconds[0],
            5..10 => self.seconds[1],
            _ => self.seconds[2],
        }
    }
}

impl ModeKind {
    /// The number of the mode in packets.
    pub fn number(self) -> Option<usize> {
        MODES.iter().position(|mode| mode.kind == self)
    }

    /// The lobby and free play: no freeze, no timer and nobody is eliminated.
    pub fn is_free_play(self) -> bool {
        matches!(self, Self::Waiting | Self::Practice)
    }

    /// Players collect points, and those with the fewest are out.
    pub fn counts_points(self) -> bool {
        matches!(self, Self::KingOfTheHill | Self::HatKing)
    }

    /// An item shows who has a special role, so nobody can drop it.
    pub fn keeps_items(self) -> bool {
        matches!(self, Self::Tag | Self::BombTag | Self::HideAndSeek)
    }
}

/// The Dorm, where every lobby starts (`MapManager.defaultMap`).
pub const DORM: i32 = 6;
/// The Waiting Room (`GameModeManager.defaultMode`).
pub const WAITING_ROOM: i32 = 0;
/// Practice (`GameModeManager.practiceMode`).
pub const PRACTICE: i32 = 13;

const fn map(scene: u32, name: &'static str, size: MapSize) -> NetMap {
    NetMap { scene, name, size }
}

const fn mode(
    kind: ModeKind,
    name: &'static str,
    shown_seconds: f32,
    seconds: [f32; 3],
) -> NetMode {
    NetMode {
        kind,
        name,
        shown_seconds,
        seconds,
    }
}

/// Every map, indexed by its network number.
pub const MAPS: [NetMap; 62] = [
    map(14, "Bitter Beach", MapSize::Medium),
    map(7, "Blueline", MapSize::Large),
    map(18, "Cocky Containers", MapSize::Medium),
    map(50, "Color Climb", MapSize::Medium),
    map(51, "Crusty Rocks", MapSize::Any),
    map(3, "Desert", MapSize::Any),
    map(2, "Dorm", MapSize::Any),
    map(12, "Funky Field", MapSize::Large),
    map(5, "Glass Jump", MapSize::Medium),
    map(59, "Hasty Hill", MapSize::Medium),
    map(21, "Icy Crack", MapSize::Medium),
    map(6, "Icy Islands", MapSize::Medium),
    map(52, "Icy Rocks", MapSize::Any),
    map(49, "Islands", MapSize::Medium),
    map(36, "Karlson", MapSize::Medium),
    map(62, "Lanky Lava", MapSize::Medium),
    map(54, "Lava Lake", MapSize::Any),
    map(4, "Plains", MapSize::Any),
    map(24, "Playground", MapSize::Medium),
    map(57, "Playground2", MapSize::Medium),
    map(44, "Return to Monke", MapSize::Medium),
    map(58, "Sandstorm", MapSize::Medium),
    map(46, "Slippery Slope", MapSize::Any),
    map(60, "Small Color Climb", MapSize::Small),
    map(45, "Small Glass Jump", MapSize::Small),
    map(61, "Small Hill", MapSize::Small),
    map(35, "Small Icy Islands", MapSize::Small),
    map(15, "Small Islands", MapSize::Small),
    map(69, "Small Playground", MapSize::Small),
    map(34, "Snowtop", MapSize::Medium),
    map(8, "Splat", MapSize::Medium),
    map(41, "Splot", MapSize::Medium),
    map(9, "Sunny Saloon", MapSize::Any),
    map(25, "Toxic Train", MapSize::Medium),
    map(63, "Twisted Towers", MapSize::Medium),
    map(42, "Mini Monke", MapSize::Small),
    map(56, "Small Beach", MapSize::Small),
    map(22, "Small Saloon", MapSize::Small),
    map(33, "Small Containers", MapSize::Small),
    map(26, "Tiny Town 2", MapSize::Small),
    map(68, "Tiny Town", MapSize::Small),
    map(67, "Dodgy Fields", MapSize::Any),
    map(29, "Dodgy Ice", MapSize::Any),
    map(13, "Dodgy Snow", MapSize::Any),
    map(28, "Dodgy Streets", MapSize::Any),
    map(16, "Sandy Islands", MapSize::Medium),
    map(17, "Small Sandy Islands", MapSize::Small),
    map(19, "Cheeky Chamber", MapSize::Any),
    map(31, "Lava Drop", MapSize::Any),
    map(38, "Lava Dump", MapSize::Any),
    map(32, "Peaceful Platform", MapSize::Any),
    map(39, "Salty Island", MapSize::Any),
    map(40, "Skybox", MapSize::Any),
    map(43, "Saucy Stage", MapSize::Any),
    map(47, "Lava Climb", MapSize::Any),
    map(20, "Macaroni Mountain", MapSize::Any),
    map(48, "Sussy Sandcastle", MapSize::Any),
    map(11, "Sussy Slope", MapSize::Any),
    map(10, "Sandy Stones", MapSize::Any),
    map(64, "Crabfields", MapSize::Any),
    map(65, "Crabheat", MapSize::Any),
    map(66, "Crabland", MapSize::Any),
];

/// Every mode, indexed by its network number.
pub const MODES: [NetMode; 19] = [
    mode(ModeKind::Waiting, "Waiting Room", 20.0, [60.0, 90.0, 120.0]),
    mode(
        ModeKind::RedLightGreenLight,
        "Red Light Green Light",
        120.0,
        [120.0, 120.0, 120.0],
    ),
    mode(
        ModeKind::KingOfTheHill,
        "King of The Hill",
        120.0,
        [60.0, 80.0, 120.0],
    ),
    mode(
        ModeKind::SteppingStones,
        "Stepping Stones",
        140.0,
        [60.0, 90.0, 120.0],
    ),
    mode(ModeKind::Tag, "Tag", 120.0, [50.0, 80.0, 100.0]),
    mode(
        ModeKind::HideAndSeek,
        "Hide and Seek",
        90.0,
        [45.0, 60.0, 100.0],
    ),
    mode(ModeKind::BombTag, "Bomb Tag", 120.0, [60.0, 90.0, 120.0]),
    mode(ModeKind::LightsOut, "Lights out", 90.0, [50.0, 70.0, 90.0]),
    mode(
        ModeKind::FallingPlatforms,
        "The Floor Is Lava",
        140.0,
        [80.0, 100.0, 120.0],
    ),
    mode(ModeKind::TileDrive, "Tile Drive", 120.0, [40.0, 50.0, 60.0]),
    mode(ModeKind::HatKing, "Hat King", 120.0, [50.0, 80.0, 100.0]),
    mode(ModeKind::Race, "Race", 150.0, [150.0, 150.0, 150.0]),
    mode(
        ModeKind::BustlingButtons,
        "Bustling Buttons",
        250.0,
        [250.0, 250.0, 250.0],
    ),
    mode(ModeKind::Practice, "Practice", 20.0, [60.0, 90.0, 120.0]),
    mode(
        ModeKind::DeathFromAbove,
        "Death From Above",
        250.0,
        [90.0, 90.0, 110.0],
    ),
    mode(
        ModeKind::BlockDrop,
        "Block Drop",
        250.0,
        [90.0, 90.0, 110.0],
    ),
    mode(ModeKind::SnowBrawl, "Snow Brawl", 120.0, [60.0, 80.0, 90.0]),
    mode(ModeKind::DodgeBall, "Dodgeball", 120.0, [60.0, 80.0, 90.0]),
    mode(
        ModeKind::CrabFight,
        "Crab Fight",
        150.0,
        [150.0, 150.0, 150.0],
    ),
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
