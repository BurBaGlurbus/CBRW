//! Authoritative match, player vitals, inventory, spectator, and Red Light Green Light state.
//!
//! Kept strictly free of rendering/UI details so future server-authoritative networking can drive
//! the exact same state transitions without rewriting game modes.

use crate::sound::PcmClip;
use bevy::{audio::Volume, prelude::*};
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
/// Grace period right after Red Light triggers so human players can react (`s`).
pub const RLGL_RED_GRACE_SECS: f32 = 0.42;
/// Duration of the Giant Doll's 180-degree head turn (`StatueTurn` cue).
pub const RLGL_TURN_SECS: f32 = 0.65;

// ---------------------------------------------------------------------------
// Imported Gameplay Manifest (`target/gameplay/gameplay.json`)
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone, Debug)]
pub struct AudioEntrySpec {
    pub file: String,
    pub sample_rate: u32,
    pub channels: u16,
    #[allow(dead_code)]
    pub source: String,
    #[allow(dead_code)]
    pub unity_name: String,
}

#[derive(Deserialize, Clone, Debug)]
#[allow(dead_code)]
pub struct RlglArenaSpec {
    pub level_id: u32,
    pub name: String,
    pub statue_pos: [f32; 3],
    pub statue_scale: f32,
    pub spawn_center: [f32; 3],
    pub spawn_half_extents: [f32; 2],
    pub safe_zone_min: [f32; 3],
    pub safe_zone_max: [f32; 3],
    pub finish_z: f32,
    pub round_seconds: f32,
    pub freeze_seconds: f32,
}

#[derive(Deserialize, Clone, Debug)]
pub struct WeaponSpec {
    pub id: String,
    pub name: String,
    pub kind: String, // "melee" | "ranged"
    pub mesh_hint: String,
    pub damage: f32,
    pub knockback: f32,
    pub cooldown: f32,
    pub range: f32,
    pub max_ammo: u32,
    pub reserve_ammo: u32,
    pub reload_time: f32,
    pub viewmodel_offset: [f32; 3],
    pub viewmodel_scale: f32,
    #[allow(dead_code)]
    pub source: String,
}

#[derive(Deserialize, Clone, Debug, Resource)]
pub struct GameplayManifest {
    pub audio: HashMap<String, AudioEntrySpec>,
    pub rlgl_arenas: HashMap<String, RlglArenaSpec>,
    pub weapons: Vec<WeaponSpec>,
}

impl GameplayManifest {
    pub fn weapon_by_id(&self, id: &str) -> Option<&WeaponSpec> {
        self.weapons.iter().find(|w| w.id == id)
    }

    pub fn rlgl_for_level(&self, level_id: u32) -> Option<&RlglArenaSpec> {
        self.rlgl_arenas.get(&level_id.to_string())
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

pub fn gameplay_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/gameplay")
}

/// Ensure `target/gameplay/gameplay.json` exists, invoking `importers/import_gameplay.py` if needed.
pub fn ensure_gameplay_imported() -> io::Result<GameplayManifest> {
    let dir = gameplay_dir();
    let json_path = dir.join("gameplay.json");
    if !json_path.is_file() {
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("importers/import_gameplay.py");
        let status = Command::new("uv")
            .args([
                "run",
                "--no-project",
                "--with",
                "UnityPy",
                "--with",
                "numpy",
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
            if raw.len() >= 2 && raw.len() % 2 == 0 {
                let samples: Vec<f32> = raw
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                    .collect();
                let (Some(ch), Some(sr)) =
                    (NonZero::new(spec.channels), NonZero::new(spec.sample_rate))
                else {
                    continue;
                };
                let buf = SamplesBuffer::new(ch, sr, samples);
                map.insert(key.clone(), clips.add(PcmClip(buf)));
            }
        }
    }
    GameplayAudio { clips: map }
}

// ---------------------------------------------------------------------------
// Authoritative Match & Round State Machine
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum MatchPhase {
    /// Free exploration / noclip sandbox (no active round).
    Inactive,
    /// Pre-round freeze countdown at spawn (`5.0 s`).
    Freeze { remaining: f32 },
    /// Active gameplay round (`120.0 s` for RLGL / `90.0 s` for Brawl).
    Playing { remaining: f32 },
    /// Post-round banner hold before transitioning to Victory Screen or restarting.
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
#[allow(dead_code)]
pub struct RedLightState {
    pub light: LightPhase,
    /// Visual head yaw in radians (`0.0` = facing tree away from runners, `PI` = facing runners).
    pub doll_head_yaw: f32,
    pub finish_z: f32,
    pub statue_pos: Vec3,
    pub statue_scale: f32,
    pub safe_min: Vec3,
    pub safe_max: Vec3,
    pub cycles: u32,
}

impl RedLightState {
    pub fn from_arena(arena: &RlglArenaSpec) -> Self {
        Self {
            light: LightPhase::Green { remaining: 4.5 },
            doll_head_yaw: 0.0,
            finish_z: arena.finish_z,
            statue_pos: Vec3::from_array(arena.statue_pos),
            statue_scale: arena.statue_scale,
            safe_min: Vec3::from_array(arena.safe_zone_min),
            safe_max: Vec3::from_array(arena.safe_zone_max),
            cycles: 0,
        }
    }

    pub fn is_pos_safe(&self, pos: Vec3) -> bool {
        pos.z <= self.finish_z && pos.x >= self.safe_min.x - 4.0 && pos.x <= self.safe_max.x + 4.0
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

#[derive(Clone, Debug)]
pub enum ActiveModeRules {
    FreeRoam,
    RedLightGreenLight(RedLightState),
    Brawl,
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
    /// When set before entering `AppMode::Map`, auto-starts a playable match immediately.
    pub pending_auto_start: bool,
    /// True during automated `--rlgl-preview` capture (starts mid-round with bots running).
    pub preview_capture: bool,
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
            pending_auto_start: false,
            preview_capture: false,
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
        if self.chat_log.len() > 8 {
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
            rl.doll_head_yaw = 0.0;
            *remaining -= dt;
            if *remaining <= 0.0 {
                rl.light = LightPhase::TurningToRed { progress: 0.0 };
                return Some(RlglTransition::TurnToRed);
            }
        }
        LightPhase::TurningToRed { progress } => {
            *progress += dt / RLGL_TURN_SECS;
            let t = progress.clamp(0.0, 1.0);
            rl.doll_head_yaw = std::f32::consts::PI * (t * t * (3.0 - 2.0 * t));
            if *progress >= 1.0 {
                rl.doll_head_yaw = std::f32::consts::PI;
                rl.light = LightPhase::Red {
                    remaining: next_red_secs.clamp(1.8, 4.2),
                    grace: RLGL_RED_GRACE_SECS,
                };
                return Some(RlglTransition::RedActive);
            }
        }
        LightPhase::Red { remaining, grace } => {
            rl.doll_head_yaw = std::f32::consts::PI;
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
            rl.doll_head_yaw = std::f32::consts::PI * (1.0 - (t * t * (3.0 - 2.0 * t)));
            if *progress >= 1.0 {
                rl.doll_head_yaw = 0.0;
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

/// Returns true if a non-safe runner violated Red Light movement rules.
pub fn is_red_light_violation(rl: &RedLightState, horiz_speed: f32, pos: Vec3) -> bool {
    rl.is_red_scanning() && !rl.is_pos_safe(pos) && horiz_speed > RLGL_MOVE_SPEED_THRESHOLD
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
            statue_pos: [-2.9, 30.25, -134.5],
            statue_scale: 5.2,
            spawn_center: [-2.5, 14.5, 60.75],
            spawn_half_extents: [22.0, 6.0],
            safe_zone_min: [-64.0, 1.0, -169.0],
            safe_zone_max: [53.0, 46.0, -132.0],
            finish_z: -132.0,
            round_seconds: 120.0,
            freeze_seconds: 5.0,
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
        // Subsequent damage on dead player is ignored
        assert!(!v.apply_damage(50.0, "Extra"));
    }

    #[test]
    fn red_light_cycle_and_violation_rules() {
        let mut rl = RedLightState::from_arena(&sample_arena());
        assert!(!rl.is_red_scanning());
        // Advance past initial 4.5s green phase -> TurnToRed
        assert_eq!(
            step_red_light_cycle(&mut rl, 4.6, 4.0, 2.5),
            Some(RlglTransition::TurnToRed)
        );
        // Complete 0.65s head turn -> RedActive (still in grace window)
        assert_eq!(
            step_red_light_cycle(&mut rl, 0.7, 4.0, 2.5),
            Some(RlglTransition::RedActive)
        );
        assert!(!rl.is_red_scanning());
        // After grace window expires -> scanning active!
        step_red_light_cycle(&mut rl, RLGL_RED_GRACE_SECS + 0.05, 4.0, 2.5);
        assert!(rl.is_red_scanning());
        assert!(is_red_light_violation(&rl, 3.2, Vec3::new(0.0, 15.0, 0.0)));
        assert!(!is_red_light_violation(&rl, 0.1, Vec3::new(0.0, 15.0, 0.0)));
        // Safe behind finish line (-135 <= -132) is never eliminated
        assert!(!is_red_light_violation(
            &rl,
            8.0,
            Vec3::new(0.0, 30.0, -135.0)
        ));
    }

    #[test]
    fn inventory_pickup_reload_and_drop() {
        let pistol = WeaponSpec {
            id: "pistol".into(),
            name: "Pistol".into(),
            kind: "ranged".into(),
            mesh_hint: "Pistol".into(),
            damage: 28.0,
            knockback: 12.0,
            cooldown: 0.28,
            range: 140.0,
            max_ammo: 12,
            reserve_ammo: 24,
            reload_time: 1.0,
            viewmodel_offset: [0.0; 3],
            viewmodel_scale: 0.5,
            source: "test".into(),
        };
        let manifest = GameplayManifest {
            audio: HashMap::new(),
            rlgl_arenas: HashMap::new(),
            weapons: vec![pistol.clone()],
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
}
