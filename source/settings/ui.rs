//! Crab Game 5-tab Settings window (`Gameplay`, `Controls`, `Graphics`, `Video`, `Audio`),
//! matching `level0` Settings UI (`gameplay.png`, `controls.png`, `graphics.png`, `video.png`)
//! and wired live to `fps_controller::settings::GameSettings`.

use crate::{
    sound::{MenuAudioHandles, UiSfxCooldown, play_btn_sfx, play_scroll_sfx},
    ui::{
        fade::UiFadeIn,
        hover::{HoverBgTint, HoverChildImageTint, HoverSfx},
        menu::{MenuFonts, render_sdf_text, unit},
    },
};
use bevy::{
    input::mouse::MouseWheel,
    picking::{Pickable, events::PointerClick, hover::Hovered, pointer::PointerButton},
    prelude::*,
};
use fps_controller::{
    settings::{
        AA_LABELS, BLOOM_LABELS, FULLSCREEN_MODE_LABELS, GameSettings, InputBind,
        MIC_SETTING_LABELS, RESOLUTIONS, SHADOW_CASCADE_LABELS, SHADOW_DIST_LABELS,
        SHADOW_QUALITY_LABELS, SHADOW_RES_LABELS, TEXTURE_RES_LABELS, VSYNC_LABELS,
    },
    voice::microphone,
};

const BG_WINDOW: Color = Color::srgb(0.239, 0.239, 0.322); // #3d3d52
const BG_TAB_ACTIVE: Color = Color::srgb(0.227, 0.278, 0.800); // #3a47cc
const BG_TAB_INACTIVE: Color = Color::srgb(0.388, 0.392, 0.451); // #636473
const BG_ROW: Color = Color::srgba(0.08, 0.085, 0.135, 0.75);
const BG_VALUE_BOX: Color = Color::srgb(0.06, 0.065, 0.105);
const BG_RED: Color = Color::srgb(0.88, 0.08, 0.08);
const SLIDER_FILL: Color = Color::srgb(0.227, 0.278, 0.800);
const SLIDER_TRACK: Color = Color::srgb(0.06, 0.065, 0.105);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Gameplay,
    Controls,
    Graphics,
    Video,
    Audio,
}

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
            Self::RightClick => "Right Click",
            Self::VoipKey => "Microphone button",
        }
    }

    fn get(self, s: &GameSettings) -> InputBind {
        match self {
            Self::Forward => s.keys.forward,
            Self::Backward => s.keys.backward,
            Self::Left => s.keys.left,
            Self::Right => s.keys.right,
            Self::Jump => s.keys.jump,
            Self::Sprint => s.keys.sprint,
            Self::Crouch => s.keys.crouch,
            Self::Interact => s.keys.interact,
            Self::Inventory => s.keys.inventory,
            Self::Drop => s.keys.drop,
            Self::LeftClick => s.keys.left_click,
            Self::RightClick => s.keys.right_click,
            Self::VoipKey => s.keys.voip_key,
        }
    }

    fn set(self, s: &mut GameSettings, bind: InputBind) {
        match self {
            Self::Forward => s.keys.forward = bind,
            Self::Backward => s.keys.backward = bind,
            Self::Left => s.keys.left = bind,
            Self::Right => s.keys.right = bind,
            Self::Jump => s.keys.jump = bind,
            Self::Sprint => s.keys.sprint = bind,
            Self::Crouch => s.keys.crouch = bind,
            Self::Interact => s.keys.interact = bind,
            Self::Inventory => s.keys.inventory = bind,
            Self::Drop => s.keys.drop = bind,
            Self::LeftClick => s.keys.left_click = bind,
            Self::RightClick => s.keys.right_click = bind,
            Self::VoipKey => s.keys.voip_key = bind,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderKind {
    Fov,
    Sensitivity,
    InputDelay,
    FpsLimit,
    Volume,
    Music,
}

impl SliderKind {
    fn bounds(self) -> (i32, i32) {
        match self {
            Self::Fov => (50, 120),
            Self::Sensitivity => (0, 500),
            Self::InputDelay => (0, 5),
            Self::FpsLimit => (30, 500),
            Self::Volume => (0, 10),
            Self::Music => (0, 10),
        }
    }

    fn get(self, s: &GameSettings) -> i32 {
        match self {
            Self::Fov => s.fov,
            Self::Sensitivity => s.sensitivity,
            Self::InputDelay => s.input_delay,
            Self::FpsLimit => s.fps_limit,
            Self::Volume => s.volume,
            Self::Music => s.music,
        }
    }

    fn set(self, s: &mut GameSettings, val: i32) {
        let (mn, mx) = self.bounds();
        let v = val.clamp(mn, mx);
        match self {
            Self::Fov => s.fov = v,
            Self::Sensitivity => s.sensitivity = v,
            Self::InputDelay => s.input_delay = v,
            Self::FpsLimit => s.fps_limit = v,
            Self::Volume => s.volume = v,
            Self::Music => s.music = v,
        }
    }
}

/// Shared state for the Crab Game Settings window (works in Main Menu and in-game Pause Menu).
#[derive(Resource, Default)]
pub struct SettingsUiState {
    pub open: bool,
    pub tab: SettingsTab,
    pub scroll_px: f32,
    pub listening_key: Option<KeybindSlot>,
    pub dragging_slider: Option<SliderKind>,
    pub dirty: bool,
    pub just_opened: bool,
}

/// The player has reset the save file, which holds more than the settings in the original.
#[derive(Message, Debug, Clone, Copy)]
pub struct SaveReset;

#[derive(Component)]
pub struct SettingsUiRoot;

#[derive(Component)]
struct SettingsScrollContent;

#[derive(Component)]
struct SliderTrack {
    kind: SliderKind,
}

#[derive(Component, Clone, Copy)]
enum SettingsClick {
    Close,
    Tab(SettingsTab),
    ToggleCamShake,
    ToggleInvertHor,
    ToggleInvertVer,
    ToggleChat,
    ToggleStreamer,
    ResetSave,
    ToggleHoldCrouch,
    StartRebind(KeybindSlot),
    ScrollShadowQuality(i32),
    ScrollShadowRes(i32),
    ScrollShadowDist(i32),
    ScrollShadowCascades(i32),
    ScrollTextureRes(i32),
    ScrollAA(i32),
    ToggleSoftParticles,
    ScrollBloom(i32),
    ToggleMotionBlur,
    ToggleAO,
    ScrollResolution(i32),
    ApplyResolution,
    ToggleFullscreen,
    ScrollFullscreenMode(i32),
    ScrollVSync(i32),
    ScrollMicSetting(i32),
    ToggleDeaf,
}

pub fn install(app: &mut App) {
    app.init_resource::<SettingsUiState>()
        .add_message::<SaveReset>()
        .add_systems(
            Update,
            (
                handle_keybind_capture,
                handle_settings_clicks,
                handle_slider_drag,
                handle_settings_scroll,
                rebuild_settings_ui,
            )
                .chain()
                .run_if(|state: Res<SettingsUiState>| state.open || state.dirty),
        );
}

pub fn open_settings(state: &mut SettingsUiState, tab: SettingsTab) {
    state.just_opened = !state.open;
    state.open = true;
    state.tab = tab;
    state.scroll_px = 0.0;
    state.listening_key = None;
    state.dragging_slider = None;
    state.dirty = true;
}

pub fn close_settings(state: &mut SettingsUiState) {
    state.open = false;
    state.just_opened = false;
    state.listening_key = None;
    state.dragging_slider = None;
    state.dirty = true;
}

fn handle_keybind_capture(
    mut state: ResMut<SettingsUiState>,
    mut settings: ResMut<GameSettings>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
) {
    let Some(slot) = state.listening_key else {
        return;
    };
    if keys.just_pressed(KeyCode::Escape) {
        state.listening_key = None;
        state.dirty = true;
        return;
    }
    if let Some(&k) = keys.get_just_pressed().next() {
        slot.set(&mut settings, InputBind::Key(k));
        settings.save();
        state.listening_key = None;
        state.dirty = true;
        return;
    }
    if let Some(&m) = mouse.get_just_pressed().next() {
        slot.set(&mut settings, InputBind::Mouse(m));
        settings.save();
        state.listening_key = None;
        state.dirty = true;
    }
}

fn handle_settings_clicks(
    mut commands: Commands,
    (mut clicks, mut resets): (MessageReader<PointerClick>, MessageWriter<SaveReset>),
    mut state: ResMut<SettingsUiState>,
    mut settings: ResMut<GameSettings>,
    sfx: Option<Res<MenuAudioHandles>>,
    actions: Query<&SettingsClick>,
    parents: Query<&ChildOf>,
) {
    if !state.open || state.listening_key.is_some() {
        clicks.clear();
        return;
    }
    for click in clicks.read() {
        if click.button != PointerButton::Primary {
            continue;
        }
        let mut cursor = click.entity;
        let mut found = None;
        for _ in 0..5 {
            if let Ok(act) = actions.get(cursor) {
                found = Some(*act);
                break;
            }
            if let Ok(parent) = parents.get(cursor) {
                cursor = parent.parent();
            } else {
                break;
            }
        }
        let Some(act) = found else {
            continue;
        };
        if let Some(ref sfx) = sfx {
            play_btn_sfx(&mut commands, sfx, settings.master_volume());
        }
        let mut save = true;
        match act {
            SettingsClick::Close => {
                close_settings(&mut state);
                save = false;
            }
            SettingsClick::Tab(t) => {
                state.tab = t;
                state.scroll_px = 0.0;
                state.dirty = true;
                save = false;
            }
            SettingsClick::ToggleCamShake => settings.camera_shake = !settings.camera_shake,
            SettingsClick::ToggleInvertHor => settings.inverted_hor = !settings.inverted_hor,
            SettingsClick::ToggleInvertVer => settings.inverted_ver = !settings.inverted_ver,
            SettingsClick::ToggleChat => settings.chat_enabled = !settings.chat_enabled,
            SettingsClick::ToggleStreamer => settings.streamer_mode = !settings.streamer_mode,
            SettingsClick::ResetSave => {
                settings.reset_to_defaults();
                resets.write(SaveReset);
                save = false;
            }
            SettingsClick::ToggleHoldCrouch => settings.hold_crouch = !settings.hold_crouch,
            SettingsClick::StartRebind(slot) => {
                state.listening_key = Some(slot);
                save = false;
            }
            SettingsClick::ScrollShadowQuality(d) => {
                settings.shadow_quality =
                    step_usize(settings.shadow_quality, d, SHADOW_QUALITY_LABELS.len() - 1);
            }
            SettingsClick::ScrollShadowRes(d) => {
                settings.shadow_resolution =
                    step_usize(settings.shadow_resolution, d, SHADOW_RES_LABELS.len() - 1);
            }
            SettingsClick::ScrollShadowDist(d) => {
                settings.shadow_distance =
                    step_usize(settings.shadow_distance, d, SHADOW_DIST_LABELS.len() - 1);
            }
            SettingsClick::ScrollShadowCascades(d) => {
                settings.shadow_cascades =
                    step_usize(settings.shadow_cascades, d, SHADOW_CASCADE_LABELS.len() - 1);
            }
            SettingsClick::ScrollTextureRes(d) => {
                settings.texture_quality =
                    step_usize(settings.texture_quality, d, TEXTURE_RES_LABELS.len() - 1);
            }
            SettingsClick::ScrollAA(d) => {
                settings.anti_aliasing = step_usize(settings.anti_aliasing, d, AA_LABELS.len() - 1);
            }
            SettingsClick::ToggleSoftParticles => {
                settings.soft_particles = !settings.soft_particles
            }
            SettingsClick::ScrollBloom(d) => {
                settings.bloom = step_usize(settings.bloom, d, BLOOM_LABELS.len() - 1);
            }
            SettingsClick::ToggleMotionBlur => settings.motion_blur = !settings.motion_blur,
            SettingsClick::ToggleAO => settings.ambient_occlusion = !settings.ambient_occlusion,
            SettingsClick::ScrollResolution(d) => {
                let len = RESOLUTIONS.len() as i32;
                settings.resolution_idx =
                    ((settings.resolution_idx as i32 + d).rem_euclid(len)) as usize;
            }
            SettingsClick::ApplyResolution => {
                settings.pending_resolution_apply = true;
            }
            SettingsClick::ToggleFullscreen => settings.fullscreen = !settings.fullscreen,
            SettingsClick::ScrollFullscreenMode(d) => {
                settings.fullscreen_mode = step_usize(
                    settings.fullscreen_mode,
                    d,
                    FULLSCREEN_MODE_LABELS.len() - 1,
                );
            }
            SettingsClick::ScrollVSync(d) => {
                settings.vsync = step_usize(settings.vsync, d, VSYNC_LABELS.len() - 1);
            }
            SettingsClick::ScrollMicSetting(d) => {
                settings.mic_setting =
                    step_usize(settings.mic_setting, d, MIC_SETTING_LABELS.len() - 1);
            }
            SettingsClick::ToggleDeaf => settings.deaf = !settings.deaf,
        }
        if save {
            settings.clamp_all();
            settings.save();
        }
        state.dirty = true;
    }
}

fn step_usize(cur: usize, delta: i32, max: usize) -> usize {
    (cur as i32 + delta).clamp(0, max as i32) as usize
}

#[allow(clippy::too_many_arguments)]
fn handle_slider_drag(
    mut commands: Commands,
    time: Res<Time>,
    mouse: Res<ButtonInput<MouseButton>>,
    window: Query<&Window>,
    mut state: ResMut<SettingsUiState>,
    mut settings: ResMut<GameSettings>,
    sfx: Option<Res<MenuAudioHandles>>,
    mut cooldown: ResMut<UiSfxCooldown>,
    tracks: Query<(&SliderTrack, &ComputedNode, &UiGlobalTransform)>,
) {
    if !state.open || state.listening_key.is_some() {
        state.dragging_slider = None;
        return;
    }
    if mouse.just_released(MouseButton::Left) {
        if state.dragging_slider.is_some() {
            settings.save();
            state.dragging_slider = None;
        }
        return;
    }
    let Ok(win) = window.single() else {
        return;
    };
    let Some(cursor) = win.cursor_position() else {
        return;
    };

    if mouse.just_pressed(MouseButton::Left) {
        for (track, computed, gtf) in &tracks {
            let scale = computed.inverse_scale_factor;
            let center = gtf.translation * scale;
            let half = computed.size * scale * 0.5;
            if cursor.x >= center.x - half.x - 10.0
                && cursor.x <= center.x + half.x + 10.0
                && cursor.y >= center.y - half.y - 12.0
                && cursor.y <= center.y + half.y + 12.0
            {
                state.dragging_slider = Some(track.kind);
                break;
            }
        }
    }

    if let Some(kind) = state.dragging_slider {
        if mouse.pressed(MouseButton::Left) {
            for (track, computed, gtf) in &tracks {
                if track.kind != kind {
                    continue;
                }
                let scale = computed.inverse_scale_factor;
                let center = gtf.translation * scale;
                let width = (computed.size.x * scale).max(1.0);
                let left = center.x - width * 0.5;
                let frac = ((cursor.x - left) / width).clamp(0.0, 1.0);
                let (mn, mx) = kind.bounds();
                let new_val = mn + ((mx - mn) as f32 * frac).round() as i32;
                if new_val != kind.get(&settings) {
                    kind.set(&mut settings, new_val);
                    if let Some(ref sfx) = sfx {
                        play_scroll_sfx(
                            &mut commands,
                            sfx,
                            &mut cooldown,
                            time.elapsed_secs_f64(),
                            settings.master_volume(),
                        );
                    }
                    state.dirty = true;
                }
                break;
            }
        }
    }
}

fn handle_settings_scroll(
    mut commands: Commands,
    time: Res<Time>,
    mut wheel: MessageReader<MouseWheel>,
    mut state: ResMut<SettingsUiState>,
    settings: Res<GameSettings>,
    sfx: Option<Res<MenuAudioHandles>>,
    mut cooldown: ResMut<UiSfxCooldown>,
    mut content: Query<&mut Node, With<SettingsScrollContent>>,
) {
    if !state.open {
        wheel.clear();
        return;
    }
    let dy: f32 = wheel.read().map(|e| e.y).sum();
    if dy != 0.0 && state.tab == SettingsTab::Controls {
        let next = (state.scroll_px - dy * 48.0).clamp(0.0, 260.0);
        if (next - state.scroll_px).abs() > 0.5 {
            state.scroll_px = next;
            // Mutate scroll offset in-place instead of despawning and rebuilding the UI tree.
            for mut node in &mut content {
                node.top = unit(-state.scroll_px);
            }
            if let Some(ref sfx) = sfx {
                play_scroll_sfx(
                    &mut commands,
                    sfx,
                    &mut cooldown,
                    time.elapsed_secs_f64(),
                    settings.master_volume(),
                );
            }
        }
    }
}

fn rebuild_settings_ui(
    mut commands: Commands,
    time: Res<Time>,
    mut state: ResMut<SettingsUiState>,
    settings: Res<GameSettings>,
    fonts: Option<Res<MenuFonts>>,
    mut cooldown: ResMut<UiSfxCooldown>,
    mut images: ResMut<Assets<Image>>,
    roots: Query<Entity, With<SettingsUiRoot>>,
) {
    if !state.dirty {
        return;
    }
    state.dirty = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    if !state.open {
        return;
    }
    let Some(fonts) = fonts else {
        return;
    };
    cooldown.suppress_briefly(time.elapsed_secs_f64());

    let tab = state.tab;
    let scroll_px = state.scroll_px;
    let listening = state.listening_key;
    let fade_in = state.just_opened;
    state.just_opened = false;

    let mut root_cmd = commands.spawn((
        SettingsUiRoot,
        Hovered::default(),
        GlobalZIndex(40),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
        BackgroundColor(Color::srgba(
            0.0,
            0.0,
            0.0,
            if fade_in { 0.0 } else { 0.35 },
        )),
    ));
    if fade_in {
        root_cmd.insert(UiFadeIn::backdrop(0.35));
    }
    root_cmd.with_children(|backdrop| {
        // Outer Crab Game settings frame (#3d3d52, ~940x760)
        backdrop
            .spawn((
                Node {
                    width: unit(940.0),
                    height: unit(760.0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(unit(16.0)),
                    row_gap: unit(14.0),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(BG_WINDOW),
            ))
            .with_children(|win| {
                // Header: 5 tabs + red circular X button
                win.spawn(Node {
                    width: percent(100),
                    height: unit(66.0),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::FlexStart,
                    ..default()
                })
                .with_children(|hdr| {
                    hdr.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        height: unit(66.0),
                        ..default()
                    })
                    .with_children(|tabs| {
                        let specs = [
                            (SettingsTab::Gameplay, "Gameplay", 150.0),
                            (SettingsTab::Controls, "Controls", 136.0),
                            (SettingsTab::Graphics, "Graphics", 142.0),
                            (SettingsTab::Video, "Video", 118.0),
                            (SettingsTab::Audio, "Audio", 130.0),
                        ];
                        for (t, label, w) in specs {
                            let bg = if t == tab {
                                BG_TAB_ACTIVE
                            } else {
                                BG_TAB_INACTIVE
                            };
                            let (img, tw, th) = render_sdf_text(
                                label,
                                &fonts.bold,
                                &fonts.bold_atlas,
                                27.0,
                                [255, 255, 255],
                                false,
                                &mut images,
                            );
                            tabs.spawn((
                                Hovered::default(),
                                SettingsClick::Tab(t),
                                HoverBgTint::auto(bg),
                                HoverSfx::default(),
                                Node {
                                    width: unit(w),
                                    height: unit(66.0),
                                    align_items: AlignItems::Center,
                                    justify_content: JustifyContent::Center,
                                    ..default()
                                },
                                BackgroundColor(bg),
                            ))
                            .with_children(|b| {
                                b.spawn((
                                    Pickable::IGNORE,
                                    Node {
                                        width: unit(tw),
                                        height: unit(th),
                                        ..default()
                                    },
                                    ImageNode::new(img),
                                ));
                            });
                        }
                    });

                    // Red circular X close button top-right
                    let (x_img, xw, xh) = render_sdf_text(
                        "X",
                        &fonts.bold,
                        &fonts.bold_atlas,
                        24.0,
                        [20, 12, 12],
                        false,
                        &mut images,
                    );
                    hdr.spawn((
                        Hovered::default(),
                        SettingsClick::Close,
                        HoverBgTint::auto(BG_RED),
                        HoverSfx::default(),
                        Node {
                            width: unit(36.0),
                            height: unit(36.0),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            border_radius: BorderRadius::all(Val::Percent(50.0)),
                            ..default()
                        },
                        BackgroundColor(BG_RED),
                    ))
                    .with_children(|b| {
                        b.spawn((
                            Pickable::IGNORE,
                            Node {
                                width: unit(xw),
                                height: unit(xh),
                                ..default()
                            },
                            ImageNode::new(x_img),
                        ));
                    });
                });

                // Body: clipped rows area + scrollbar strip on right
                win.spawn(Node {
                    width: percent(100),
                    min_width: px(0.0),
                    min_height: px(0.0),
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    flex_direction: FlexDirection::Row,
                    column_gap: unit(14.0),
                    overflow: Overflow::clip(),
                    ..default()
                })
                .with_children(|body| {
                    body.spawn(Node {
                        flex_grow: 1.0,
                        flex_shrink: 1.0,
                        min_width: px(0.0),
                        min_height: px(0.0),
                        overflow: Overflow::clip(),
                        ..default()
                    })
                    .with_children(|clip| {
                        clip.spawn((
                            SettingsScrollContent,
                            Node {
                                width: percent(100),
                                flex_direction: FlexDirection::Column,
                                row_gap: unit(6.0),
                                top: unit(-scroll_px),
                                ..default()
                            },
                        ))
                        .with_children(|rows| match tab {
                            SettingsTab::Gameplay => {
                                spawn_toggle_row(
                                    rows,
                                    "Camera Shake",
                                    settings.camera_shake,
                                    SettingsClick::ToggleCamShake,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_slider_row(
                                    rows,
                                    "FOV",
                                    None,
                                    SliderKind::Fov,
                                    &settings,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_slider_row(
                                    rows,
                                    "Sensitivity",
                                    None,
                                    SliderKind::Sensitivity,
                                    &settings,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_slider_row(
                                    rows,
                                    "Input Delay",
                                    Some("(Higher value = Higher framerate, but\nmore sluggish mouse response)"),
                                    SliderKind::InputDelay,
                                    &settings,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_toggle_row(
                                    rows,
                                    "Inverted Mouse Horizontal",
                                    settings.inverted_hor,
                                    SettingsClick::ToggleInvertHor,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_toggle_row(
                                    rows,
                                    "Inverted Mouse Vertical",
                                    settings.inverted_ver,
                                    SettingsClick::ToggleInvertVer,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_toggle_row(
                                    rows,
                                    "Enable Chat Messages",
                                    settings.chat_enabled,
                                    SettingsClick::ToggleChat,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_toggle_row(
                                    rows,
                                    "Streamer Mode",
                                    settings.streamer_mode,
                                    SettingsClick::ToggleStreamer,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_reset_row(rows, &fonts, &mut images);
                            }
                            SettingsTab::Controls => {
                                for slot in [
                                    KeybindSlot::Forward,
                                    KeybindSlot::Backward,
                                    KeybindSlot::Left,
                                    KeybindSlot::Right,
                                    KeybindSlot::Jump,
                                    KeybindSlot::Sprint,
                                    KeybindSlot::Crouch,
                                ] {
                                    spawn_keybind_row(rows, slot, &settings, &fonts, &mut images);
                                }
                                spawn_toggle_row(
                                    rows,
                                    "Hold to crouch",
                                    settings.hold_crouch,
                                    SettingsClick::ToggleHoldCrouch,
                                    &fonts,
                                    &mut images,
                                );
                                for slot in [
                                    KeybindSlot::Interact,
                                    KeybindSlot::Inventory,
                                    KeybindSlot::Drop,
                                    KeybindSlot::LeftClick,
                                    KeybindSlot::RightClick,
                                ] {
                                    spawn_keybind_row(rows, slot, &settings, &fonts, &mut images);
                                }
                            }
                            SettingsTab::Graphics => {
                                spawn_scroll_row(
                                    rows,
                                    "Shadow Quality",
                                    settings.shadow_quality,
                                    &SHADOW_QUALITY_LABELS,
                                    SettingsClick::ScrollShadowQuality(-1),
                                    SettingsClick::ScrollShadowQuality(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "Shadow Resolution",
                                    settings.shadow_resolution,
                                    &SHADOW_RES_LABELS,
                                    SettingsClick::ScrollShadowRes(-1),
                                    SettingsClick::ScrollShadowRes(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "Shadow Distance",
                                    settings.shadow_distance,
                                    &SHADOW_DIST_LABELS,
                                    SettingsClick::ScrollShadowDist(-1),
                                    SettingsClick::ScrollShadowDist(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "Shadow Cascades",
                                    settings.shadow_cascades,
                                    &SHADOW_CASCADE_LABELS,
                                    SettingsClick::ScrollShadowCascades(-1),
                                    SettingsClick::ScrollShadowCascades(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "Texture Resolution",
                                    settings.texture_quality,
                                    &TEXTURE_RES_LABELS,
                                    SettingsClick::ScrollTextureRes(-1),
                                    SettingsClick::ScrollTextureRes(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "Anti Aliasing",
                                    settings.anti_aliasing,
                                    &AA_LABELS,
                                    SettingsClick::ScrollAA(-1),
                                    SettingsClick::ScrollAA(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_toggle_row(
                                    rows,
                                    "Soft Particles",
                                    settings.soft_particles,
                                    SettingsClick::ToggleSoftParticles,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "Bloom",
                                    settings.bloom,
                                    &BLOOM_LABELS,
                                    SettingsClick::ScrollBloom(-1),
                                    SettingsClick::ScrollBloom(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_toggle_row(
                                    rows,
                                    "Motion Blur",
                                    settings.motion_blur,
                                    SettingsClick::ToggleMotionBlur,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_toggle_row(
                                    rows,
                                    "Ambient Occlusion",
                                    settings.ambient_occlusion,
                                    SettingsClick::ToggleAO,
                                    &fonts,
                                    &mut images,
                                );
                            }
                            SettingsTab::Video => {
                                spawn_resolution_row(rows, &settings, &fonts, &mut images);
                                spawn_toggle_row(
                                    rows,
                                    "Fullscreen",
                                    settings.fullscreen,
                                    SettingsClick::ToggleFullscreen,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "Fullscreen Mode",
                                    settings.fullscreen_mode,
                                    &FULLSCREEN_MODE_LABELS,
                                    SettingsClick::ScrollFullscreenMode(-1),
                                    SettingsClick::ScrollFullscreenMode(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "VSync",
                                    settings.vsync,
                                    &VSYNC_LABELS,
                                    SettingsClick::ScrollVSync(-1),
                                    SettingsClick::ScrollVSync(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_slider_row(
                                    rows,
                                    "Max FPS",
                                    None,
                                    SliderKind::FpsLimit,
                                    &settings,
                                    &fonts,
                                    &mut images,
                                );
                            }
                            SettingsTab::Audio => {
                                spawn_slider_row(
                                    rows,
                                    "Master volume",
                                    None,
                                    SliderKind::Volume,
                                    &settings,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_slider_row(
                                    rows,
                                    "Music volume",
                                    None,
                                    SliderKind::Music,
                                    &settings,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_scroll_row(
                                    rows,
                                    "Microphone usage",
                                    settings.mic_setting,
                                    &MIC_SETTING_LABELS,
                                    SettingsClick::ScrollMicSetting(-1),
                                    SettingsClick::ScrollMicSetting(1),
                                    &fonts,
                                    &mut images,
                                );
                                spawn_keybind_row(
                                    rows,
                                    KeybindSlot::VoipKey,
                                    &settings,
                                    &fonts,
                                    &mut images,
                                );
                                spawn_microphone_row(rows, &fonts, &mut images);
                                spawn_toggle_row(
                                    rows,
                                    "Deafen Voice Chat",
                                    settings.deaf,
                                    SettingsClick::ToggleDeaf,
                                    &fonts,
                                    &mut images,
                                );
                            }
                        });
                    });

                    // Right scrollbar track matching Crab Game's settings pane
                    body.spawn((
                        Node {
                            width: unit(22.0),
                            height: percent(100),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.08, 0.085, 0.135, 0.7)),
                    ));
                });
            });

        // Key-capture modal overlay when rebinding a key
        if let Some(slot) = listening {
            let msg = format!("Press any key or mouse button for {}", slot.title());
            let (mi, mw, mh) = render_sdf_text(
                &msg,
                &fonts.bold,
                &fonts.bold_atlas,
                28.0,
                [255, 255, 255],
                false,
                &mut images,
            );
            let (hi, hw, hh) = render_sdf_text(
                "Press Escape to cancel",
                &fonts.bold,
                &fonts.bold_atlas,
                20.0,
                [195, 200, 220],
                false,
                &mut images,
            );
            backdrop
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100),
                        height: percent(100),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.65)),
                ))
                .with_children(|modal| {
                    modal
                        .spawn((
                            Node {
                                padding: UiRect::axes(unit(42.0), unit(32.0)),
                                flex_direction: FlexDirection::Column,
                                align_items: AlignItems::Center,
                                row_gap: unit(14.0),
                                ..default()
                            },
                            BackgroundColor(BG_WINDOW),
                        ))
                        .with_children(|box_| {
                            box_.spawn((
                                Node {
                                    width: unit(mw),
                                    height: unit(mh),
                                    ..default()
                                },
                                ImageNode::new(mi),
                            ));
                            box_.spawn((
                                Node {
                                    width: unit(hw),
                                    height: unit(hh),
                                    ..default()
                                },
                                ImageNode::new(hi),
                            ));
                        });
                });
        }
    });
}

/// The size of the words beside a name, and how far their lines are apart. The original breaks
/// them where they get wider than 18 times their size (`Text` of "Input Delay", level0 #1389).
const SMALL_LETTERS: f32 = 12.0;
const SMALL_LINE: f32 = 1.172 * SMALL_LETTERS;

fn spawn_row_frame(
    parent: &mut ChildSpawnerCommands,
    label: &str,
    sublabel: Option<&str>,
    label_color: [u8; 3],
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
    right_fn: impl FnOnce(&mut ChildSpawnerCommands, &mut Assets<Image>),
) {
    let (li, lw, lh) = render_sdf_text(
        label,
        &fonts.bold,
        &fonts.bold_atlas,
        32.0,
        label_color,
        false,
        images,
    );
    let mut small_lines = Vec::new();
    for line in sublabel.into_iter().flat_map(str::lines) {
        small_lines.push(render_sdf_text(
            line,
            &fonts.bold,
            &fonts.bold_atlas,
            SMALL_LETTERS,
            [255, 255, 255],
            false,
            images,
        ));
    }
    parent
        .spawn((
            Node {
                width: percent(100),
                height: unit(54.0),
                padding: UiRect::horizontal(unit(16.0)),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(BG_ROW),
        ))
        .with_children(|row| {
            row.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: unit(10.0),
                ..default()
            })
            .with_children(|left| {
                left.spawn((
                    Node {
                        width: unit(lw),
                        height: unit(lh),
                        ..default()
                    },
                    ImageNode::new(li),
                ));
                left.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                })
                .with_children(|lines| {
                    for (n, (image, width, height)) in small_lines.into_iter().enumerate() {
                        // The pictures of the lines are higher than the lines.
                        let overlap = if n == 0 { 0.0 } else { height - SMALL_LINE };
                        lines.spawn((
                            Node {
                                width: unit(width),
                                height: unit(height),
                                margin: UiRect::top(unit(-overlap)),
                                ..default()
                            },
                            ImageNode::new(image),
                        ));
                    }
                });
            });
            right_fn(row, images);
        });
}

fn spawn_toggle_row(
    parent: &mut ChildSpawnerCommands,
    label: &str,
    value: bool,
    click: SettingsClick,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    spawn_row_frame(
        parent,
        label,
        None,
        [255, 255, 255],
        fonts,
        images,
        |row, _| {
            row.spawn((
                Hovered::default(),
                click,
                HoverBgTint::new(
                    Color::NONE,
                    Color::srgba(1.0, 1.0, 1.0, 0.22),
                    Color::srgba(1.0, 1.0, 1.0, 0.36),
                ),
                HoverSfx::default(),
                Node {
                    width: unit(36.0),
                    height: unit(36.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border: UiRect::all(unit(3.0)),
                    border_radius: BorderRadius::all(Val::Percent(50.0)),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                BorderColor::all(Color::WHITE),
            ))
            .with_children(|ring| {
                if value {
                    ring.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: unit(18.0),
                            height: unit(18.0),
                            border_radius: BorderRadius::all(Val::Percent(50.0)),
                            ..default()
                        },
                        BackgroundColor(Color::WHITE),
                    ));
                }
            });
        },
    );
}

fn spawn_slider_row(
    parent: &mut ChildSpawnerCommands,
    label: &str,
    sublabel: Option<&str>,
    kind: SliderKind,
    settings: &GameSettings,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    let val = kind.get(settings);
    let (mn, mx) = kind.bounds();
    let frac = ((val - mn) as f32 / (mx - mn).max(1) as f32).clamp(0.0, 1.0);
    let track_w = 195.0_f32;
    let fill_w = track_w * frac;
    let thumb_x = (fill_w - 7.0).clamp(0.0, track_w - 14.0);

    spawn_row_frame(
        parent,
        label,
        sublabel,
        [255, 255, 255],
        fonts,
        images,
        |row, images| {
            let (vi, vw, vh) = render_sdf_text(
                &val.to_string(),
                &fonts.bold,
                &fonts.bold_atlas,
                26.0,
                [255, 255, 255],
                false,
                images,
            );
            row.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: unit(16.0),
                ..default()
            })
            .with_children(|right| {
                // Clickable & draggable slider track
                right
                    .spawn((
                        Hovered::default(),
                        SliderTrack { kind },
                        HoverSfx::default(),
                        Node {
                            width: unit(track_w),
                            height: unit(36.0),
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ))
                    .with_children(|track| {
                        // Dark bar background
                        track.spawn((
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                width: percent(100),
                                height: unit(10.0),
                                ..default()
                            },
                            BackgroundColor(SLIDER_TRACK),
                        ));
                        // Blue filled portion
                        track.spawn((
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                left: unit(0.0),
                                width: unit(fill_w),
                                height: unit(10.0),
                                ..default()
                            },
                            BackgroundColor(SLIDER_FILL),
                        ));
                        // Crisp white vertical thumb handle
                        track.spawn((
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                left: unit(thumb_x),
                                width: unit(14.0),
                                height: unit(34.0),
                                ..default()
                            },
                            BackgroundColor(Color::WHITE),
                        ));
                    });

                // Dark numeric readout box
                right
                    .spawn((
                        Node {
                            width: unit(90.0),
                            height: unit(38.0),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        BackgroundColor(BG_VALUE_BOX),
                    ))
                    .with_children(|v| {
                        v.spawn((
                            Node {
                                width: unit(vw),
                                height: unit(vh),
                                ..default()
                            },
                            ImageNode::new(vi),
                        ));
                    });
            });
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn spawn_scroll_row(
    parent: &mut ChildSpawnerCommands,
    label: &str,
    index: usize,
    options: &[&str],
    prev_click: SettingsClick,
    next_click: SettingsClick,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    let cur = options[index.min(options.len() - 1)];
    let has_prev = index > 0;
    let has_next = index + 1 < options.len();

    spawn_row_frame(
        parent,
        label,
        None,
        [255, 255, 255],
        fonts,
        images,
        |row, images| {
            let (vi, vw, vh) = render_sdf_text(
                cur,
                &fonts.bold,
                &fonts.bold_atlas,
                30.0,
                [255, 255, 255],
                false,
                images,
            );
            let (li, lw, lh) = render_sdf_text(
                "<",
                &fonts.bold,
                &fonts.bold_atlas,
                34.0,
                [255, 255, 255],
                false,
                images,
            );
            let (ri, rw, rh) = render_sdf_text(
                ">",
                &fonts.bold,
                &fonts.bold_atlas,
                34.0,
                [255, 255, 255],
                false,
                images,
            );
            row.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: unit(14.0),
                ..default()
            })
            .with_children(|ctrl| {
                if has_prev {
                    ctrl.spawn((
                        Hovered::default(),
                        prev_click,
                        HoverChildImageTint::scroll_arrow(),
                        HoverSfx::default(),
                        Node {
                            width: unit(34.0),
                            height: unit(40.0),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    ))
                    .with_children(|b| {
                        b.spawn((
                            Pickable::IGNORE,
                            Node {
                                width: unit(lw),
                                height: unit(lh),
                                ..default()
                            },
                            ImageNode::new(li),
                        ));
                    });
                } else {
                    ctrl.spawn(Node {
                        width: unit(34.0),
                        height: unit(40.0),
                        ..default()
                    });
                }

                ctrl.spawn(Node {
                    min_width: unit(120.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|val_box| {
                    val_box.spawn((
                        Node {
                            width: unit(vw),
                            height: unit(vh),
                            ..default()
                        },
                        ImageNode::new(vi),
                    ));
                });

                if has_next {
                    ctrl.spawn((
                        Hovered::default(),
                        next_click,
                        HoverChildImageTint::scroll_arrow(),
                        HoverSfx::default(),
                        Node {
                            width: unit(34.0),
                            height: unit(40.0),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    ))
                    .with_children(|b| {
                        b.spawn((
                            Pickable::IGNORE,
                            Node {
                                width: unit(rw),
                                height: unit(rh),
                                ..default()
                            },
                            ImageNode::new(ri),
                        ));
                    });
                } else {
                    ctrl.spawn(Node {
                        width: unit(34.0),
                        height: unit(40.0),
                        ..default()
                    });
                }
            });
        },
    );
}

fn spawn_keybind_row(
    parent: &mut ChildSpawnerCommands,
    slot: KeybindSlot,
    settings: &GameSettings,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    let key_txt = slot.get(settings).label();
    spawn_row_frame(
        parent,
        slot.title(),
        None,
        [255, 255, 255],
        fonts,
        images,
        |row, images| {
            let (ki, kw, kh) = render_sdf_text(
                &key_txt,
                &fonts.bold,
                &fonts.bold_atlas,
                28.0,
                [255, 255, 255],
                false,
                images,
            );
            row.spawn((
                Hovered::default(),
                SettingsClick::StartRebind(slot),
                HoverBgTint::auto(BG_VALUE_BOX),
                HoverSfx::default(),
                Node {
                    width: unit(260.0),
                    height: unit(38.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor(BG_VALUE_BOX),
            ))
            .with_children(|b| {
                b.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: unit(kw),
                        height: unit(kh),
                        ..default()
                    },
                    ImageNode::new(ki),
                ));
            });
        },
    );
}

/// `DisplayMic` `0x11BE0A0` shows the first microphone in the system's list, which need not be
/// the one that is used. This one is.
fn spawn_microphone_row(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    const LONGEST_NAME: usize = 40;
    let name = microphone::name().unwrap_or_else(|| "None".into());
    let name: String = name.chars().take(LONGEST_NAME).collect();
    spawn_row_frame(
        parent,
        "Input Device",
        Some("(the default one of your system)"),
        [255, 255, 255],
        fonts,
        images,
        |row, images| {
            let (image, width, height) = render_sdf_text(
                &name,
                &fonts.bold,
                &fonts.bold_atlas,
                22.0,
                [255, 255, 255],
                false,
                images,
            );
            row.spawn((
                Pickable::IGNORE,
                Node {
                    width: unit(width),
                    height: unit(height),
                    ..default()
                },
                ImageNode::new(image),
            ));
        },
    );
}

fn spawn_resolution_row(
    parent: &mut ChildSpawnerCommands,
    settings: &GameSettings,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    let res_label = settings.resolution_label();
    spawn_row_frame(
        parent,
        "Resolution",
        None,
        [255, 255, 255],
        fonts,
        images,
        |row, images| {
            let (ri, rw, rh) = render_sdf_text(
                &res_label,
                &fonts.bold,
                &fonts.bold_atlas,
                20.0,
                [255, 255, 255],
                false,
                images,
            );
            let (ai, aw, ah) = render_sdf_text(
                "Apply",
                &fonts.bold,
                &fonts.bold_atlas,
                26.0,
                [255, 255, 255],
                false,
                images,
            );
            row.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: unit(10.0),
                ..default()
            })
            .with_children(|right| {
                // Clickable resolution cycler box (cycles through RESOLUTIONS)
                right
                    .spawn((
                        Hovered::default(),
                        SettingsClick::ScrollResolution(1),
                        HoverBgTint::auto(BG_VALUE_BOX),
                        HoverSfx::default(),
                        Node {
                            width: unit(280.0),
                            height: unit(38.0),
                            padding: UiRect::horizontal(unit(14.0)),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::SpaceBetween,
                            ..default()
                        },
                        BackgroundColor(BG_VALUE_BOX),
                    ))
                    .with_children(|sel| {
                        sel.spawn((
                            Pickable::IGNORE,
                            Node {
                                width: unit(rw),
                                height: unit(rh),
                                ..default()
                            },
                            ImageNode::new(ri),
                        ));
                    });

                // Apply button
                right
                    .spawn((
                        Hovered::default(),
                        SettingsClick::ApplyResolution,
                        HoverBgTint::auto(BG_VALUE_BOX),
                        HoverSfx::default(),
                        Node {
                            width: unit(96.0),
                            height: unit(38.0),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        BackgroundColor(BG_VALUE_BOX),
                    ))
                    .with_children(|b| {
                        b.spawn((
                            Pickable::IGNORE,
                            Node {
                                width: unit(aw),
                                height: unit(ah),
                                ..default()
                            },
                            ImageNode::new(ai),
                        ));
                    });
            });
        },
    );
}

fn spawn_reset_row(
    parent: &mut ChildSpawnerCommands,
    fonts: &MenuFonts,
    images: &mut Assets<Image>,
) {
    spawn_row_frame(
        parent,
        "Reset save file",
        None,
        [230, 38, 38],
        fonts,
        images,
        |row, images| {
            let (bi, bw, bh) = render_sdf_text(
                "Reset",
                &fonts.bold,
                &fonts.bold_atlas,
                26.0,
                [255, 255, 255],
                false,
                images,
            );
            row.spawn((
                Hovered::default(),
                SettingsClick::ResetSave,
                HoverBgTint::auto(BG_RED),
                HoverSfx::default(),
                Node {
                    width: unit(148.0),
                    height: unit(36.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor(BG_RED),
            ))
            .with_children(|b| {
                b.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: unit(bw),
                        height: unit(bh),
                        ..default()
                    },
                    ImageNode::new(bi),
                ));
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{
        camera::NormalizedRenderTarget,
        ecs::system::RunSystemOnce,
        picking::{
            backend::HitData,
            events::Pointer,
            pointer::{Location, PointerId},
        },
    };
    use std::time::Duration;

    /// The settings are not all that the original keeps in its save.
    #[test]
    fn whoever_resets_the_save_file_tells_the_others() {
        let mut world = World::new();
        // The settings of this computer stay as they are.
        world.insert_resource(GameSettings {
            fov: 100,
            is_automatic: true,
            ..default()
        });
        world.insert_resource(SettingsUiState {
            open: true,
            ..default()
        });
        world.init_resource::<Messages<PointerClick>>();
        world.init_resource::<Messages<SaveReset>>();
        let button = world.spawn(SettingsClick::ResetSave).id();
        let place = Location {
            target: NormalizedRenderTarget::None {
                width: 1920,
                height: 1080,
            },
            position: Vec2::ZERO,
        };
        world.write_message(PointerClick {
            entity: button,
            pointer: Pointer::new(PointerId::Mouse, place),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: Duration::ZERO,
            count: 1,
        });
        world.run_system_once(handle_settings_clicks).unwrap();
        assert_eq!(world.resource::<GameSettings>().fov, 85);
        assert_eq!(world.resource::<Messages<SaveReset>>().len(), 1);
    }
}
