//! The settings that the window shows: what each is called, which values it can have, and its
//! place in [`GameSettings`].

use fps_controller::settings::{
    AA_LABELS, BLOOM_LABELS, FULLSCREEN_MODE_LABELS, GameSettings, InputBind, MIC_SETTING_LABELS,
    SHADOW_CASCADE_LABELS, SHADOW_DIST_LABELS, SHADOW_QUALITY_LABELS, SHADOW_RES_LABELS,
    TEXTURE_RES_LABELS, VSYNC_LABELS,
};

/// A setting with a place of its own.
pub trait Kind: Copy + Send + Sync + 'static {
    type Value: Copy + PartialEq;

    fn title(self) -> &'static str;
    fn place(self, settings: &mut GameSettings) -> &mut Self::Value;

    fn read(self, settings: &GameSettings) -> Self::Value {
        *self.place(&mut settings.clone())
    }
}

/// On or off (`BoolSetting`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    CameraShake,
    InvertedHorizontal,
    InvertedVertical,
    ChatMessages,
    StreamerMode,
    HoldToCrouch,
    SoftParticles,
    MotionBlur,
    AmbientOcclusion,
    Fullscreen,
    DeafenVoices,
}

impl Kind for Switch {
    type Value = bool;

    fn title(self) -> &'static str {
        match self {
            Self::CameraShake => "Camera Shake",
            Self::InvertedHorizontal => "Inverted Mouse Horizontal",
            Self::InvertedVertical => "Inverted Mouse Vertical",
            Self::ChatMessages => "Enable Chat Messages",
            Self::StreamerMode => "Streamer Mode",
            Self::HoldToCrouch => "Hold to crouch",
            Self::SoftParticles => "Soft Particles",
            Self::MotionBlur => "Motion Blur",
            Self::AmbientOcclusion => "Ambient Occlusion",
            Self::Fullscreen => "Fullscreen",
            Self::DeafenVoices => "Deafen Voice Chat",
        }
    }

    fn place(self, settings: &mut GameSettings) -> &mut bool {
        match self {
            Self::CameraShake => &mut settings.camera_shake,
            Self::InvertedHorizontal => &mut settings.inverted_hor,
            Self::InvertedVertical => &mut settings.inverted_ver,
            Self::ChatMessages => &mut settings.chat_enabled,
            Self::StreamerMode => &mut settings.streamer_mode,
            Self::HoldToCrouch => &mut settings.hold_crouch,
            Self::SoftParticles => &mut settings.soft_particles,
            Self::MotionBlur => &mut settings.motion_blur,
            Self::AmbientOcclusion => &mut settings.ambient_occlusion,
            Self::Fullscreen => &mut settings.fullscreen,
            Self::DeafenVoices => &mut settings.deaf,
        }
    }
}

/// One of a few values (`ScrollSettings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    ShadowQuality,
    ShadowResolution,
    ShadowDistance,
    ShadowCascades,
    TextureResolution,
    AntiAliasing,
    Bloom,
    FullscreenMode,
    VSync,
    MicrophoneUsage,
}

impl Choice {
    pub fn names(self) -> &'static [&'static str] {
        match self {
            Self::ShadowQuality => &SHADOW_QUALITY_LABELS,
            Self::ShadowResolution => &SHADOW_RES_LABELS,
            Self::ShadowDistance => &SHADOW_DIST_LABELS,
            Self::ShadowCascades => &SHADOW_CASCADE_LABELS,
            Self::TextureResolution => &TEXTURE_RES_LABELS,
            Self::AntiAliasing => &AA_LABELS,
            Self::Bloom => &BLOOM_LABELS,
            Self::FullscreenMode => &FULLSCREEN_MODE_LABELS,
            Self::VSync => &VSYNC_LABELS,
            Self::MicrophoneUsage => &MIC_SETTING_LABELS,
        }
    }
}

impl Kind for Choice {
    /// The place in the names.
    type Value = usize;

    fn title(self) -> &'static str {
        match self {
            Self::ShadowQuality => "Shadow Quality",
            Self::ShadowResolution => "Shadow Resolution",
            Self::ShadowDistance => "Shadow Distance",
            Self::ShadowCascades => "Shadow Cascades",
            Self::TextureResolution => "Texture Resolution",
            Self::AntiAliasing => "Anti Aliasing",
            Self::Bloom => "Bloom",
            Self::FullscreenMode => "Fullscreen Mode",
            Self::VSync => "VSync",
            Self::MicrophoneUsage => "Microphone usage",
        }
    }

    fn place(self, settings: &mut GameSettings) -> &mut usize {
        match self {
            Self::ShadowQuality => &mut settings.shadow_quality,
            Self::ShadowResolution => &mut settings.shadow_resolution,
            Self::ShadowDistance => &mut settings.shadow_distance,
            Self::ShadowCascades => &mut settings.shadow_cascades,
            Self::TextureResolution => &mut settings.texture_quality,
            Self::AntiAliasing => &mut settings.anti_aliasing,
            Self::Bloom => &mut settings.bloom,
            Self::FullscreenMode => &mut settings.fullscreen_mode,
            Self::VSync => &mut settings.vsync,
            Self::MicrophoneUsage => &mut settings.mic_setting,
        }
    }
}

/// A whole number that the player drags (`SliderSetting`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Amount {
    Fov,
    Sensitivity,
    InputDelay,
    MaxFps,
    MasterVolume,
    MusicVolume,
}

impl Amount {
    /// The least and the most.
    pub fn bounds(self) -> [i32; 2] {
        match self {
            Self::Fov => [50, 120],
            Self::Sensitivity => [0, 500],
            Self::InputDelay => [0, 5],
            Self::MaxFps => [30, 500],
            Self::MasterVolume | Self::MusicVolume => [0, 10],
        }
    }
}

impl Kind for Amount {
    type Value = i32;

    fn title(self) -> &'static str {
        match self {
            Self::Fov => "FOV",
            Self::Sensitivity => "Sensitivity",
            Self::InputDelay => "Input Delay",
            Self::MaxFps => "Max FPS",
            Self::MasterVolume => "Master volume",
            Self::MusicVolume => "Music volume",
        }
    }

    fn place(self, settings: &mut GameSettings) -> &mut i32 {
        match self {
            Self::Fov => &mut settings.fov,
            Self::Sensitivity => &mut settings.sensitivity,
            Self::InputDelay => &mut settings.input_delay,
            Self::MaxFps => &mut settings.fps_limit,
            Self::MasterVolume => &mut settings.volume,
            Self::MusicVolume => &mut settings.music,
        }
    }
}

/// What a key does (`ControlSetting`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeybindSlot {
    Forward,
    Backward,
    Left,
    Right,
    Jump,
    Sprint,
    Crouch,
    Interact,
    Inventory,
    Drop,
    LeftClick,
    RightClick,
    VoipKey,
}

impl KeybindSlot {
    /// What the question for a new key calls it (`KeyListener.ListenForKey` `0xD0E6E0`).
    pub fn short_name(self) -> &'static str {
        match self {
            Self::Forward => "Forward",
            Self::Backward => "Backward",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Jump => "Jump",
            Self::Sprint => "Sprint",
            Self::Crouch => "Crouch",
            Self::Interact => "Interact",
            Self::Inventory => "Inventory",
            Self::Drop => "Drop",
            Self::LeftClick => "Left Click / Attack",
            Self::RightClick => "Right Click / Build",
            Self::VoipKey => "Use Mic",
        }
    }
}

impl Kind for KeybindSlot {
    type Value = InputBind;

    fn title(self) -> &'static str {
        match self {
            Self::Forward => "Move Forward",
            Self::Backward => "Move Backward",
            Self::Left => "Move Left",
            Self::Right => "Move Right",
            Self::Jump => "Jump",
            Self::Sprint => "Sprint",
            Self::Crouch => "Crouch / Slide",
            Self::Interact => "Interact",
            Self::Inventory => "Inventory",
            Self::Drop => "Drop Item",
            Self::LeftClick => "Left Click / Attack",
            Self::RightClick => "Right Click / Build",
            Self::VoipKey => "Microphone button",
        }
    }

    fn place(self, settings: &mut GameSettings) -> &mut InputBind {
        let keys = &mut settings.keys;
        match self {
            Self::Forward => &mut keys.forward,
            Self::Backward => &mut keys.backward,
            Self::Left => &mut keys.left,
            Self::Right => &mut keys.right,
            Self::Jump => &mut keys.jump,
            Self::Sprint => &mut keys.sprint,
            Self::Crouch => &mut keys.crouch,
            Self::Interact => &mut keys.interact,
            Self::Inventory => &mut keys.inventory,
            Self::Drop => &mut keys.drop,
            Self::LeftClick => &mut keys.left_click,
            Self::RightClick => &mut keys.right_click,
            Self::VoipKey => &mut keys.voip_key,
        }
    }
}
