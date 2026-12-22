//! 1:1 Crab Game in-game HUD (`GameUI` from `level4`):
//! - Top-Right `PlayersLeft` (`Timer`, `Alive`, `Safe`, and Red/Green Light indicator)
//! - Bottom-Right `Status` (`85x85` circular HP gauge + `85x85` Ammo gauge)
//! - Bottom-Center `InventoryRow` (4 `110x110` hotbar slots `1..4` + pickup prompt)
//! - Center `Crosshair` (4 `4x10` ticks + hitmarker flash + `45x6` reload progress bar)
//! - Top-Center `Alerts` banner, Bottom-Left `ChatBox` (`450x230`), `DamageVignette`, & Spectator bar

use crate::game::{
    bots::GameMatchEntity,
    state::{
        ActiveModeRules, GameplayManifest, InventoryState, MatchPhase, MatchState, PlayerVitals,
        SpectatorState,
    },
};
use bevy::{picking::Pickable, prelude::*};

#[derive(Component)]
pub struct GameHudRoot;

#[derive(Component)]
pub struct HudDamageVignette;

#[derive(Component)]
pub struct HudTimerText;

#[derive(Component)]
pub struct HudAliveText;

#[derive(Component)]
pub struct HudSafeText;

#[derive(Component)]
pub struct HudLightBadge;

#[derive(Component)]
pub struct HudLightBadgeText;

#[derive(Component)]
pub struct HudHpText;

#[derive(Component)]
pub struct HudHpRing;

#[derive(Component)]
pub struct HudAmmoBox;

#[derive(Component)]
pub struct HudAmmoText;

#[derive(Component)]
pub struct HudHotbarSlot(pub usize);

#[derive(Component)]
pub struct HudHotbarLabel(pub usize);

#[derive(Component)]
pub struct HudPickupPrompt;

#[derive(Component)]
pub struct HudPickupPromptText;

#[derive(Component)]
pub struct HudCrosshairTick;

#[derive(Component)]
pub struct HudReloadBg;

#[derive(Component)]
pub struct HudReloadFill;

#[derive(Component)]
pub struct HudAlertBox;

#[derive(Component)]
pub struct HudAlertTitle;

#[derive(Component)]
pub struct HudAlertSub;

#[derive(Component)]
pub struct HudChatText;

#[derive(Component)]
pub struct HudSpectatorBar;

#[derive(Component)]
pub struct HudSpectatorText;

pub fn spawn_game_hud(commands: &mut Commands) {
    commands
        .spawn((
            GameMatchEntity,
            GameHudRoot,
            Pickable::IGNORE,
            GlobalZIndex(10),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
        ))
        .with_children(|root| {
            // 1. Full-screen DamageVignette pulse
            root.spawn((
                HudDamageVignette,
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: percent(100),
                    border: UiRect::all(px(28.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.85, 0.05, 0.05, 0.0)),
                BorderColor::all(Color::srgba(0.95, 0.08, 0.08, 0.0)),
            ));

            // 2. Center 4-tick Crosshair (4x10 ticks, 6px gap) + 45x6 ReloadProgress bar
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    top: percent(50),
                    width: px(0.0),
                    height: px(0.0),
                    ..default()
                },
            ))
            .with_children(|ch| {
                // Top, Bot, Left, Right ticks
                for (l, t, w, h) in [
                    (-2.0, -16.0, 4.0, 10.0),
                    (-2.0, 6.0, 4.0, 10.0),
                    (-16.0, -2.0, 10.0, 4.0),
                    (6.0, -2.0, 10.0, 4.0),
                ] {
                    ch.spawn((
                        HudCrosshairTick,
                        Pickable::IGNORE,
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(l),
                            top: px(t),
                            width: px(w),
                            height: px(h),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.92)),
                    ));
                }
                // ReloadProgress bar (-24px below center -> +24px in top-down UI)
                ch.spawn((
                    HudReloadBg,
                    Pickable::IGNORE,
                    Visibility::Hidden,
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(-24.0),
                        top: px(24.0),
                        width: px(48.0),
                        height: px(6.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.65)),
                ))
                .with_children(|bar| {
                    bar.spawn((
                        HudReloadFill,
                        Pickable::IGNORE,
                        Node {
                            width: percent(0),
                            height: percent(100),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.28, 0.85, 1.0)),
                    ));
                });
            });

            // 3. Top-Right `PlayersLeft` + Timer + Red/Green Light Pill
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    right: px(20.0),
                    top: px(18.0),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::FlexEnd,
                    row_gap: px(8.0),
                    ..default()
                },
            ))
            .with_children(|tr| {
                // PlayersLeft row (Timer + Alive + Safe)
                tr.spawn((
                    Pickable::IGNORE,
                    Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: px(10.0),
                        padding: UiRect::axes(px(14.0), px(10.0)),
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(px(10.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.06, 0.08, 0.12, 0.78)),
                ))
                .with_children(|row| {
                    row.spawn((
                        HudTimerText,
                        Pickable::IGNORE,
                        Text::new("02:00"),
                        TextFont::from_font_size(28.0),
                        TextColor(Color::WHITE),
                    ));
                    row.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: px(2.0),
                            height: px(28.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.2)),
                    ));
                    row.spawn((
                        HudAliveText,
                        Pickable::IGNORE,
                        Text::new("ALIVE 12"),
                        TextFont::from_font_size(20.0),
                        TextColor(Color::srgb(0.32, 0.96, 0.50)),
                    ));
                    row.spawn((
                        HudSafeText,
                        Pickable::IGNORE,
                        Text::new("SAFE 0"),
                        TextFont::from_font_size(20.0),
                        TextColor(Color::srgb(0.32, 0.86, 1.0)),
                    ));
                });

                // Red Light / Green Light Status Pill
                tr.spawn((
                    HudLightBadge,
                    Pickable::IGNORE,
                    Node {
                        padding: UiRect::axes(px(16.0), px(7.0)),
                        border_radius: BorderRadius::all(px(8.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.10, 0.70, 0.25, 0.90)),
                ))
                .with_children(|badge| {
                    badge.spawn((
                        HudLightBadgeText,
                        Pickable::IGNORE,
                        Text::new("GREEN LIGHT"),
                        TextFont::from_font_size(20.0),
                        TextColor(Color::WHITE),
                    ));
                });
            });

            // 4. Top-Center `Alerts` Banner
            root.spawn((
                HudAlertBox,
                Pickable::IGNORE,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    top: px(78.0),
                    width: px(560.0),
                    margin: UiRect::left(px(-280.0)),
                    padding: UiRect::axes(px(22.0), px(14.0)),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(4.0),
                    border_radius: BorderRadius::all(px(12.0)),
                    border: UiRect::all(px(2.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.05, 0.06, 0.09, 0.82)),
                BorderColor::all(Color::srgba(1.0, 1.0, 1.0, 0.45)),
            ))
            .with_children(|alert| {
                alert.spawn((
                    HudAlertTitle,
                    Pickable::IGNORE,
                    Text::new("GREEN LIGHT!"),
                    TextFont::from_font_size(36.0),
                    TextColor(Color::srgb(0.24, 0.96, 0.44)),
                ));
                alert.spawn((
                    HudAlertSub,
                    Pickable::IGNORE,
                    Text::new("Run to the finish line"),
                    TextFont::from_font_size(18.0),
                    TextColor(Color::srgb(0.92, 0.94, 0.98)),
                ));
            });

            // 5. Bottom-Left `ChatBox` (`450x210`, pos=(20,20))
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(20.0),
                    bottom: px(20.0),
                    width: px(440.0),
                    min_height: px(120.0),
                    padding: UiRect::all(px(12.0)),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::FlexEnd,
                    border_radius: BorderRadius::all(px(10.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.04, 0.06, 0.09, 0.62)),
            ))
            .with_children(|chat| {
                chat.spawn((
                    HudChatText,
                    Pickable::IGNORE,
                    Text::new("F5: Start/Restart Round  |  LMB: Punch/Use  |  1-4: Hotbar  |  E: Pick up  |  N: Noclip"),
                    TextFont::from_font_size(15.0),
                    TextColor(Color::srgb(0.90, 0.93, 0.98)),
                ));
            });

            // 6. Bottom-Center `InventoryRow` (4 x 96x96 slots `1..4`) + Pickup Prompt
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    bottom: px(18.0),
                    width: px(440.0),
                    margin: UiRect::left(px(-220.0)),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(10.0),
                    ..default()
                },
            ))
            .with_children(|inv_col| {
                inv_col
                    .spawn((
                        HudPickupPrompt,
                        Pickable::IGNORE,
                        Visibility::Hidden,
                        Node {
                            padding: UiRect::axes(px(14.0), px(6.0)),
                            border_radius: BorderRadius::all(px(8.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.05, 0.07, 0.11, 0.84)),
                    ))
                    .with_children(|p| {
                        p.spawn((
                            HudPickupPromptText,
                            Pickable::IGNORE,
                            Text::new("[E] Pick up Bat"),
                            TextFont::from_font_size(18.0),
                            TextColor(Color::srgb(1.0, 0.94, 0.45)),
                        ));
                    });

                inv_col
                    .spawn((
                        Pickable::IGNORE,
                        Node {
                            flex_direction: FlexDirection::Row,
                            column_gap: px(10.0),
                            ..default()
                        },
                    ))
                    .with_children(|row| {
                        for idx in 0..4usize {
                            row.spawn((
                                HudHotbarSlot(idx),
                                Pickable::IGNORE,
                                Node {
                                    width: px(96.0),
                                    height: px(96.0),
                                    padding: UiRect::all(px(6.0)),
                                    flex_direction: FlexDirection::Column,
                                    justify_content: JustifyContent::SpaceBetween,
                                    align_items: AlignItems::Center,
                                    border: UiRect::all(px(3.0)),
                                    border_radius: BorderRadius::all(px(10.0)),
                                    ..default()
                                },
                                BackgroundColor(Color::srgba(0.06, 0.08, 0.12, 0.72)),
                                BorderColor::all(Color::srgba(1.0, 1.0, 1.0, 0.25)),
                            ))
                            .with_children(|slot| {
                                slot.spawn((
                                    Pickable::IGNORE,
                                    Node {
                                        align_self: AlignSelf::FlexEnd,
                                        ..default()
                                    },
                                    Text::new(format!("{}", idx + 1)),
                                    TextFont::from_font_size(14.0),
                                    TextColor(Color::srgba(0.85, 0.90, 0.96, 0.85)),
                                ));
                                slot.spawn((
                                    HudHotbarLabel(idx),
                                    Pickable::IGNORE,
                                    Text::new(if idx == 0 { "Fists" } else { "Empty" }),
                                    TextFont::from_font_size(15.0),
                                    TextColor(Color::WHITE),
                                ));
                            });
                        }
                    });
            });

            // 7. Bottom-Right `Status` (85x85 Circular HP Ring + 85x85 Ammo Ring)
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    right: px(22.0),
                    bottom: px(20.0),
                    flex_direction: FlexDirection::Row,
                    column_gap: px(12.0),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .with_children(|br| {
                // Ammo Circle (visible only when holding ranged weapon)
                br.spawn((
                    HudAmmoBox,
                    Pickable::IGNORE,
                    Visibility::Hidden,
                    Node {
                        width: px(86.0),
                        height: px(86.0),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        border: UiRect::all(px(5.0)),
                        border_radius: BorderRadius::all(Val::Percent(50.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.06, 0.08, 0.12, 0.82)),
                    BorderColor::all(Color::srgb(0.32, 0.82, 1.0)),
                ))
                .with_children(|am| {
                    am.spawn((
                        HudAmmoText,
                        Pickable::IGNORE,
                        Text::new("12/24"),
                        TextFont::from_font_size(20.0),
                        TextColor(Color::WHITE),
                    ));
                });

                // HP Circle (`Hp (1)`, 85x85)
                br.spawn((
                    HudHpRing,
                    Pickable::IGNORE,
                    Node {
                        width: px(88.0),
                        height: px(88.0),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        border: UiRect::all(px(6.0)),
                        border_radius: BorderRadius::all(Val::Percent(50.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.06, 0.08, 0.12, 0.84)),
                    BorderColor::all(Color::srgb(0.24, 0.92, 0.44)),
                ))
                .with_children(|hp| {
                    hp.spawn((
                        HudHpText,
                        Pickable::IGNORE,
                        Text::new("100"),
                        TextFont::from_font_size(28.0),
                        TextColor(Color::WHITE),
                    ));
                    hp.spawn((
                        Pickable::IGNORE,
                        Text::new("HP"),
                        TextFont::from_font_size(12.0),
                        TextColor(Color::srgba(0.85, 0.90, 0.95, 0.8)),
                    ));
                });
            });

            // 8. Spectator Controls Bar (shown when eliminated)
            root.spawn((
                HudSpectatorBar,
                Pickable::IGNORE,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    bottom: px(128.0),
                    width: px(520.0),
                    margin: UiRect::left(px(-260.0)),
                    padding: UiRect::axes(px(18.0), px(10.0)),
                    justify_content: JustifyContent::Center,
                    border_radius: BorderRadius::all(px(10.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.08, 0.04, 0.06, 0.86)),
            ))
            .with_children(|spec| {
                spec.spawn((
                    HudSpectatorText,
                    Pickable::IGNORE,
                    Text::new("SPECTATING: Karlson  |  [LMB/RMB] Next  |  [R] Restart"),
                    TextFont::from_font_size(18.0),
                    TextColor(Color::srgb(1.0, 0.86, 0.36)),
                ));
            });
        });
}

/// Sync top-right status, damage vignette, HP/Ammo rings, and light pill from authoritative state.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_game_hud_status(
    match_state: Res<MatchState>,
    manifest: Res<GameplayManifest>,
    vitals: Res<PlayerVitals>,
    inv: Res<InventoryState>,
    mut vig_q: Query<(&mut BackgroundColor, &mut BorderColor), With<HudDamageVignette>>,
    mut timer_q: Query<
        &mut Text,
        (
            With<HudTimerText>,
            Without<HudAliveText>,
            Without<HudSafeText>,
            Without<HudLightBadgeText>,
            Without<HudHpText>,
            Without<HudAmmoText>,
        ),
    >,
    mut alive_q: Query<
        &mut Text,
        (
            With<HudAliveText>,
            Without<HudTimerText>,
            Without<HudSafeText>,
            Without<HudLightBadgeText>,
            Without<HudHpText>,
            Without<HudAmmoText>,
        ),
    >,
    mut safe_q: Query<
        &mut Text,
        (
            With<HudSafeText>,
            Without<HudTimerText>,
            Without<HudAliveText>,
            Without<HudLightBadgeText>,
            Without<HudHpText>,
            Without<HudAmmoText>,
        ),
    >,
    mut badge_q: Query<
        (&mut BackgroundColor, &mut Visibility),
        (
            With<HudLightBadge>,
            Without<HudDamageVignette>,
            Without<HudAmmoBox>,
        ),
    >,
    mut badge_txt_q: Query<
        &mut Text,
        (
            With<HudLightBadgeText>,
            Without<HudTimerText>,
            Without<HudAliveText>,
            Without<HudSafeText>,
            Without<HudHpText>,
            Without<HudAmmoText>,
        ),
    >,
    mut hp_txt_q: Query<
        &mut Text,
        (
            With<HudHpText>,
            Without<HudTimerText>,
            Without<HudAliveText>,
            Without<HudSafeText>,
            Without<HudLightBadgeText>,
            Without<HudAmmoText>,
        ),
    >,
    mut hp_ring_q: Query<&mut BorderColor, (With<HudHpRing>, Without<HudDamageVignette>)>,
    mut ammo_box_q: Query<&mut Visibility, (With<HudAmmoBox>, Without<HudLightBadge>)>,
    mut ammo_txt_q: Query<
        &mut Text,
        (
            With<HudAmmoText>,
            Without<HudTimerText>,
            Without<HudAliveText>,
            Without<HudSafeText>,
            Without<HudLightBadgeText>,
            Without<HudHpText>,
        ),
    >,
) {
    if !match_state.is_active() {
        return;
    }

    // 1. Damage vignette
    if let Ok((mut bg, mut border)) = vig_q.single_mut() {
        let a = vitals.damage_flash.clamp(0.0, 1.0);
        *bg = BackgroundColor(Color::srgba(0.85, 0.04, 0.04, a * 0.28));
        *border = BorderColor::all(Color::srgba(0.95, 0.06, 0.06, a * 0.72));
    }

    // 2. Timer, Alive, Safe
    let secs = match_state.time_remaining().ceil() as u32;
    if let Ok(mut t) = timer_q.single_mut() {
        t.0 = format!("{:02}:{:02}", secs / 60, secs % 60);
    }
    if let Ok(mut t) = alive_q.single_mut() {
        t.0 = format!(
            "ALIVE {}/{}",
            match_state.alive_count, match_state.total_count
        );
    }
    if let Ok(mut t) = safe_q.single_mut() {
        if matches!(match_state.rules, ActiveModeRules::RedLightGreenLight(_)) {
            t.0 = format!("SAFE {}", match_state.safe_count);
        } else {
            t.0 = format!("KILLS {}", vitals.kills);
        }
    }

    // 3. Red Light / Green Light / Brawl pill
    if let Ok((mut bg, mut vis)) = badge_q.single_mut() {
        *vis = Visibility::Visible;
        if let Ok(mut bt) = badge_txt_q.single_mut() {
            match &match_state.rules {
                ActiveModeRules::RedLightGreenLight(rl) => {
                    if matches!(match_state.phase, MatchPhase::Freeze { .. }) {
                        bt.0 = "GET READY".into();
                        *bg = BackgroundColor(Color::srgba(0.86, 0.64, 0.10, 0.92));
                    } else if rl.is_red_visual() {
                        bt.0 = "RED LIGHT - STOP!".into();
                        *bg = BackgroundColor(Color::srgba(0.88, 0.14, 0.14, 0.95));
                    } else {
                        bt.0 = "GREEN LIGHT - GO!".into();
                        *bg = BackgroundColor(Color::srgba(0.10, 0.72, 0.26, 0.92));
                    }
                }
                ActiveModeRules::Brawl => {
                    bt.0 = "ARENA BRAWL".into();
                    *bg = BackgroundColor(Color::srgba(0.18, 0.44, 0.92, 0.90));
                }
                ActiveModeRules::FreeRoam => {
                    *vis = Visibility::Hidden;
                }
            }
        }
    }

    // 4. HP & Ammo circles
    if let Ok(mut hp_t) = hp_txt_q.single_mut() {
        hp_t.0 = format!("{}", vitals.hp.ceil() as i32);
    }
    if let Ok(mut ring) = hp_ring_q.single_mut() {
        let ratio = (vitals.hp / vitals.max_hp).clamp(0.0, 1.0);
        *ring = BorderColor::all(if ratio > 0.55 {
            Color::srgb(0.24, 0.92, 0.44)
        } else if ratio > 0.25 {
            Color::srgb(0.98, 0.76, 0.16)
        } else {
            Color::srgb(0.96, 0.20, 0.20)
        });
    }
    if let Ok(mut av) = ammo_box_q.single_mut() {
        let ranged = inv.active_slot().and_then(|slot| {
            manifest
                .weapon_by_id(&slot.weapon_id)
                .filter(|w| w.kind == "ranged")
                .map(|_| (slot.ammo, slot.reserve))
        });
        if let Some((mag, res)) = ranged {
            *av = Visibility::Visible;
            if let Ok(mut at) = ammo_txt_q.single_mut() {
                at.0 = format!("{}/{}", mag, res);
            }
        } else {
            *av = Visibility::Hidden;
        }
    }
}

/// Sync 4-slot hotbar, pickup prompt, crosshair hitmarker tint, and reload progress bar.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_game_hud_hotbar(
    match_state: Res<MatchState>,
    vitals: Res<PlayerVitals>,
    inv: Res<InventoryState>,
    mut slot_q: Query<
        (&HudHotbarSlot, &mut BorderColor, &mut BackgroundColor),
        Without<HudCrosshairTick>,
    >,
    mut slot_lbl_q: Query<(&HudHotbarLabel, &mut Text), Without<HudPickupPromptText>>,
    mut pickup_vis_q: Query<&mut Visibility, (With<HudPickupPrompt>, Without<HudReloadBg>)>,
    mut pickup_txt_q: Query<&mut Text, (With<HudPickupPromptText>, Without<HudHotbarLabel>)>,
    mut ch_q: Query<&mut BackgroundColor, (With<HudCrosshairTick>, Without<HudHotbarSlot>)>,
    mut reload_bg_q: Query<&mut Visibility, (With<HudReloadBg>, Without<HudPickupPrompt>)>,
    mut reload_fill_q: Query<&mut Node, With<HudReloadFill>>,
) {
    if !match_state.is_active() {
        return;
    }

    for (slot_id, mut border, mut bg) in &mut slot_q {
        let sel = slot_id.0 == inv.selected;
        *border = BorderColor::all(if sel {
            Color::srgb(1.0, 0.94, 0.36)
        } else {
            Color::srgba(1.0, 1.0, 1.0, 0.24)
        });
        *bg = BackgroundColor(if sel {
            Color::srgba(0.14, 0.22, 0.34, 0.88)
        } else {
            Color::srgba(0.06, 0.08, 0.12, 0.70)
        });
    }
    for (lbl_id, mut text) in &mut slot_lbl_q {
        text.0 = match &inv.slots[lbl_id.0] {
            Some(item) => item.name.clone(),
            None => {
                if lbl_id.0 == inv.selected {
                    "Fists".into()
                } else {
                    "-".into()
                }
            }
        };
    }
    if let Ok(mut pv) = pickup_vis_q.single_mut() {
        if let Some(label) = &inv.nearby_pickup_label {
            *pv = Visibility::Visible;
            if let Ok(mut pt) = pickup_txt_q.single_mut() {
                pt.0 = label.clone();
            }
        } else {
            *pv = Visibility::Hidden;
        }
    }

    let ch_col = if vitals.hitmarker_flash > 0.05 {
        Color::srgb(1.0, 0.22, 0.22)
    } else {
        Color::srgba(1.0, 1.0, 1.0, 0.92)
    };
    for mut bg in &mut ch_q {
        *bg = BackgroundColor(ch_col);
    }
    if let Ok(mut rv) = reload_bg_q.single_mut() {
        if inv.reload_timer > 0.0 && inv.reload_duration > 0.0 {
            *rv = Visibility::Visible;
            let pct = ((1.0 - inv.reload_timer / inv.reload_duration) * 100.0).clamp(0.0, 100.0);
            if let Ok(mut node) = reload_fill_q.single_mut() {
                node.width = percent(pct);
            }
        } else {
            *rv = Visibility::Hidden;
        }
    }
}

/// Sync top-center alert banner, bottom-left chat feed, and spectator controls bar.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_game_hud_alerts_and_spectator(
    match_state: Res<MatchState>,
    vitals: Res<PlayerVitals>,
    spectator: Res<SpectatorState>,
    mut alert_box_q: Query<
        (&mut Visibility, &mut BorderColor),
        (With<HudAlertBox>, Without<HudSpectatorBar>),
    >,
    mut alert_title_q: Query<
        (&mut Text, &mut TextColor),
        (
            With<HudAlertTitle>,
            Without<HudAlertSub>,
            Without<HudChatText>,
            Without<HudSpectatorText>,
        ),
    >,
    mut alert_sub_q: Query<
        &mut Text,
        (
            With<HudAlertSub>,
            Without<HudAlertTitle>,
            Without<HudChatText>,
            Without<HudSpectatorText>,
        ),
    >,
    mut chat_q: Query<
        &mut Text,
        (
            With<HudChatText>,
            Without<HudAlertTitle>,
            Without<HudAlertSub>,
            Without<HudSpectatorText>,
        ),
    >,
    mut spec_vis_q: Query<&mut Visibility, (With<HudSpectatorBar>, Without<HudAlertBox>)>,
    mut spec_txt_q: Query<
        &mut Text,
        (
            With<HudSpectatorText>,
            Without<HudAlertTitle>,
            Without<HudAlertSub>,
            Without<HudChatText>,
        ),
    >,
) {
    if !match_state.is_active() {
        return;
    }

    if let Ok((mut avis, mut aborder)) = alert_box_q.single_mut() {
        if let Some(al) = &match_state.alert {
            *avis = Visibility::Visible;
            *aborder = BorderColor::all(Color::srgba(al.color[0], al.color[1], al.color[2], 0.85));
            if let Ok((mut tt, mut tc)) = alert_title_q.single_mut() {
                tt.0 = al.title.clone();
                tc.0 = Color::srgb(al.color[0], al.color[1], al.color[2]);
            }
            if let Ok(mut ts) = alert_sub_q.single_mut() {
                ts.0 = al.subtitle.clone();
            }
        } else {
            *avis = Visibility::Hidden;
        }
    }

    if let Ok(mut ct) = chat_q.single_mut() {
        if match_state.chat_log.is_empty() {
            ct.0 = "F5: Restart Round  |  LMB: Punch/Use  |  E: Pick up  |  1-4: Hotbar".into();
        } else {
            ct.0 = match_state
                .chat_log
                .iter()
                .map(|e| e.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
        }
    }

    if let Ok(mut sv) = spec_vis_q.single_mut() {
        if !vitals.alive && spectator.active {
            *sv = Visibility::Visible;
            if let Ok(mut st) = spec_txt_q.single_mut() {
                st.0 = format!(
                    "SPECTATING: {}  |  [LMB/RMB] Cycle Player  |  [R] Restart Round",
                    spectator.target_name
                );
            }
        } else {
            *sv = Visibility::Hidden;
        }
    }
}
