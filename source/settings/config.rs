//! Crab Game Settings (`PlayerSave` / `CurrentSettings` / `PPController`), ported from
//! `GameAssembly.dll` (`PlayerSave..ctor` `0x105F670`, `CurrentSettings.Update*`,
//! `PPController.Set*`) and `level0` Settings UI.
//!
//! Every tab (`Gameplay`, `Controls`, `Graphics`, `Video`, `Audio`) applies live to
//! `FpsSettings`, `Window`, `GlobalVolume`, cameras, and lights, and persists to
//! ignored `target/settings.json`.

use crate::controller::{FpsCamera, FpsSettings};
use bevy::{
    anti_alias::fxaa::{Fxaa, Sensitivity},
    audio::{GlobalVolume, Volume},
    light::{PointLightShadowMap, ShadowFilteringMethod},
    pbr::{ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionQualityLevel},
    post_process::{
        bloom::{Bloom, BloomPrefilter},
        motion_blur::MotionBlur,
    },
    prelude::*,
    reflect::enums::{DynamicEnum, DynamicVariant},
    window::{MonitorSelection, PresentMode, VideoModeSelection, WindowMode},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Preset resolutions offered in the Video tab (`width`, `height`, `refresh_hz`).
pub const RESOLUTIONS: [(u32, u32, u32); 6] = [
    (1280, 720, 60),
    (1600, 900, 60),
    (1920, 1080, 60),
    (1920, 1080, 144),
    (2560, 1440, 144),
    (3840, 2160, 60),
];

pub const SHADOW_QUALITY_LABELS: [&str; 3] = ["Off", "Hard", "Soft"];
pub const SHADOW_RES_LABELS: [&str; 4] = ["Low", "Medium", "High", "Very High"];
pub const SHADOW_DIST_LABELS: [&str; 4] = ["Low", "Medium", "High", "Very High"];
pub const SHADOW_CASCADE_LABELS: [&str; 3] = ["None", "Two", "Four"];
pub const TEXTURE_RES_LABELS: [&str; 4] = ["Very Low", "Low", "High", "Very High"];
pub const AA_LABELS: [&str; 4] = ["Off", "x2", "x4", "x8"];
pub const BLOOM_LABELS: [&str; 3] = ["Off", "Fast", "Fancy"];
pub const FULLSCREEN_MODE_LABELS: [&str; 4] = [
    "ExclusiveFullScreen",
    "FullScreenWindow",
    "MaximizedWindow",
    "Windowed",
];
pub const VSYNC_LABELS: [&str; 3] = ["Off", "Every V Blank", "Every Second V Blank"];
pub const MIC_SETTING_LABELS: [&str; 3] = ["Off", "HoldToUse", "VoiceActivation"];
/// Places in this list.
pub const MIC_OFF: usize = 0;
pub const MIC_BY_VOICE: usize = 2;

/// A keyboard key or mouse button binding matching Unity's `KeyCode` (which includes Mouse0..Mouse4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputBind {
    Key(KeyCode),
    Mouse(MouseButton),
}

impl Serialize for InputBind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.label())
    }
}

impl<'de> Deserialize<'de> for InputBind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::from_label(&s).ok_or_else(|| serde::de::Error::custom(format!("unknown bind: {s}")))
    }
}

impl InputBind {
    pub fn pressed(self, keys: &ButtonInput<KeyCode>, mouse: &ButtonInput<MouseButton>) -> bool {
        match self {
            Self::Key(k) => keys.pressed(k),
            Self::Mouse(m) => mouse.pressed(m),
        }
    }

    pub fn just_pressed(
        self,
        keys: &ButtonInput<KeyCode>,
        mouse: &ButtonInput<MouseButton>,
    ) -> bool {
        match self {
            Self::Key(k) => keys.just_pressed(k),
            Self::Mouse(m) => mouse.just_pressed(m),
        }
    }

    /// Display string matching Unity's `KeyCode.ToString()` used on Crab Game's Controls tab.
    pub fn label(self) -> String {
        match self {
            Self::Mouse(MouseButton::Left) => "Mouse0".into(),
            Self::Mouse(MouseButton::Right) => "Mouse1".into(),
            Self::Mouse(MouseButton::Middle) => "Mouse2".into(),
            Self::Mouse(MouseButton::Back) => "Mouse3".into(),
            Self::Mouse(MouseButton::Forward) => "Mouse4".into(),
            Self::Mouse(MouseButton::Other(n)) => format!("Mouse{n}"),
            Self::Key(k) => key_label(k),
        }
    }
    /// Parse a Unity `KeyCode` label produced by `InputBind::label`.
    pub fn from_label(s: &str) -> Option<Self> {
        let m = match s {
            "Mouse0" => Some(MouseButton::Left),
            "Mouse1" => Some(MouseButton::Right),
            "Mouse2" => Some(MouseButton::Middle),
            "Mouse3" => Some(MouseButton::Back),
            "Mouse4" => Some(MouseButton::Forward),
            _ if s.starts_with("Mouse") => s[5..].parse::<u16>().ok().map(MouseButton::Other),
            _ => None,
        };
        if let Some(btn) = m {
            return Some(Self::Mouse(btn));
        }
        parse_key_label(s).map(Self::Key)
    }
}

fn parse_key_label(s: &str) -> Option<KeyCode> {
    Some(match s {
        "A" => KeyCode::KeyA,
        "B" => KeyCode::KeyB,
        "C" => KeyCode::KeyC,
        "D" => KeyCode::KeyD,
        "E" => KeyCode::KeyE,
        "F" => KeyCode::KeyF,
        "G" => KeyCode::KeyG,
        "H" => KeyCode::KeyH,
        "I" => KeyCode::KeyI,
        "J" => KeyCode::KeyJ,
        "K" => KeyCode::KeyK,
        "L" => KeyCode::KeyL,
        "M" => KeyCode::KeyM,
        "N" => KeyCode::KeyN,
        "O" => KeyCode::KeyO,
        "P" => KeyCode::KeyP,
        "Q" => KeyCode::KeyQ,
        "R" => KeyCode::KeyR,
        "S" => KeyCode::KeyS,
        "T" => KeyCode::KeyT,
        "U" => KeyCode::KeyU,
        "V" => KeyCode::KeyV,
        "W" => KeyCode::KeyW,
        "X" => KeyCode::KeyX,
        "Y" => KeyCode::KeyY,
        "Z" => KeyCode::KeyZ,
        "Alpha0" => KeyCode::Digit0,
        "Alpha1" => KeyCode::Digit1,
        "Alpha2" => KeyCode::Digit2,
        "Alpha3" => KeyCode::Digit3,
        "Alpha4" => KeyCode::Digit4,
        "Alpha5" => KeyCode::Digit5,
        "Alpha6" => KeyCode::Digit6,
        "Alpha7" => KeyCode::Digit7,
        "Alpha8" => KeyCode::Digit8,
        "Alpha9" => KeyCode::Digit9,
        "Space" => KeyCode::Space,
        "LeftShift" => KeyCode::ShiftLeft,
        "RightShift" => KeyCode::ShiftRight,
        "LeftControl" => KeyCode::ControlLeft,
        "RightControl" => KeyCode::ControlRight,
        "LeftAlt" => KeyCode::AltLeft,
        "RightAlt" => KeyCode::AltRight,
        "Tab" => KeyCode::Tab,
        "CapsLock" => KeyCode::CapsLock,
        "Return" => KeyCode::Enter,
        "Backspace" => KeyCode::Backspace,
        "UpArrow" => KeyCode::ArrowUp,
        "DownArrow" => KeyCode::ArrowDown,
        "LeftArrow" => KeyCode::ArrowLeft,
        "RightArrow" => KeyCode::ArrowRight,
        "F1" => KeyCode::F1,
        "F2" => KeyCode::F2,
        "F3" => KeyCode::F3,
        "F4" => KeyCode::F4,
        "F5" => KeyCode::F5,
        "F6" => KeyCode::F6,
        "F7" => KeyCode::F7,
        "F8" => KeyCode::F8,
        "F9" => KeyCode::F9,
        "F10" => KeyCode::F10,
        "F11" => KeyCode::F11,
        "F12" => KeyCode::F12,
        "Minus" => KeyCode::Minus,
        "Equals" => KeyCode::Equal,
        "LeftBracket" => KeyCode::BracketLeft,
        "RightBracket" => KeyCode::BracketRight,
        "Semicolon" => KeyCode::Semicolon,
        "Quote" => KeyCode::Quote,
        "Comma" => KeyCode::Comma,
        "Period" => KeyCode::Period,
        "Slash" => KeyCode::Slash,
        "Backslash" => KeyCode::Backslash,
        "BackQuote" => KeyCode::Backquote,
        "Keypad0" => KeyCode::Numpad0,
        "Keypad1" => KeyCode::Numpad1,
        "Keypad2" => KeyCode::Numpad2,
        "Keypad3" => KeyCode::Numpad3,
        "Keypad4" => KeyCode::Numpad4,
        "Keypad5" => KeyCode::Numpad5,
        "Keypad6" => KeyCode::Numpad6,
        "Keypad7" => KeyCode::Numpad7,
        "Keypad8" => KeyCode::Numpad8,
        "Keypad9" => KeyCode::Numpad9,
        "KeypadPeriod" => KeyCode::NumpadDecimal,
        "KeypadDivide" => KeyCode::NumpadDivide,
        "KeypadMultiply" => KeyCode::NumpadMultiply,
        "KeypadMinus" => KeyCode::NumpadSubtract,
        "KeypadPlus" => KeyCode::NumpadAdd,
        "KeypadEnter" => KeyCode::NumpadEnter,
        "KeypadEquals" => KeyCode::NumpadEqual,
        "Numlock" => KeyCode::NumLock,
        "Print" => KeyCode::PrintScreen,
        "LeftWindows" => KeyCode::SuperLeft,
        "RightWindows" => KeyCode::SuperRight,
        "Menu" => KeyCode::ContextMenu,
        // The others have the name that Bevy gives them, which mostly is that of Unity, too.
        _ => return KeyCode::from_reflect(&DynamicEnum::new(s, DynamicVariant::Unit)),
    })
}

fn key_label(k: KeyCode) -> String {
    match k {
        KeyCode::KeyA => "A",
        KeyCode::KeyB => "B",
        KeyCode::KeyC => "C",
        KeyCode::KeyD => "D",
        KeyCode::KeyE => "E",
        KeyCode::KeyF => "F",
        KeyCode::KeyG => "G",
        KeyCode::KeyH => "H",
        KeyCode::KeyI => "I",
        KeyCode::KeyJ => "J",
        KeyCode::KeyK => "K",
        KeyCode::KeyL => "L",
        KeyCode::KeyM => "M",
        KeyCode::KeyN => "N",
        KeyCode::KeyO => "O",
        KeyCode::KeyP => "P",
        KeyCode::KeyQ => "Q",
        KeyCode::KeyR => "R",
        KeyCode::KeyS => "S",
        KeyCode::KeyT => "T",
        KeyCode::KeyU => "U",
        KeyCode::KeyV => "V",
        KeyCode::KeyW => "W",
        KeyCode::KeyX => "X",
        KeyCode::KeyY => "Y",
        KeyCode::KeyZ => "Z",
        KeyCode::Digit0 => "Alpha0",
        KeyCode::Digit1 => "Alpha1",
        KeyCode::Digit2 => "Alpha2",
        KeyCode::Digit3 => "Alpha3",
        KeyCode::Digit4 => "Alpha4",
        KeyCode::Digit5 => "Alpha5",
        KeyCode::Digit6 => "Alpha6",
        KeyCode::Digit7 => "Alpha7",
        KeyCode::Digit8 => "Alpha8",
        KeyCode::Digit9 => "Alpha9",
        KeyCode::Space => "Space",
        KeyCode::ShiftLeft => "LeftShift",
        KeyCode::ShiftRight => "RightShift",
        KeyCode::ControlLeft => "LeftControl",
        KeyCode::ControlRight => "RightControl",
        KeyCode::AltLeft => "LeftAlt",
        KeyCode::AltRight => "RightAlt",
        KeyCode::Tab => "Tab",
        KeyCode::CapsLock => "CapsLock",
        KeyCode::Enter => "Return",
        KeyCode::Backspace => "Backspace",
        KeyCode::ArrowUp => "UpArrow",
        KeyCode::ArrowDown => "DownArrow",
        KeyCode::ArrowLeft => "LeftArrow",
        KeyCode::ArrowRight => "RightArrow",
        KeyCode::F1 => "F1",
        KeyCode::F2 => "F2",
        KeyCode::F3 => "F3",
        KeyCode::F4 => "F4",
        KeyCode::F5 => "F5",
        KeyCode::F6 => "F6",
        KeyCode::F7 => "F7",
        KeyCode::F8 => "F8",
        KeyCode::F9 => "F9",
        KeyCode::F10 => "F10",
        KeyCode::F11 => "F11",
        KeyCode::F12 => "F12",
        KeyCode::Minus => "Minus",
        KeyCode::Equal => "Equals",
        KeyCode::BracketLeft => "LeftBracket",
        KeyCode::BracketRight => "RightBracket",
        KeyCode::Semicolon => "Semicolon",
        KeyCode::Quote => "Quote",
        KeyCode::Comma => "Comma",
        KeyCode::Period => "Period",
        KeyCode::Slash => "Slash",
        KeyCode::Backslash => "Backslash",
        KeyCode::Backquote => "BackQuote",
        KeyCode::Numpad0 => "Keypad0",
        KeyCode::Numpad1 => "Keypad1",
        KeyCode::Numpad2 => "Keypad2",
        KeyCode::Numpad3 => "Keypad3",
        KeyCode::Numpad4 => "Keypad4",
        KeyCode::Numpad5 => "Keypad5",
        KeyCode::Numpad6 => "Keypad6",
        KeyCode::Numpad7 => "Keypad7",
        KeyCode::Numpad8 => "Keypad8",
        KeyCode::Numpad9 => "Keypad9",
        KeyCode::NumpadDecimal => "KeypadPeriod",
        KeyCode::NumpadDivide => "KeypadDivide",
        KeyCode::NumpadMultiply => "KeypadMultiply",
        KeyCode::NumpadSubtract => "KeypadMinus",
        KeyCode::NumpadAdd => "KeypadPlus",
        KeyCode::NumpadEnter => "KeypadEnter",
        KeyCode::NumpadEqual => "KeypadEquals",
        KeyCode::NumLock => "Numlock",
        KeyCode::PrintScreen => "Print",
        KeyCode::SuperLeft => "LeftWindows",
        KeyCode::SuperRight => "RightWindows",
        KeyCode::ContextMenu => "Menu",
        _ => return format!("{k:?}"),
    }
    .into()
}

/// Rebindable controls matching `PlayerSave` offsets `0x2C..0x80` (`PlayerSave..ctor` `0x105F670`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyBindings {
    pub forward: InputBind,
    pub backward: InputBind,
    pub left: InputBind,
    pub right: InputBind,
    pub jump: InputBind,
    pub sprint: InputBind,
    pub crouch: InputBind,
    pub interact: InputBind,
    pub inventory: InputBind,
    pub drop: InputBind,
    pub left_click: InputBind,
    pub right_click: InputBind,
    pub voip_key: InputBind,
}

impl Default for KeyBindings {
    fn default() -> Self {
        Self {
            forward: InputBind::Key(KeyCode::KeyW),            // 0x77
            backward: InputBind::Key(KeyCode::KeyS),           // 0x73
            left: InputBind::Key(KeyCode::KeyA),               // 0x61
            right: InputBind::Key(KeyCode::KeyD),              // 0x64
            jump: InputBind::Key(KeyCode::Space),              // 0x20
            sprint: InputBind::Key(KeyCode::ShiftLeft),        // 0x130
            crouch: InputBind::Key(KeyCode::KeyC),             // 0x63
            interact: InputBind::Key(KeyCode::KeyE),           // 0x65
            inventory: InputBind::Key(KeyCode::Tab),           // 0x09
            drop: InputBind::Key(KeyCode::KeyQ),               // 0x71
            left_click: InputBind::Mouse(MouseButton::Left),   // 0x143
            right_click: InputBind::Mouse(MouseButton::Right), // 0x144
            voip_key: InputBind::Key(KeyCode::KeyV),           // 0x76
        }
    }
}

/// Full Crab Game settings matching `PlayerSave..ctor` (`0x105F670`) and `level0` Settings tabs.
#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettings {
    // Gameplay tab
    pub camera_shake: bool,  // 0x10 = true
    pub fov: i32,            // 0x14 = 85 (slider 50..120)
    pub sensitivity: i32,    // 0x18 = 1.0f -> 100 (slider 0..500)
    pub input_delay: i32,    // 0x1C = 2 (slider 0..5, UpdateInputDelay 0x10501D0)
    pub inverted_hor: bool,  // 0x20 = false
    pub inverted_ver: bool,  // 0x21 = false
    pub chat_enabled: bool,  // 0x27 = true
    pub streamer_mode: bool, // 0x28 = false

    // Controls tab
    pub hold_crouch: bool, // 0x24 = true
    pub keys: KeyBindings,

    // Graphics tab
    pub shadow_quality: usize,    // 0x84 = 2 (0=Off, 1=Hard, 2=Soft)
    pub shadow_resolution: usize, // 0x88 = 2 (0=Low, 1=Medium, 2=High, 3=Very High)
    pub shadow_distance: usize,   // 0x8C = 2 (0=Low, 1=Medium, 2=High, 3=Very High)
    pub shadow_cascades: usize,   // 0x90 = 1 (0=None, 1=Two, 2=Four)
    pub texture_quality: usize,   // 0x94 = 2 (0=Very Low, 1=Low, 2=High, 3=Very High)
    pub anti_aliasing: usize,     // 0x98 = 1 (0=Off, 1=x2, 2=x4, 3=x8)
    pub soft_particles: bool,     // 0x9C = true
    pub bloom: usize,             // 0xA0 = 2 (0=Off, 1=Fast, 2=Fancy)
    pub motion_blur: bool,        // 0xA4 = false
    pub ambient_occlusion: bool,  // 0xA5 = true

    // Video tab
    pub resolution_idx: usize, // index into RESOLUTIONS (default 1920x1080 @ 144Hz)
    pub fullscreen: bool,      // default false in desktop sandbox; toggleable live
    pub fullscreen_mode: usize, // 0=ExclusiveFullScreen, 1=FullScreenWindow, 2=MaximizedWindow, 3=Windowed
    pub vsync: usize,           // 0xBC = 0 (0=Off, 1=Every V Blank, 2=Every Second V Blank)
    pub fps_limit: i32,         // 0xC0 = 144 (slider 30..500)

    // Audio tab
    pub volume: i32,        // 0xC4 = 7 (slider 0..10 -> 0.7)
    pub music: i32,         // 0xC8 = 5 (slider 0..10 -> 0.5)
    pub mic_setting: usize, // 0xD0 = 1 (0=Off, 1=HoldToUse, 2=VoiceActivation)
    pub deaf: bool,         // 0xD4 = false

    /// `firstTimeOpeningGame`: the menu has not yet asked how the microphone is to be used.
    pub first_start: bool,

    /// Set when Video -> Resolution "Apply" is clicked so resizing only happens on Apply.
    #[serde(skip)]
    pub pending_resolution_apply: bool,
    /// Nobody plays. The random player goes through the settings, too, and what it does there
    /// is not what the user wants, so nothing is saved.
    #[serde(skip)]
    pub is_automatic: bool,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            camera_shake: true,
            fov: 85,
            sensitivity: 100,
            input_delay: 2,
            inverted_hor: false,
            inverted_ver: false,
            chat_enabled: true,
            streamer_mode: false,

            hold_crouch: true,
            keys: KeyBindings::default(),

            shadow_quality: 2,
            shadow_resolution: 2,
            shadow_distance: 2,
            shadow_cascades: 1,
            texture_quality: 2,
            anti_aliasing: 1,
            soft_particles: true,
            bloom: 2,
            motion_blur: false,
            ambient_occlusion: true,

            resolution_idx: 3, // 1920 x 1080 @ 144Hz
            fullscreen: false,
            fullscreen_mode: 1, // FullScreenWindow
            vsync: 0,
            fps_limit: 144,

            volume: 7,
            music: 5,
            mic_setting: 1,
            deaf: false,

            first_start: true,

            pending_resolution_apply: false,
            is_automatic: false,
        }
    }
}

impl GameSettings {
    pub fn clamp_all(&mut self) {
        self.fov = self.fov.clamp(50, 120);
        self.sensitivity = self.sensitivity.clamp(0, 500);
        self.input_delay = self.input_delay.clamp(0, 5);
        self.shadow_quality = self.shadow_quality.min(SHADOW_QUALITY_LABELS.len() - 1);
        self.shadow_resolution = self.shadow_resolution.min(SHADOW_RES_LABELS.len() - 1);
        self.shadow_distance = self.shadow_distance.min(SHADOW_DIST_LABELS.len() - 1);
        self.shadow_cascades = self.shadow_cascades.min(SHADOW_CASCADE_LABELS.len() - 1);
        self.texture_quality = self.texture_quality.min(TEXTURE_RES_LABELS.len() - 1);
        self.anti_aliasing = self.anti_aliasing.min(AA_LABELS.len() - 1);
        self.bloom = self.bloom.min(BLOOM_LABELS.len() - 1);
        self.resolution_idx = self.resolution_idx.min(RESOLUTIONS.len() - 1);
        self.fullscreen_mode = self.fullscreen_mode.min(FULLSCREEN_MODE_LABELS.len() - 1);
        self.vsync = self.vsync.min(VSYNC_LABELS.len() - 1);
        self.fps_limit = self.fps_limit.clamp(30, 500);
        self.volume = self.volume.clamp(0, 10);
        self.music = self.music.clamp(0, 10);
        self.mic_setting = self.mic_setting.min(MIC_SETTING_LABELS.len() - 1);
    }

    /// `CurrentSettings.volume` (`0x1053D20`): `volume / 10.0`.
    pub fn master_volume(&self) -> f32 {
        (self.volume as f32 / 10.0).clamp(0.0, 1.0)
    }

    /// `CurrentSettings.music` (`0x1050A70`): `music / 10.0`.
    pub fn music_volume(&self) -> f32 {
        (self.music as f32 / 10.0).clamp(0.0, 1.0)
    }

    /// `CurrentSettings.sensMultiplier` (`0x1052F30`): slider `100` -> `1.0`.
    pub fn sens_multiplier(&self) -> f32 {
        (self.sensitivity as f32 / 100.0).max(0.0)
    }

    pub fn resolution(&self) -> (u32, u32, u32) {
        RESOLUTIONS[self.resolution_idx.min(RESOLUTIONS.len() - 1)]
    }

    pub fn resolution_label(&self) -> String {
        let (w, h, hz) = self.resolution();
        format!("{w} x {h} @ {hz}Hz")
    }

    /// How many texels each picture of the sun's shadows is wide when the longer side of the game's
    /// picture has this many pixels (Unity 2020.3, `UnityPlayer.dll` `0x5A3000`). Each step of the
    /// setting below "Very High" halves it, and several cascades share one picture.
    pub fn sun_shadow_size(&self, longest_side: u32) -> usize {
        const TEXELS_FOR_A_PIXEL: f64 = 3.8;
        let wanted = (f64::from(longest_side) * TEXELS_FOR_A_PIXEL) as usize;
        let size = wanted.next_power_of_two() >> (3 - self.shadow_resolution.min(3));
        let size = size.clamp(32, 4096);
        if self.shadow_cascade_count() > 1 {
            size / 2
        } else {
            size
        }
    }

    pub fn point_shadow_map_size(&self) -> usize {
        match self.shadow_resolution {
            0 => 256,
            1 | 2 => 512,
            _ => 1024,
        }
    }

    /// `UpdateShadowDistance` (`0x1053170`): 40 m for each step, so there are no shadows with "Low".
    pub fn shadow_max_distance(&self) -> f32 {
        self.shadow_distance as f32 * 40.0
    }

    /// `UpdateShadowCascades` (`0x1053080`): `param * 2`, and no cascades are one picture.
    pub fn shadow_cascade_count(&self) -> usize {
        match self.shadow_cascades {
            0 => 1,
            1 => 2,
            _ => 4,
        }
    }

    /// `UpdateAntiAliasing` (`0x104F2D0`): `0 -> 0, 1 -> 2, 2 -> 4, 3 -> 8`.
    pub fn aa_samples(&self) -> u32 {
        match self.anti_aliasing {
            0 => 0,
            1 => 2,
            2 => 4,
            _ => 8,
        }
    }

    pub fn settings_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/settings.json")
    }

    pub fn load_or_default() -> Self {
        let path = Self::settings_path();
        let saved = Self::read_file(&path).unwrap_or_else(|error| {
            warn!("{} cannot be read: {error}", path.display());
            None
        });
        saved.unwrap_or_default()
    }

    /// `None`: there is no such file.
    fn read_file(path: &Path) -> io::Result<Option<Self>> {
        match fs::read(path) {
            Ok(text) => Ok(Some(Self::read(&text)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Reads what [`save`](Self::save) has written. A key with an unknown name only costs its
    /// own place, which gets its first key again.
    fn read(text: &[u8]) -> serde_json::Result<Self> {
        const BYTE_ORDER_MARK: &[u8] = "\u{feff}".as_bytes();
        let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
        let mut saved: Value = serde_json::from_slice(text)?;
        if let Some(Value::Object(keys)) = saved.get_mut("keys") {
            keys.retain(|_, key| InputBind::deserialize(&*key).is_ok());
        }
        let mut settings: Self = serde_json::from_value(saved)?;
        settings.clamp_all();
        Ok(settings)
    }

    /// Where changes are kept.
    fn file(&self) -> Option<PathBuf> {
        (!self.is_automatic).then(Self::settings_path)
    }

    pub fn save(&self) {
        let Some(path) = self.file() else {
            return;
        };
        if let Err(error) = self.write(&path) {
            warn!("{} cannot be written: {error}", path.display());
        }
    }

    /// Somebody may have written into the old file by hand. If it cannot be read, a copy stays
    /// beside the new one.
    fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if Self::read_file(path).is_err() {
            let copy = path.with_extension("unreadable.json");
            fs::copy(path, &copy)?;
            warn!("What could not be read is in {} now", copy.display());
        }
        fs::write(path, serde_json::to_string_pretty(self)?)
    }

    pub fn reset_to_defaults(&mut self) {
        *self = Self {
            is_automatic: self.is_automatic,
            ..Self::default()
        };
        if let Some(path) = self.file() {
            let _ = fs::remove_file(path);
        }
    }

    pub fn apply_to_fps(&self, fps: &mut FpsSettings) {
        fps.fov = self.fov as f32;
        fps.sens_multiplier = self.sens_multiplier();
        fps.invert_x = self.inverted_hor;
        fps.invert_y = self.inverted_ver;
        fps.hold_crouch = self.hold_crouch;
        fps.camera_shake = self.camera_shake;
        fps.keys = self.keys;
    }
}

/// Marker for fill lights that should never have dynamic shadow maps forced on by settings.
#[derive(Component)]
pub struct NoDynamicShadow;

/// Marker on any 3D camera whose `Bloom`, `MotionBlur`, `SSAO`, `Fxaa`, and shadow filter
/// should track `GameSettings` live.
///
/// Each of them has fog, which only shows where a scene gives it a colour. Bevy draws
/// everything with other shaders as soon as there is fog, and leaves it out until they are
/// ready. So a room would vanish for a moment when fog comes up in it.
#[derive(Component)]
#[require(DistanceFog { color: Color::NONE, ..default() })]
pub struct ManagedGraphicsCamera {
    /// Base bloom intensity for `Fancy` mode (`Fast` uses half).
    pub bloom_intensity: f32,
    /// Whether `GameSettings.fov` overrides this camera's perspective projection FOV.
    pub apply_fov: bool,
    /// Whether this scene uses Ambient Occlusion (`LobbyPP` `sa0#902` omits AO; `GamePP` enables it).
    pub allow_ao: bool,
}

impl Default for ManagedGraphicsCamera {
    fn default() -> Self {
        Self {
            bloom_intensity: 0.15,
            apply_fov: true,
            allow_ao: true,
        }
    }
}

/// Plugin that loads `GameSettings`, syncs it to `FpsSettings`, `GlobalVolume`, `Window`,
/// cameras, and lights, and runs the `Max FPS` frame-rate limiter when VSync is off.
pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        let loaded = GameSettings::load_or_default();
        let mut fps = FpsSettings::default();
        loaded.apply_to_fps(&mut fps);
        app.insert_resource(loaded)
            .insert_resource(fps)
            .add_systems(
                Update,
                (
                    sync_fps_and_audio_settings,
                    apply_video_settings,
                    apply_graphics_settings,
                ),
            )
            .add_systems(Last, apply_fps_limit);
    }
}

fn sync_fps_and_audio_settings(
    settings: Res<GameSettings>,
    mut fps: ResMut<FpsSettings>,
    mut global_vol: Option<ResMut<GlobalVolume>>,
) {
    if settings.is_changed() {
        settings.apply_to_fps(&mut fps);
        if let Some(ref mut gv) = global_vol {
            gv.volume = Volume::Linear(settings.master_volume());
        }
    }
}

fn apply_video_settings(
    mut settings: ResMut<GameSettings>,
    mut windows: Query<&mut Window>,
    mut last_applied: Local<Option<(bool, usize, usize)>>,
) {
    let preview_mode = std::env::args_os().any(|a| {
        a == "--menu-preview"
            || a == "--dorm-preview"
            || a == "--settings-preview"
            || a == "--map-preview"
            || a == "--fx-preview"
            || a == "--lobby-preview"
    });
    if preview_mode || settings.is_automatic {
        return;
    }
    let Ok(mut win) = windows.single_mut() else {
        return;
    };
    let key = (
        settings.fullscreen,
        settings.fullscreen_mode,
        settings.vsync,
    );
    if *last_applied != Some(key) {
        *last_applied = Some(key);
        win.present_mode = match settings.vsync {
            0 => PresentMode::AutoNoVsync,
            1 => PresentMode::Fifo,
            _ => PresentMode::AutoVsync,
        };
        win.mode = if !settings.fullscreen || settings.fullscreen_mode == 3 {
            WindowMode::Windowed
        } else if settings.fullscreen_mode == 0 {
            WindowMode::Fullscreen(MonitorSelection::Current, VideoModeSelection::Current)
        } else {
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        };
    }
    if settings.pending_resolution_apply {
        settings.pending_resolution_apply = false;
        let (w, h, _) = settings.resolution();
        win.resolution.set(w as f32, h as f32);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_graphics_settings(
    mut commands: Commands,
    settings: Res<GameSettings>,
    mut point_shadow_map: Option<ResMut<PointLightShadowMap>>,
    mut point_lights: Query<&mut PointLight, Without<NoDynamicShadow>>,
    mut cameras: Query<(
        Entity,
        Ref<ManagedGraphicsCamera>,
        &mut Projection,
        Option<&FpsCamera>,
    )>,
) {
    let dirty = settings.is_changed()
        || cameras.iter().any(|(_, m, _, _)| m.is_added())
        || point_lights.iter_mut().any(|l| l.is_added());
    if !dirty {
        return;
    }

    if let Some(ref mut map) = point_shadow_map {
        let want = settings.point_shadow_map_size();
        if map.size != want {
            map.size = want;
        }
    }

    let shadows_on = settings.shadow_quality > 0;
    for mut light in &mut point_lights {
        light.shadow_maps_enabled = shadows_on;
    }

    for (entity, managed, mut proj, fps_cam) in &mut cameras {
        if managed.apply_fov || fps_cam.is_some() {
            if let Projection::Perspective(ref mut p) = *proj {
                p.fov = (settings.fov as f32).to_radians();
            }
        }
        let mut e = commands.entity(entity);
        // Only Bevy's own materials ask for it. The others have the filter of the original.
        e.insert(ShadowFilteringMethod::Hardware2x2);

        // Anti-aliasing: Off removes Fxaa; x2/x4/x8 scales Fxaa sensitivity.
        match settings.anti_aliasing {
            0 => {
                e.remove::<Fxaa>();
            }
            1 => {
                e.insert(Fxaa {
                    enabled: true,
                    edge_threshold: Sensitivity::Medium,
                    edge_threshold_min: Sensitivity::Medium,
                });
            }
            2 => {
                e.insert(Fxaa {
                    enabled: true,
                    edge_threshold: Sensitivity::High,
                    edge_threshold_min: Sensitivity::High,
                });
            }
            _ => {
                e.insert(Fxaa {
                    enabled: true,
                    edge_threshold: Sensitivity::Ultra,
                    edge_threshold_min: Sensitivity::Ultra,
                });
            }
        }

        // Bloom: PPController.SetBloom (0x12D0FF0) -> Off / Fast / Fancy
        match settings.bloom {
            0 => {
                e.remove::<Bloom>();
            }
            1 => {
                e.insert(Bloom {
                    intensity: managed.bloom_intensity * 0.55,
                    low_frequency_boost: 0.35,
                    max_mip_dimension: 128,
                    prefilter: BloomPrefilter {
                        threshold: 1.0,
                        threshold_softness: 0.5,
                    },
                    ..Bloom::OLD_SCHOOL
                });
            }
            _ => {
                e.insert(Bloom {
                    intensity: managed.bloom_intensity,
                    low_frequency_boost: 0.5,
                    max_mip_dimension: 256,
                    prefilter: BloomPrefilter {
                        threshold: 1.0,
                        threshold_softness: 0.5,
                    },
                    ..Bloom::OLD_SCHOOL
                });
            }
        }

        // Motion Blur: PPController.SetMotionBlur (0x12D1110)
        if settings.motion_blur {
            e.insert(MotionBlur {
                shutter_angle: 0.5,
                samples: 2,
            });
        } else {
            e.remove::<MotionBlur>();
        }

        // Ambient Occlusion: PPController.SetAO (0x12D0FB0)
        // Only enable on cameras whose Unity PostProcessProfile includes AO (`GamePP`), using
        // `Low` GTAO quality to match Unity PostProcessing v2's lightweight downsampled AO.
        if settings.ambient_occlusion && managed.allow_ao {
            e.insert(ScreenSpaceAmbientOcclusion {
                quality_level: ScreenSpaceAmbientOcclusionQualityLevel::Low,
                ..default()
            });
        } else {
            e.remove::<ScreenSpaceAmbientOcclusion>();
        }
    }
}

/// Software frame limiter matching `CurrentSettings.UpdateMaxFps` (`0x1050470`) when VSync is off.
fn apply_fps_limit(settings: Res<GameSettings>, mut last_frame: Local<Option<Instant>>) {
    if settings.vsync != 0 || settings.fps_limit >= 500 {
        *last_frame = Some(Instant::now());
        return;
    }
    let target = Duration::from_secs_f64(1.0 / settings.fps_limit.max(30) as f64);
    let now = Instant::now();
    if let Some(prev) = *last_frame {
        let elapsed = now.saturating_duration_since(prev);
        if elapsed < target {
            let rem = target - elapsed;
            if rem > Duration::from_millis(2) {
                std::thread::sleep(rem - Duration::from_millis(1));
            }
            while Instant::now().saturating_duration_since(prev) < target {
                std::hint::spin_loop();
            }
        }
    }
    *last_frame = Some(Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{input::keyboard::NativeKeyCode, reflect::Typed};
    use std::collections::HashSet;

    #[test]
    fn defaults_match_player_save_ctor() {
        let s = GameSettings::default();
        assert!(s.camera_shake);
        assert_eq!(s.fov, 85);
        assert_eq!(s.sensitivity, 100);
        assert_eq!(s.input_delay, 2);
        assert!(!s.inverted_hor && !s.inverted_ver);
        assert!(s.chat_enabled && !s.streamer_mode);
        assert!(s.hold_crouch);
        assert_eq!(s.keys.forward, InputBind::Key(KeyCode::KeyW));
        assert_eq!(s.keys.sprint, InputBind::Key(KeyCode::ShiftLeft));
        assert_eq!(s.keys.left_click, InputBind::Mouse(MouseButton::Left));
        assert_eq!(s.shadow_quality, 2);
        assert_eq!(s.shadow_resolution, 2);
        assert_eq!(s.shadow_distance, 2);
        assert_eq!(s.shadow_cascades, 1);
        assert_eq!(s.texture_quality, 2);
        assert_eq!(s.anti_aliasing, 1);
        assert_eq!(s.aa_samples(), 2);
        assert!(s.soft_particles);
        assert_eq!(s.bloom, 2);
        assert!(!s.motion_blur);
        assert!(s.ambient_occlusion);
        assert_eq!(s.vsync, 0);
        assert_eq!(s.fps_limit, 144);
        assert_eq!(s.volume, 7);
        assert_eq!(s.music, 5);
        assert!((s.master_volume() - 0.7).abs() < 1e-6);
        assert!((s.music_volume() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn pictures_of_shadows_are_as_large_as_in_the_original() {
        let with = |shadow_resolution, shadow_cascades| GameSettings {
            shadow_resolution,
            shadow_cascades,
            ..default()
        };
        let sizes = |side| [0, 1, 2, 3].map(|step| with(step, 0).sun_shadow_size(side));
        assert_eq!(sizes(1920), [1024, 2048, 4096, 4096]);
        assert_eq!(sizes(1280), [1024, 2048, 4096, 4096]);
        assert_eq!(sizes(2560), [2048, 4096, 4096, 4096]);
        assert_eq!(sizes(0), [32; 4]);
        // Two cascades share a picture of 4096 texels.
        assert_eq!(with(2, 1).sun_shadow_size(1920), 2048);
        assert_eq!(with(2, 2).sun_shadow_size(1920), 2048);

        let distances = [0, 1, 2, 3].map(|shadow_distance| {
            let settings = GameSettings {
                shadow_distance,
                ..default()
            };
            settings.shadow_max_distance()
        });
        assert_eq!(distances, [0.0, 40.0, 80.0, 120.0]);
    }

    #[test]
    fn automatic_runs_keep_nothing() {
        let mut settings = GameSettings::default();
        assert!(settings.file().is_some());
        settings.is_automatic = true;
        settings.reset_to_defaults();
        assert_eq!(settings.file(), None);
    }

    #[test]
    fn clamp_and_fps_sync_work() {
        let mut s = GameSettings::default();
        s.fov = 999;
        s.sensitivity = -50;
        s.input_delay = 99;
        s.fps_limit = 5;
        s.volume = 20;
        s.music = -3;
        s.clamp_all();
        assert_eq!(s.fov, 120);
        assert_eq!(s.sensitivity, 0);
        assert_eq!(s.input_delay, 5);
        assert_eq!(s.fps_limit, 30);
        assert_eq!(s.volume, 10);
        assert_eq!(s.music, 0);

        s.sensitivity = 150;
        s.inverted_hor = true;
        s.hold_crouch = false;
        s.keys.jump = InputBind::Key(KeyCode::KeyF);
        let mut fps = FpsSettings::default();
        s.apply_to_fps(&mut fps);
        assert_eq!(fps.fov, 120.0);
        assert!((fps.sens_multiplier - 1.5).abs() < 1e-6);
        assert!(fps.invert_x && !fps.invert_y);
        assert!(!fps.hold_crouch);
        assert_eq!(fps.keys.jump, InputBind::Key(KeyCode::KeyF));
    }

    #[test]
    fn settings_serialize_roundtrip() {
        let mut s = GameSettings::default();
        s.fov = 105;
        s.keys.crouch = InputBind::Key(KeyCode::ControlLeft);
        s.bloom = 1;
        let json = serde_json::to_string(&s).unwrap();
        let back: GameSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn every_key_can_be_read_back() {
        let keys = KeyCode::type_info().as_enum().unwrap().variant_names();
        let mut labels = HashSet::new();
        for name in keys.iter().filter(|name| **name != "Unidentified") {
            // An older file has the name that Bevy gives the key.
            let key = InputBind::from_label(name).unwrap();
            assert_eq!(format!("{key:?}"), format!("Key({name})"));
            assert_eq!(InputBind::from_label(&key.label()), Some(key));
            assert!(labels.insert(key.label()), "two keys are {}", key.label());
        }
        assert!(labels.len() > 150, "{}", labels.len());
        assert_eq!(InputBind::from_label("Unidentified"), None);
    }

    #[test]
    fn a_key_with_an_unknown_name_only_costs_its_own_place() {
        let mut settings = GameSettings {
            first_start: false,
            mic_setting: MIC_OFF,
            ..default()
        };
        settings.keys.jump = InputBind::Key(KeyCode::Numpad0);
        settings.keys.crouch = InputBind::Key(KeyCode::Unidentified(NativeKeyCode::Windows(7)));
        settings.keys.drop = InputBind::Mouse(MouseButton::Other(7));
        let text = serde_json::to_string_pretty(&settings).unwrap();
        settings.keys.crouch = KeyBindings::default().crouch;
        let read = |text: &str| GameSettings::read(text.as_bytes()).ok();
        assert_eq!(read(&format!("\u{feff}{text}")), Some(settings.clone()));
        // A file from before there was a key for the microphone.
        let text = text.replace("voip_key", "of_old");
        assert_eq!(read(&text), Some(settings));
        assert_eq!(read("{}"), Some(GameSettings::default()));
        assert_eq!(read("{ \"fov\": 90"), None);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_kept() {
        let folder = GameSettings::settings_path()
            .with_file_name("tmp")
            .join("settings");
        let _ = fs::remove_dir_all(&folder);
        let path = folder.join("settings.json");
        let copy = folder.join("settings.unreadable.json");
        let settings = GameSettings {
            fov: 100,
            ..default()
        };
        let load = || GameSettings::read_file(&path).map_err(|error| error.kind());
        assert_eq!(load(), Ok(None));
        settings.write(&path).unwrap();
        assert_eq!(load(), Ok(Some(settings.clone())));
        settings.write(&path).unwrap();
        assert!(!copy.exists());

        // The shell of Windows writes UTF-16 into files.
        let text = "\u{feff}{ \"fov\": 90 }".encode_utf16();
        let text: Vec<u8> = text.flat_map(u16::to_le_bytes).collect();
        fs::write(&path, &text).unwrap();
        assert_eq!(load(), Err(io::ErrorKind::InvalidData));
        settings.write(&path).unwrap();
        settings.write(&path).unwrap();
        assert_eq!(load(), Ok(Some(settings)));
        assert_eq!(fs::read(&copy).unwrap(), text);
        fs::remove_dir_all(folder).unwrap();
    }
}
