//! Authoritative match, player vitals, inventory, spectator, and Red Light Green Light state.
//!
//! Kept strictly free of rendering/UI details so future server-authoritative networking can drive
//! the exact same state transitions without rewriting game modes.

use crate::sound::PcmClip;
use bevy::{
    asset::RenderAssetUsages,
    audio::Volume,
    image::{CompressedImageFormats, ImageSampler, ImageType},
    prelude::*,
};
use rodio::buffer::SamplesBuffer;
use serde::Deserialize;
use std::{collections::HashMap, fs, io, num::NonZero, path::PathBuf, process::Command};

/// Default Crab Game player maximum health (`PlayerStatus.maxHp = 100`).
pub const PLAYER_MAX_HP: f32 = 100.0;
/// Empty-hand punch/shove tuning (measured Crab Game `PunchPlayers` feel).
pub const PUNCH_DAMAGE: f32 = 10.0;
pub const PUNCH_KNOCKBACK: f32 = 17.5;
pub const PUNCH_COOLDOWN: f32 = 0.52;
pub const PUNCH_RANGE: f32 = 2.8;
/// Horizontal speed threshold above which a player is caught moving during Red Light (`m/s`).
pub const RLGL_MOVE_SPEED_THRESHOLD: f32 = 0.45;
/// Camera angular speed threshold during Red Light (`deg/s`) — turning camera counts as movement in Crab Game!
pub const RLGL_LOOK_SPEED_THRESHOLD_DEG: f32 = 24.0;
/// Grace period right after Red Light triggers so human players can react (`s`).
pub const RLGL_RED_GRACE_SECS: f32 = 0.42;
/// Duration of the Giant Doll's 180-degree turn (`StatueTurn` cue).
pub const RLGL_TURN_SECS: f32 = 0.72;

// ---------------------------------------------------------------------------
// Imported Gameplay Manifest (`target/gameplay/gameplay.json`, version 2)
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone, Debug)]
pub struct AudioEntrySpec {
    pub file: String,
    pub sample_rate: u32,
    pub channels: u16,
    #[allow(dead_code)]
    pub duration: f32,
}

#[derive(Deserialize, Clone, Debug)]
pub struct StatueSubmeshSpec {
    #[allow(dead_code)]
    pub material_name: String,
    pub color: [f32; 3],
    pub texture: Option<String>,
    pub byte_offset: usize,
    pub vert_count: usize,
}

#[derive(Deserialize, Clone, Debug)]
pub struct StatuePartSpec {
    #[allow(dead_code)]
    pub name: String,
    pub submeshes: Vec<StatueSubmeshSpec>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct RlglArenaSpec {
    pub level_id: u32,
    #[allow(dead_code)]
    pub name: String,
    pub spawn_center: [f32; 3],
    pub statue_pos: [f32; 3],
    pub statue_scale: f32,
    pub finish_z: f32,
    pub freeze_seconds: f32,
    pub round_seconds: f32,
    pub timer_boards: Vec<[f32; 3]>,
    pub intro_description: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct WeaponSpec {
    pub id: String,
    pub name: String,
    pub mesh_name: String,
    pub icon: String,
    pub kind: String, // "melee" | "ranged"
    pub damage: f32,
    pub knockback: f32,
    pub range: f32,
    pub cooldown: f32,
    pub max_ammo: u32,
    pub reserve_ammo: u32,
    pub reload_time: f32,
    #[allow(dead_code)]
    pub use_sfx: String,
    #[allow(dead_code)]
    pub hit_sfx: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct GlassArenaSpec {
    pub level: u32,
    #[allow(dead_code)]
    pub name: String,
    pub tile_size: [f32; 3],
    pub tile_y: f32,
    pub left_x: f32,
    pub right_x: f32,
    pub row_zs: Vec<f32>,
    pub finish_z: f32,
    pub finish_pos: [f32; 3],
    pub fall_kill_y: f32,
}

#[derive(Deserialize, Clone, Debug)]
pub struct LavaArenaSpec {
    pub level: u32,
    #[allow(dead_code)]
    pub name: String,
    pub start_y: f32,
    pub max_y: f32,
    pub rise_speed: f32,
    pub goal_pos: [f32; 3],
}

#[derive(Deserialize, Clone, Debug, Resource)]
pub struct GameplayManifest {
    pub version: u32,
    pub audio: HashMap<String, AudioEntrySpec>,
    #[serde(default)]
    #[allow(dead_code)]
    pub textures: HashMap<String, String>,
    #[serde(default)]
    pub statue_meshes: Vec<StatuePartSpec>,
    pub weapons: Vec<WeaponSpec>,
    pub rlgl_arenas: Vec<RlglArenaSpec>,
    #[serde(default)]
    pub glass_arenas: Vec<GlassArenaSpec>,
    #[serde(default)]
    pub lava_arenas: Vec<LavaArenaSpec>,
}

impl GameplayManifest {
    pub fn weapon_by_id(&self, id: &str) -> Option<&WeaponSpec> {
        self.weapons.iter().find(|w| w.id == id)
    }

    pub fn rlgl_for_level(&self, level_id: u32) -> Option<&RlglArenaSpec> {
        self.rlgl_arenas.iter().find(|a| a.level_id == level_id)
    }

    pub fn glass_for_level(&self, level_id: u32) -> Option<&GlassArenaSpec> {
        self.glass_arenas.iter().find(|a| a.level == level_id)
    }

    pub fn lava_for_level(&self, level_id: u32) -> Option<&LavaArenaSpec> {
        self.lava_arenas.iter().find(|a| a.level == level_id)
    }
}

/// Decoded Steam gameplay audio handles (`target/gameplay/*.pcm`).
#[derive(Resource, Default)]
pub struct GameplayAudio {
    pub clips: HashMap<String, Handle<PcmClip>>,
}

impl GameplayAudio {
    pub fn play(&self, commands: &mut Commands, key: &str, volume: f32, master: f32) {
        if let Some(handle) = self.clips.get(key) {
            let v = (volume * master).clamp(0.0, 1.0);
            if v > 0.001 {
                commands.spawn((
                    AudioPlayer(handle.clone()),
                    PlaybackSettings::DESPAWN.with_volume(Volume::Linear(v)),
                ));
            }
        }
    }
}

/// Loaded Steam UI sprites, StatueFinal Face/Denim textures, and StatueFinal raw skinned mesh buffer.
#[derive(Resource, Default)]
pub struct GameplayVisualAssets {
    pub jeff_icon: Option<Handle<Image>>,
    pub hollow_circle: Option<Handle<Image>>,
    pub solid_circle: Option<Handle<Image>>,
    pub vignette: Option<Handle<Image>>,
    pub left_vignette: Option<Handle<Image>>,
    pub statue_face: Option<Handle<Image>>,
    pub statue_denim: Option<Handle<Image>>,
    pub weapon_icons: HashMap<String, Handle<Image>>,
    pub statue_bin: Vec<u8>,
}

pub fn gameplay_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/gameplay")
}

/// Ensure `target/gameplay/gameplay.json` (version 4) exists, running `importers/import_gameplay.py` if needed.
pub fn ensure_gameplay_imported() -> io::Result<GameplayManifest> {
    let dir = gameplay_dir();
    let json_path = dir.join("gameplay.json");
    let mut needs_import = !json_path.is_file()
        || !dir.join("statue_meshes.bin").is_file()
        || !dir.join("ui/vignette.png").is_file()
        || !dir.join("ui/GradientLeftLong.png").is_file();
    if !needs_import {
        if let Ok(text) = fs::read_to_string(&json_path) {
            if let Ok(m) = serde_json::from_str::<GameplayManifest>(&text) {
                if m.version >= 4 {
                    return Ok(m);
                }
            }
        }
        needs_import = true;
    }
    if needs_import {
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("importers/import_gameplay.py");
        let status = Command::new("uv")
            .args([
                "run",
                "--no-project",
                "--with",
                "UnityPy",
                "--with",
                "numpy",
                "--with",
                "Pillow",
                "python",
            ])
            .arg(&script)
            .status();
        let ok = status.map(|s| s.success()).unwrap_or(false);
        if !ok || !json_path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("Failed to generate {}", json_path.display()),
            ));
        }
    }
    let text = fs::read_to_string(&json_path)?;
    serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn load_gameplay_audio(
    manifest: &GameplayManifest,
    clips: &mut Assets<PcmClip>,
) -> GameplayAudio {
    let dir = gameplay_dir();
    let mut map = HashMap::new();
    for (key, spec) in &manifest.audio {
        let path = dir.join(&spec.file);
        if let Ok(raw) = fs::read(&path) {
            // Format from import_gameplay.py v2: <II (channels:u32, sample_rate:u32) + f32 PCM samples
            if raw.len() >= 12 {
                let ch = u32::from_le_bytes(raw[0..4].try_into().unwrap()) as u16;
                let sr = u32::from_le_bytes(raw[4..8].try_into().unwrap());
                let pcm_bytes = &raw[8..];
                if pcm_bytes.len() % 4 == 0 && ch > 0 && sr > 0 {
                    let samples: Vec<f32> = pcm_bytes
                        .chunks_exact(4)
                        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .collect();
                    if let (Some(ch_nz), Some(sr_nz)) = (NonZero::new(ch), NonZero::new(sr)) {
                        let buf = SamplesBuffer::new(ch_nz, sr_nz, samples);
                        map.insert(key.clone(), clips.add(PcmClip(buf)));
                        continue;
                    }
                }
            }
            // Fallback legacy raw i16 format
            if raw.len() >= 2 && raw.len() % 2 == 0 {
                let samples: Vec<f32> = raw
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                    .collect();
                if let (Some(ch), Some(sr)) =
                    (NonZero::new(spec.channels), NonZero::new(spec.sample_rate))
                {
                    let buf = SamplesBuffer::new(ch, sr, samples);
                    map.insert(key.clone(), clips.add(PcmClip(buf)));
                }
            }
        }
    }
    GameplayAudio { clips: map }
}

fn load_ui_png(rel: &str, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    let bytes = fs::read(gameplay_dir().join(rel)).ok()?;
    let img = Image::from_buffer(
        &bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::Default,
        RenderAssetUsages::RENDER_WORLD,
    )
    .ok()?;
    Some(images.add(img))
}

pub fn load_gameplay_visuals(
    manifest: &GameplayManifest,
    images: &mut Assets<Image>,
) -> GameplayVisualAssets {
    let mut weapon_icons = HashMap::new();
    for w in &manifest.weapons {
        if let Some(h) = load_ui_png(&w.icon, images) {
            weapon_icons.insert(w.id.clone(), h);
        }
    }
    let statue_bin = fs::read(gameplay_dir().join("statue_meshes.bin")).unwrap_or_default();
    GameplayVisualAssets {
        jeff_icon: load_ui_png("ui/Jeff_icon.png", images),
        hollow_circle: load_ui_png("ui/HollowCircle.png", images),
        solid_circle: load_ui_png("ui/Circle.png", images),
        vignette: load_ui_png("ui/vignette.png", images),
        left_vignette: load_ui_png("ui/GradientLeftLong.png", images),
        statue_face: load_ui_png("ui/StatueFace.png", images),
        statue_denim: load_ui_png("ui/StatueDenim.png", images),
        weapon_icons,
        statue_bin,
    }
}

// ---------------------------------------------------------------------------
// Authoritative Match & Round State Machine
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum MatchPhase {
    /// Free exploration / noclip sandbox (no active round).
    Inactive,
    /// Pre-round freeze countdown at spawn (`5.0 s`), displaying Steam's left-side `IntroUI`.
    Freeze { remaining: f32 },
    /// Active gameplay round (`120.0 s` for RLGL / `90.0 s` for Brawl).
    Playing { remaining: f32 },
    /// Post-round hold before transitioning to Victory Screen or restarting.
    RoundOver {
        remaining: f32,
        winner_name: String,
        local_won: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum LightPhase {
    Green { remaining: f32 },
    TurningToRed { progress: f32 },
    Red { remaining: f32, grace: f32 },
    TurningToGreen { progress: f32 },
}

#[derive(Clone, Debug)]
pub struct RedLightState {
    pub light: LightPhase,
    /// Doll facing yaw in radians (`0.0` = facing `-Z` tree away from players, `PI` = facing `+Z` players).
    pub doll_yaw: f32,
    pub finish_z: f32,
    pub statue_pos: Vec3,
    #[allow(dead_code)]
    pub statue_scale: f32,
    pub cycles: u32,
}

impl RedLightState {
    pub fn from_arena(arena: &RlglArenaSpec) -> Self {
        Self {
            light: LightPhase::Green { remaining: 4.5 },
            doll_yaw: 0.0,
            finish_z: arena.finish_z,
            statue_pos: Vec3::from_array(arena.statue_pos),
            statue_scale: arena.statue_scale,
            cycles: 0,
        }
    }

    pub fn is_pos_safe(&self, pos: Vec3) -> bool {
        pos.z <= self.finish_z
    }

    pub fn is_red_scanning(&self) -> bool {
        matches!(self.light, LightPhase::Red { grace, .. } if grace <= 0.0)
    }

    pub fn is_red_visual(&self) -> bool {
        matches!(
            self.light,
            LightPhase::TurningToRed { .. } | LightPhase::Red { .. }
        )
    }
}

// ---------------------------------------------------------------------------
// Pluggable Minigame Modes & Authoritative Tournament LobbySession
// ---------------------------------------------------------------------------

/// Pluggable Crab Game minigame modes wired into `LobbySession` and `MatchState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameModeKind {
    RedLightGreenLight,
    SteppingStones,
    LightsOut,
    BombTag,
    LavaRise,
    ArenaBrawl,
}

impl GameModeKind {
    /// Resolve the signature Crab Game mode for any of the 67 ported maps.
    pub fn for_level(level_id: u32) -> Self {
        match level_id {
            3 | 4 => Self::RedLightGreenLight,
            5 | 45 => Self::SteppingStones,
            2 => Self::LightsOut,
            14 | 18 | 24 | 33 | 56 | 68 | 69 => Self::BombTag,
            30 | 47 | 62 => Self::LavaRise,
            _ => Self::ArenaBrawl,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::RedLightGreenLight => "Red Light Green Light",
            Self::SteppingStones => "Stepping Stones",
            Self::LightsOut => "Lights Out",
            Self::BombTag => "Bomb Tag",
            Self::LavaRise => "Floor is Lava",
            Self::ArenaBrawl => "Arena Brawl",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::RedLightGreenLight => {
                "Sprint toward the giant doll on GREEN LIGHT.\nFreeze both movement and camera on RED LIGHT - or hide behind rocks!\nReach the finish line before time runs out."
            }
            Self::SteppingStones => {
                "Cross the glass bridge to the far platform.\nEach row has one solid glass panel and one fragile fake panel.\nWatch where others step - falling off eliminates you!"
            }
            Self::LightsOut => {
                "The Dorm lights are about to go out!\nGrab melee weapons from the floor and survive in the dark.\nAnyone still standing when the timer hits zero advances."
            }
            Self::BombTag => {
                "A live bomb is armed on one player!\nPunch or push another player (LMB) to pass the bomb before it detonates.\nLast survivors standing advance to the next round."
            }
            Self::LavaRise => {
                "Molten lava is rising from below!\nClimb the platforms and stay above the lava until the timer ends.\nTouching the lava burns rapidly - reach high ground!"
            }
            Self::ArenaBrawl => {
                "Grab weapons from the arena floor (E) and fight!\nPush, melee, or shoot opponents (LMB) to eliminate them.\nLast survivor standing wins the round."
            }
        }
    }

    pub fn round_seconds(self) -> f32 {
        match self {
            Self::RedLightGreenLight => 120.0,
            Self::SteppingStones => 75.0,
            Self::LightsOut => 55.0,
            Self::BombTag => 65.0,
            Self::LavaRise => 70.0,
            Self::ArenaBrawl => 90.0,
        }
    }
}

/// Authoritative Stepping Stones / Glass Bridge state (`level5` & `level45`).
#[derive(Clone, Debug)]
pub struct SteppingStonesState {
    pub finish_z: f32,
    pub finish_pos: Vec3,
    pub fall_kill_y: f32,
    pub tile_y: f32,
    pub tile_size: Vec3,
    pub left_x: f32,
    pub right_x: f32,
    pub row_zs: Vec<f32>,
    /// For each row, `true` means the right tile (`side == 1`) is solid and left (`side == 0`) shatters.
    pub row_solid_right: Vec<bool>,
    /// Tracks shattered `[left, right]` panels per row so AI bots remember safe paths.
    pub row_shattered: Vec<[bool; 2]>,
}

impl SteppingStonesState {
    pub fn from_arena(arena: &GlassArenaSpec, seed: u64) -> Self {
        let mut s = seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut row_solid_right = Vec::with_capacity(arena.row_zs.len());
        for _ in 0..arena.row_zs.len() {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            row_solid_right.push(((s >> 33) & 1) == 1);
        }
        Self {
            finish_z: arena.finish_z,
            finish_pos: Vec3::from_array(arena.finish_pos),
            fall_kill_y: arena.fall_kill_y,
            tile_y: arena.tile_y,
            tile_size: Vec3::from_array(arena.tile_size),
            left_x: arena.left_x,
            right_x: arena.right_x,
            row_zs: arena.row_zs.clone(),
            row_shattered: vec![[false, false]; arena.row_zs.len()],
            row_solid_right,
        }
    }

    pub fn is_tile_solid(&self, row: usize, side: usize) -> bool {
        self.row_solid_right
            .get(row)
            .map(|&right_solid| (side == 1) == right_solid)
            .unwrap_or(true)
    }

    pub fn is_pos_safe(&self, pos: Vec3) -> bool {
        pos.z <= self.finish_z && pos.y > self.fall_kill_y + 4.0
    }
}

/// Authoritative Lights Out state (`level2` Dorm).
#[derive(Clone, Debug)]
pub struct LightsOutState {
    pub lights_off: bool,
    pub dim_factor: f32,
    pub flicker_phase: f32,
    pub triggered_sfx: bool,
}

impl Default for LightsOutState {
    fn default() -> Self {
        Self {
            lights_off: false,
            dim_factor: 1.0,
            flicker_phase: 0.0,
            triggered_sfx: false,
        }
    }
}

/// Authoritative Bomb Tag state (Bitter Beach, Containers, Playground, Tiny Town).
#[derive(Clone, Debug)]
pub struct BombTagState {
    /// Roster player ID (`0` = local player, `1..=11` = bot) currently holding the bomb.
    pub holder_id: Option<u32>,
    pub holder_name: String,
    pub bomb_timer: f32,
    pub pass_cooldown: f32,
    pub fuse_sfx_timer: f32,
    pub explosions: u32,
}

impl Default for BombTagState {
    fn default() -> Self {
        Self {
            holder_id: None,
            holder_name: String::new(),
            bomb_timer: 12.0,
            pass_cooldown: 0.0,
            fuse_sfx_timer: 0.0,
            explosions: 0,
        }
    }
}

/// Authoritative Floor is Lava / Lava Climb state (`level47`, `level62`, `level30`).
#[derive(Clone, Debug)]
pub struct LavaRiseState {
    pub start_y: f32,
    pub current_y: f32,
    pub max_y: f32,
    pub rise_speed: f32,
    pub goal_pos: Vec3,
    pub burn_sfx_timer: f32,
}

impl LavaRiseState {
    pub fn from_arena(arena: &LavaArenaSpec) -> Self {
        Self {
            start_y: arena.start_y,
            current_y: arena.start_y,
            max_y: arena.max_y,
            rise_speed: arena.rise_speed,
            goal_pos: Vec3::from_array(arena.goal_pos),
            burn_sfx_timer: 0.0,
        }
    }
}

/// One participant in a multi-round Crab Game tournament (local player = ID `0`, bots = `1..=11`).
/// Designed as a clean, serializable server-authoritative roster for future `source/net/` multiplayer.
#[derive(Clone, Debug)]
pub struct RosterPlayer {
    pub id: u32,
    pub name: String,
    pub is_local: bool,
    pub alive: bool,
    pub kills: u32,
    pub hair_key: String,
    pub outfit_color: Option<[f32; 3]>,
}

/// Scheduled round entry in a multi-round Crab Game tournament.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoundSlot {
    pub level_id: u32,
    pub map_name: &'static str,
    pub mode: GameModeKind,
}

/// Default 5-round Crab Game tournament playlist rotating through every implemented minigame.
pub const TOURNAMENT_SCHEDULE: &[RoundSlot] = &[
    RoundSlot {
        level_id: 4,
        map_name: "Plains",
        mode: GameModeKind::RedLightGreenLight,
    },
    RoundSlot {
        level_id: 5,
        map_name: "Glass Jump",
        mode: GameModeKind::SteppingStones,
    },
    RoundSlot {
        level_id: 2,
        map_name: "Dorm",
        mode: GameModeKind::LightsOut,
    },
    RoundSlot {
        level_id: 14,
        map_name: "Bitter Beach",
        mode: GameModeKind::BombTag,
    },
    RoundSlot {
        level_id: 47,
        map_name: "Lava climb",
        mode: GameModeKind::LavaRise,
    },
];

pub const BOT_ROSTER_NAMES: &[&str] = &[
    "Player 002",
    "Player 067",
    "Player 101",
    "Player 199",
    "Player 218",
    "Player 240",
    "Player 322",
    "Player 369",
    "Player 411",
    "Player 456",
    "Player 001",
];

/// Authoritative multi-round tournament session surviving across `Dorm -> Loading -> Map -> WinScreen`.
#[derive(Resource, Clone, Debug)]
pub struct LobbySession {
    pub active_tournament: bool,
    pub roster: Vec<RosterPlayer>,
    pub schedule: Vec<RoundSlot>,
    pub current_round: usize,
    pub waiting_countdown: f32,
    pub winner_name: String,
    pub seed: u64,
}

impl Default for LobbySession {
    fn default() -> Self {
        Self {
            active_tournament: false,
            roster: Self::build_default_roster(),
            schedule: TOURNAMENT_SCHEDULE.to_vec(),
            current_round: 0,
            waiting_countdown: 6.0,
            winner_name: "You".into(),
            seed: 0xC4AB_2026,
        }
    }
}

impl LobbySession {
    pub fn build_default_roster() -> Vec<RosterPlayer> {
        let mut r = Vec::with_capacity(12);
        r.push(RosterPlayer {
            id: 0,
            name: "You".into(),
            is_local: true,
            alive: true,
            kills: 0,
            hair_key: "Hair0".into(),
            outfit_color: None,
        });
        for (i, &name) in BOT_ROSTER_NAMES.iter().enumerate() {
            r.push(RosterPlayer {
                id: (i + 1) as u32,
                name: name.into(),
                is_local: false,
                alive: true,
                kills: 0,
                hair_key: "Hair0".into(),
                outfit_color: None,
            });
        }
        r
    }

    pub fn start_new_tournament(&mut self, seed: u64) {
        self.active_tournament = true;
        self.roster = Self::build_default_roster();
        self.schedule = TOURNAMENT_SCHEDULE.to_vec();
        self.current_round = 0;
        self.waiting_countdown = 6.0;
        self.winner_name = "You".into();
        self.seed = seed.wrapping_add(1);
    }

    pub fn mark_eliminated(&mut self, id: u32) {
        if let Some(p) = self.roster.iter_mut().find(|p| p.id == id) {
            p.alive = false;
        }
    }

    pub fn alive_count(&self) -> u32 {
        self.roster.iter().filter(|p| p.alive).count() as u32
    }

    pub fn alive_bots(&self) -> Vec<&RosterPlayer> {
        self.roster
            .iter()
            .filter(|p| !p.is_local && p.alive)
            .collect()
    }

    pub fn local_alive(&self) -> bool {
        self.roster
            .iter()
            .find(|p| p.is_local)
            .map(|p| p.alive)
            .unwrap_or(false)
    }

    pub fn current_slot(&self) -> Option<RoundSlot> {
        self.schedule.get(self.current_round).copied()
    }

    /// Advance the tournament after a round finishes.
    /// Returns `Some(next_slot)` if `>= 2` players remain and another round is scheduled;
    /// otherwise selects the tournament champion in `winner_name` and returns `None` (go to `WinScreen`).
    pub fn advance_after_round(&mut self) -> Option<RoundSlot> {
        let alive: Vec<&RosterPlayer> = self.roster.iter().filter(|p| p.alive).collect();
        if alive.len() <= 1 {
            self.winner_name = alive
                .first()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "You".into());
            self.active_tournament = false;
            return None;
        }
        if self.current_round + 1 < self.schedule.len() {
            self.current_round += 1;
            self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(17);
            return self.current_slot();
        }
        // Final round finished with multiple survivors: local survivor or highest-kill survivor wins!
        let champ = alive
            .iter()
            .max_by_key(|p| (p.is_local as u32 * 1000) + p.kills)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "You".into());
        self.winner_name = champ;
        self.active_tournament = false;
        None
    }
}

/// Clean client->authoritative-server action messages (ready for future `source/net/` transport).
#[derive(Message, Clone, Debug)]
#[allow(dead_code)]
pub enum PlayerAction {
    PassBomb {
        from_id: u32,
        to_id: u32,
    },
    StepGlassTile {
        player_id: u32,
        row: usize,
        side: usize,
    },
}

/// Clean authoritative-server->presentation event messages.
#[derive(Message, Clone, Debug)]
#[allow(dead_code)]
pub enum MatchEvent {
    Eliminated {
        player_id: u32,
        name: String,
        reason: String,
    },
    BombPassed {
        new_holder_id: u32,
        new_holder_name: String,
    },
    GlassShattered {
        row: usize,
        side: usize,
    },
}

#[derive(Clone, Debug)]
pub enum ActiveModeRules {
    FreeRoam,
    RedLightGreenLight(RedLightState),
    SteppingStones(SteppingStonesState),
    LightsOut(LightsOutState),
    BombTag(BombTagState),
    LavaRise(LavaRiseState),
    Brawl,
}

impl ActiveModeRules {
    #[allow(dead_code)]
    pub fn kind(&self) -> GameModeKind {
        match self {
            Self::RedLightGreenLight(_) => GameModeKind::RedLightGreenLight,
            Self::SteppingStones(_) => GameModeKind::SteppingStones,
            Self::LightsOut(_) => GameModeKind::LightsOut,
            Self::BombTag(_) => GameModeKind::BombTag,
            Self::LavaRise(_) => GameModeKind::LavaRise,
            Self::FreeRoam | Self::Brawl => GameModeKind::ArenaBrawl,
        }
    }
}

#[derive(Clone, Debug)]
pub struct HudAlert {
    pub title: String,
    pub subtitle: String,
    pub color: [f32; 3],
    pub remaining: f32,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ChatEntry {
    pub text: String,
    pub color: [f32; 3],
    pub age: f32,
}

/// Authoritative match controller resource.
#[derive(Resource)]
pub struct MatchState {
    pub phase: MatchPhase,
    pub rules: ActiveModeRules,
    pub round_number: u32,
    pub map_id: u32,
    pub map_name: String,
    pub mode_title: String,
    pub mode_description: String,
    /// When set before entering `AppMode::Map`, auto-starts a playable match immediately.
    pub pending_auto_start: bool,
    /// True during automated `--rlgl-preview` capture (starts mid-round with bots running).
    pub preview_capture: bool,
    pub intro_dismissed: bool,
    pub alert: Option<HudAlert>,
    pub chat_log: Vec<ChatEntry>,
    pub alive_count: u32,
    pub total_count: u32,
    pub safe_count: u32,
    pub transitioned_to_win: bool,
}

impl Default for MatchState {
    fn default() -> Self {
        Self {
            phase: MatchPhase::Inactive,
            rules: ActiveModeRules::FreeRoam,
            round_number: 0,
            map_id: 4,
            map_name: "Plains".into(),
            mode_title: "Red Light Green Light".into(),
            mode_description: String::new(),
            pending_auto_start: false,
            preview_capture: false,
            intro_dismissed: false,
            alert: None,
            chat_log: Vec::new(),
            alive_count: 1,
            total_count: 1,
            safe_count: 0,
            transitioned_to_win: false,
        }
    }
}

impl MatchState {
    pub fn is_active(&self) -> bool {
        !matches!(self.phase, MatchPhase::Inactive)
    }

    pub fn push_alert(
        &mut self,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        color: [f32; 3],
        secs: f32,
    ) {
        self.alert = Some(HudAlert {
            title: title.into(),
            subtitle: subtitle.into(),
            color,
            remaining: secs,
        });
    }

    pub fn push_chat(&mut self, text: impl Into<String>, color: [f32; 3]) {
        self.chat_log.push(ChatEntry {
            text: text.into(),
            color,
            age: 0.0,
        });
        if self.chat_log.len() > 7 {
            self.chat_log.remove(0);
        }
    }

    pub fn time_remaining(&self) -> f32 {
        match self.phase {
            MatchPhase::Freeze { remaining }
            | MatchPhase::Playing { remaining }
            | MatchPhase::RoundOver { remaining, .. } => remaining.max(0.0),
            MatchPhase::Inactive => 0.0,
        }
    }

    pub fn freeze_remaining(&self) -> f32 {
        match self.phase {
            MatchPhase::Freeze { remaining } => remaining.max(0.0),
            _ => 0.0,
        }
    }
}

// ---------------------------------------------------------------------------
// Local Player Vitals, Inventory (4 Crab Game Slots), and Spectator State
// ---------------------------------------------------------------------------

#[derive(Resource, Clone, Debug)]
pub struct PlayerVitals {
    pub hp: f32,
    pub max_hp: f32,
    pub alive: bool,
    pub safe: bool,
    pub damage_flash: f32,
    pub hitmarker_flash: f32,
    pub eliminated_reason: Option<String>,
    pub kills: u32,
    pub last_look_yaw: f32,
    pub last_look_pitch: f32,
    /// Brief fall-damage immunity right after round spawn (for elevated SpawnZone maps like Lava Climb).
    pub spawn_grace: f32,
}

impl Default for PlayerVitals {
    fn default() -> Self {
        Self {
            hp: PLAYER_MAX_HP,
            max_hp: PLAYER_MAX_HP,
            alive: true,
            safe: false,
            damage_flash: 0.0,
            hitmarker_flash: 0.0,
            eliminated_reason: None,
            kills: 0,
            last_look_yaw: 0.0,
            last_look_pitch: 0.0,
            spawn_grace: 2.2,
        }
    }
}

impl PlayerVitals {
    pub fn reset(&mut self) {
        self.hp = self.max_hp;
        self.alive = true;
        self.safe = false;
        self.damage_flash = 0.0;
        self.hitmarker_flash = 0.0;
        self.eliminated_reason = None;
    }

    /// Apply damage and return `true` if this hit killed the player.
    pub fn apply_damage(&mut self, amount: f32, reason: &str) -> bool {
        if !self.alive || amount <= 0.0 {
            return false;
        }
        self.hp = (self.hp - amount).max(0.0);
        self.damage_flash = (self.damage_flash + (amount / 45.0).clamp(0.35, 1.0)).min(1.0);
        if self.hp <= 0.0 {
            self.alive = false;
            self.eliminated_reason = Some(reason.to_string());
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug)]
pub struct ItemSlot {
    pub weapon_id: String,
    #[allow(dead_code)]
    pub name: String,
    pub ammo: u32,
    pub reserve: u32,
}

#[derive(Resource, Clone, Debug)]
pub struct InventoryState {
    pub slots: [Option<ItemSlot>; 4],
    pub selected: usize,
    pub attack_cooldown: f32,
    pub swing_anim: f32,
    pub recoil_anim: f32,
    pub reload_timer: f32,
    pub reload_duration: f32,
    pub nearby_pickup_label: Option<String>,
}

impl Default for InventoryState {
    fn default() -> Self {
        Self {
            slots: [None, None, None, None],
            selected: 0,
            attack_cooldown: 0.0,
            swing_anim: 0.0,
            recoil_anim: 0.0,
            reload_timer: 0.0,
            reload_duration: 0.0,
            nearby_pickup_label: None,
        }
    }
}

impl InventoryState {
    pub fn reset(&mut self) {
        self.slots = [None, None, None, None];
        self.selected = 0;
        self.attack_cooldown = 0.0;
        self.swing_anim = 0.0;
        self.recoil_anim = 0.0;
        self.reload_timer = 0.0;
        self.reload_duration = 0.0;
        self.nearby_pickup_label = None;
    }

    pub fn active_slot(&self) -> Option<&ItemSlot> {
        self.slots[self.selected].as_ref()
    }

    pub fn active_slot_mut(&mut self) -> Option<&mut ItemSlot> {
        self.slots[self.selected].as_mut()
    }

    /// Insert item into the selected slot if empty, otherwise first free slot. Returns slot index.
    pub fn pickup(&mut self, spec: &WeaponSpec) -> Option<usize> {
        let idx = if self.slots[self.selected].is_none() {
            Some(self.selected)
        } else {
            self.slots.iter().position(|s| s.is_none())
        }?;
        self.slots[idx] = Some(ItemSlot {
            weapon_id: spec.id.clone(),
            name: spec.name.clone(),
            ammo: spec.max_ammo,
            reserve: spec.reserve_ammo,
        });
        self.selected = idx;
        self.reload_timer = 0.0;
        Some(idx)
    }

    pub fn drop_selected(&mut self) -> Option<ItemSlot> {
        self.reload_timer = 0.0;
        self.slots[self.selected].take()
    }

    pub fn start_reload(&mut self, spec: &WeaponSpec) -> bool {
        if spec.kind != "ranged" || self.reload_timer > 0.0 {
            return false;
        }
        let Some(slot) = self.active_slot() else {
            return false;
        };
        if slot.ammo >= spec.max_ammo || slot.reserve == 0 {
            return false;
        }
        self.reload_duration = spec.reload_time.max(0.2);
        self.reload_timer = self.reload_duration;
        true
    }

    /// Advance reload timer; returns `true` when reload finishes and ammo is refilled.
    pub fn tick_reload(&mut self, dt: f32, manifest: &GameplayManifest) -> bool {
        if self.reload_timer <= 0.0 {
            return false;
        }
        self.reload_timer = (self.reload_timer - dt).max(0.0);
        if self.reload_timer > 0.0 {
            return false;
        }
        if let Some(slot) = self.active_slot_mut() {
            if let Some(spec) = manifest.weapon_by_id(&slot.weapon_id) {
                let need = spec.max_ammo.saturating_sub(slot.ammo);
                let take = need.min(slot.reserve);
                slot.ammo += take;
                slot.reserve -= take;
                return take > 0;
            }
        }
        false
    }
}

#[derive(Resource, Default, Clone, Debug)]
pub struct SpectatorState {
    pub active: bool,
    pub target_index: usize,
    pub target_name: String,
    pub orbit_yaw: f32,
}

impl SpectatorState {
    pub fn reset(&mut self) {
        self.active = false;
        self.target_index = 0;
        self.target_name.clear();
        self.orbit_yaw = 0.0;
    }
}

/// Pure Red Light Green Light light cycle step (returns optional event tag for SFX/HUD).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RlglTransition {
    TurnToRed,
    RedActive,
    TurnToGreen,
    GreenActive,
}

pub fn step_red_light_cycle(
    rl: &mut RedLightState,
    dt: f32,
    next_green_secs: f32,
    next_red_secs: f32,
) -> Option<RlglTransition> {
    match &mut rl.light {
        LightPhase::Green { remaining } => {
            rl.doll_yaw = 0.0;
            *remaining -= dt;
            if *remaining <= 0.0 {
                rl.light = LightPhase::TurningToRed { progress: 0.0 };
                return Some(RlglTransition::TurnToRed);
            }
        }
        LightPhase::TurningToRed { progress } => {
            *progress += dt / RLGL_TURN_SECS;
            let t = progress.clamp(0.0, 1.0);
            rl.doll_yaw = std::f32::consts::PI * (t * t * (3.0 - 2.0 * t));
            if *progress >= 1.0 {
                rl.doll_yaw = std::f32::consts::PI;
                rl.light = LightPhase::Red {
                    remaining: next_red_secs.clamp(1.8, 4.2),
                    grace: RLGL_RED_GRACE_SECS,
                };
                return Some(RlglTransition::RedActive);
            }
        }
        LightPhase::Red { remaining, grace } => {
            rl.doll_yaw = std::f32::consts::PI;
            *grace = (*grace - dt).max(0.0);
            *remaining -= dt;
            if *remaining <= 0.0 {
                rl.light = LightPhase::TurningToGreen { progress: 0.0 };
                return Some(RlglTransition::TurnToGreen);
            }
        }
        LightPhase::TurningToGreen { progress } => {
            *progress += dt / (RLGL_TURN_SECS * 0.85);
            let t = progress.clamp(0.0, 1.0);
            rl.doll_yaw = std::f32::consts::PI * (1.0 - (t * t * (3.0 - 2.0 * t)));
            if *progress >= 1.0 {
                rl.doll_yaw = 0.0;
                rl.cycles += 1;
                rl.light = LightPhase::Green {
                    remaining: next_green_secs.clamp(2.4, 5.8),
                };
                return Some(RlglTransition::GreenActive);
            }
        }
    }
    None
}

/// Returns true if a non-safe runner violated Red Light movement (or camera rotation) rules.
pub fn is_red_light_violation(
    rl: &RedLightState,
    horiz_speed: f32,
    look_speed_deg: f32,
    pos: Vec3,
) -> bool {
    rl.is_red_scanning()
        && !rl.is_pos_safe(pos)
        && (horiz_speed > RLGL_MOVE_SPEED_THRESHOLD
            || look_speed_deg > RLGL_LOOK_SPEED_THRESHOLD_DEG)
}

/// Request message to start or restart a playable match on the currently loaded map.
#[derive(Message, Clone, Copy, Debug)]
pub struct StartMatchRequest {
    pub immediate_play: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_arena() -> RlglArenaSpec {
        RlglArenaSpec {
            level_id: 4,
            name: "Plains".into(),
            spawn_center: [0.0, 18.0, 52.0],
            statue_pos: [-2.651, 30.25, -133.992],
            statue_scale: 2.9325,
            finish_z: -132.0,
            freeze_seconds: 5.0,
            round_seconds: 120.0,
            timer_boards: vec![[-29.0, 46.0, -150.7], [20.0, 46.0, -150.7]],
            intro_description: "Test".into(),
        }
    }

    #[test]
    fn vitals_damage_and_death_transitions() {
        let mut v = PlayerVitals::default();
        assert!(v.alive && (v.hp - 100.0).abs() < 1e-4);
        assert!(!v.apply_damage(35.0, "Fall"));
        assert!((v.hp - 65.0).abs() < 1e-4);
        assert!(v.alive);
        assert!(v.apply_damage(70.0, "Doll Sniper"));
        assert!(!v.alive && v.hp == 0.0);
        assert_eq!(v.eliminated_reason.as_deref(), Some("Doll Sniper"));
        assert!(!v.apply_damage(50.0, "Extra"));
    }

    #[test]
    fn red_light_cycle_and_violation_rules() {
        let mut rl = RedLightState::from_arena(&sample_arena());
        assert!(!rl.is_red_scanning());
        assert_eq!(
            step_red_light_cycle(&mut rl, 4.6, 4.0, 2.5),
            Some(RlglTransition::TurnToRed)
        );
        assert_eq!(
            step_red_light_cycle(&mut rl, 0.8, 4.0, 2.5),
            Some(RlglTransition::RedActive)
        );
        assert!(!rl.is_red_scanning());
        step_red_light_cycle(&mut rl, RLGL_RED_GRACE_SECS + 0.05, 4.0, 2.5);
        assert!(rl.is_red_scanning());
        // Position movement violation
        assert!(is_red_light_violation(
            &rl,
            3.2,
            0.0,
            Vec3::new(0.0, 15.0, 0.0)
        ));
        // Camera turn violation (1:1 Crab Game rule)
        assert!(is_red_light_violation(
            &rl,
            0.0,
            45.0,
            Vec3::new(0.0, 15.0, 0.0)
        ));
        // Still player survives
        assert!(!is_red_light_violation(
            &rl,
            0.1,
            2.0,
            Vec3::new(0.0, 15.0, 0.0)
        ));
        // Safe behind finish line (-135 <= -132) survives even while moving
        assert!(!is_red_light_violation(
            &rl,
            8.0,
            90.0,
            Vec3::new(0.0, 30.0, -135.0)
        ));
    }

    #[test]
    fn inventory_pickup_reload_and_drop() {
        let pistol = WeaponSpec {
            id: "pistol".into(),
            name: "Pistol".into(),
            mesh_name: "Pistol_02_Cube".into(),
            icon: "ui/Pistol_Icon.png".into(),
            kind: "ranged".into(),
            damage: 15.0,
            knockback: 5.5,
            range: 120.0,
            cooldown: 0.24,
            max_ammo: 12,
            reserve_ammo: 24,
            reload_time: 1.0,
            use_sfx: "pistol_shot".into(),
            hit_sfx: "bullet_hit".into(),
        };
        let manifest = GameplayManifest {
            version: 4,
            audio: HashMap::new(),
            textures: HashMap::new(),
            statue_meshes: Vec::new(),
            weapons: vec![pistol.clone()],
            rlgl_arenas: Vec::new(),
            glass_arenas: Vec::new(),
            lava_arenas: Vec::new(),
        };
        let mut inv = InventoryState::default();
        assert_eq!(inv.pickup(&pistol), Some(0));
        inv.active_slot_mut().unwrap().ammo = 5;
        assert!(inv.start_reload(&pistol));
        assert!(!inv.tick_reload(0.5, &manifest));
        assert!(inv.tick_reload(0.6, &manifest));
        let slot = inv.active_slot().unwrap();
        assert_eq!(slot.ammo, 12);
        assert_eq!(slot.reserve, 17);
        assert!(inv.drop_selected().is_some());
        assert!(inv.active_slot().is_none());
    }

    #[test]
    fn lobby_session_tournament_survivor_carryover_and_winner() {
        let mut session = LobbySession::default();
        session.start_new_tournament(42);
        assert!(session.active_tournament);
        assert_eq!(session.alive_count(), 12);
        assert_eq!(
            session.current_slot().unwrap().mode,
            GameModeKind::RedLightGreenLight
        );

        for id in 1..=6 {
            session.mark_eliminated(id);
        }
        assert_eq!(session.alive_count(), 6);
        let next = session.advance_after_round().expect("Round 2 should start");
        assert_eq!(next.mode, GameModeKind::SteppingStones);
        assert_eq!(next.level_id, 5);
        assert_eq!(session.alive_count(), 6);

        for id in 7..=11 {
            session.mark_eliminated(id);
        }
        assert!(session.advance_after_round().is_none());
        assert!(!session.active_tournament);
        assert_eq!(session.winner_name, "You");
    }

    #[test]
    fn stepping_stones_assigns_one_solid_and_one_fragile_per_row() {
        let arena = GlassArenaSpec {
            level: 5,
            name: "Glass Jump".into(),
            tile_size: [6.0, 0.12, 4.0],
            tile_y: 10.01,
            left_x: -8.25,
            right_x: 0.25,
            row_zs: vec![-22.0, -32.0, -42.0, -52.0],
            finish_z: -104.0,
            finish_pos: [-9.5, 11.5, -114.0],
            fall_kill_y: -14.0,
        };
        let ss = SteppingStonesState::from_arena(&arena, 12345);
        for row in 0..arena.row_zs.len() {
            assert_ne!(
                ss.is_tile_solid(row, 0),
                ss.is_tile_solid(row, 1),
                "each row must have exactly 1 solid and 1 breakable panel"
            );
        }
        assert!(ss.is_pos_safe(Vec3::new(-9.5, 11.5, -114.0)));
        assert!(!ss.is_pos_safe(Vec3::new(0.0, 10.5, -52.0)));
    }

    #[test]
    fn game_mode_resolution_matches_signature_maps() {
        assert_eq!(GameModeKind::for_level(4), GameModeKind::RedLightGreenLight);
        assert_eq!(GameModeKind::for_level(5), GameModeKind::SteppingStones);
        assert_eq!(GameModeKind::for_level(2), GameModeKind::LightsOut);
        assert_eq!(GameModeKind::for_level(14), GameModeKind::BombTag);
        assert_eq!(GameModeKind::for_level(47), GameModeKind::LavaRise);
        assert_eq!(GameModeKind::for_level(36), GameModeKind::ArenaBrawl);
        assert_eq!(ActiveModeRules::Brawl.kind(), GameModeKind::ArenaBrawl);
        assert_eq!(
            ActiveModeRules::LightsOut(LightsOutState::default()).kind(),
            GameModeKind::LightsOut
        );
        assert_eq!(
            ActiveModeRules::BombTag(BombTagState::default()).kind(),
            GameModeKind::BombTag
        );
    }
}
