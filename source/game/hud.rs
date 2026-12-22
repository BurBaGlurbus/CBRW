//! 1:1 Crab Game in-game HUD (`GameUI` extracted from `level4` & verified against real Steam `ref_08.jpg`):
//! - Top-Center `InventoryRow` (4 x `104x104` slots `1..4` with real Steam weapon icons; selected slot `rgba(0,0,0,0.48)`)
//! - Top-Right `PlayersLeft` (minimal white `Timer` + Steam `Jeff_icon.png` with alive count underneath)
//! - Bottom-Right `Status` (`85x85` `HollowCircle.png` neon-green HP ring with centered `100` + `85x85` Ammo ring)
//! - Center `Crosshair` (4 x `4x10` white ticks, 6px gap + `45x6` reload bar)
//! - Left-Side `IntroUI` card during Freeze countdown (map name, mode, cyan divider, rules, blue Continue button)
//! - Auto-fading Bottom-Left `ChatBox` (`450x210`), `DamageVignette`, subtle round-end alerts, and Spectator bar

use crate::game::{
    bots::GameMatchEntity,
    state::{
        ActiveModeRules, GameplayManifest, GameplayVisualAssets, InventoryState, MatchPhase,
        MatchState, PlayerVitals, SpectatorState,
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
pub struct HudHpText;

#[derive(Component)]
pub struct HudHpRingImg;

#[derive(Component)]
pub struct HudAmmoBox;

#[derive(Component)]
pub struct HudAmmoMagText;

#[derive(Component)]
pub struct HudAmmoReserveText;

#[derive(Component)]
pub struct HudHotbarSlot(pub usize);

#[derive(Component)]
pub struct HudHotbarIcon(pub usize);

#[derive(Component)]
pub struct HudHotbarNum(pub usize);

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
pub struct HudIntroCard;

#[derive(Component)]
pub struct HudIntroMapTitle;

#[derive(Component)]
pub struct HudIntroModeSub;

#[derive(Component)]
pub struct HudIntroDesc;

#[derive(Component)]
pub struct HudAlertBox;

#[derive(Component)]
pub struct HudAlertTitle;

#[derive(Component)]
pub struct HudAlertSub;

#[derive(Component)]
pub struct HudChatBox;

#[derive(Component)]
pub struct HudChatText;

#[derive(Component)]
pub struct HudSpectatorBar;

#[derive(Component)]
pub struct HudSpectatorText;

#[derive(Component)]
pub struct HudModeStatusPill;

#[derive(Component)]
pub struct HudModeStatusText;

pub fn spawn_game_hud(commands: &mut Commands, visuals: &GameplayVisualAssets) {
    let jeff_h = visuals.jeff_icon.clone();
    let hollow_h = visuals.hollow_circle.clone();
    let solid_h = visuals.solid_circle.clone();
    let vignette_h = visuals.vignette.clone();
    let left_vignette_h = visuals.left_vignette.clone();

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
            // 1. Exact 1:1 `GameUI/Vignettes/DamageVignette` (`level4#144`, `sa0#307` `vignette.png`,
            //    Unity Image m_Color = rgba(0.453, 0.0, 0.0, alpha); zero alpha at full HP).
            if let Some(vh) = vignette_h.clone() {
                root.spawn((
                    HudDamageVignette,
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100),
                        height: percent(100),
                        ..default()
                    },
                    ImageNode::new(vh).with_color(Color::srgba(0.453, 0.0, 0.0, 0.0)),
                ));
            } else {
                root.spawn((
                    HudDamageVignette,
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100),
                        height: percent(100),
                        ..default()
                    },
                    ImageNode::default().with_color(Color::srgba(0.453, 0.0, 0.0, 0.0)),
                ));
            }

            // 2. Center 4-tick Crosshair (4x10 ticks, 6px gap) + 45x6 ReloadProgress bar (`GameUI/Crosshair`)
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
                        BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.95)),
                    ));
                }
                ch.spawn((
                    HudReloadBg,
                    Pickable::IGNORE,
                    Visibility::Hidden,
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(-23.0),
                        top: px(24.0),
                        width: px(46.0),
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
                        BackgroundColor(Color::WHITE),
                    ));
                });
            });

            // 3. Top-Center 4-slot `InventoryRow` (`a=(0.50,1.00) pos=(0,-20) sz=(550,120)` matching `ref_08.jpg`!)
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    top: px(16.0),
                    width: px(452.0),
                    margin: UiRect::left(px(-226.0)),
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::Center,
                    column_gap: px(8.0),
                    ..default()
                },
            ))
            .with_children(|row| {
                for idx in 0..4usize {
                    row.spawn((
                        HudHotbarSlot(idx),
                        Pickable::IGNORE,
                        Node {
                            width: px(104.0),
                            height: px(104.0),
                            position_type: PositionType::Relative,
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.0)),
                    ))
                    .with_children(|slot| {
                        // Top-right slot number (`1..4`, matching `GameUI/Inventory (1)/InventoryRow/InventoryItemUI/Nr`)
                        slot.spawn((
                            HudHotbarNum(idx),
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                right: px(8.0),
                                top: px(5.0),
                                ..default()
                            },
                            Text::new(format!("{}", idx + 1)),
                            TextFont::from_font_size(18.0),
                            TextColor(Color::srgba(1.0, 1.0, 1.0, 0.72)),
                        ));
                        // Real Steam weapon icon (`Bat_Icon.png`, `StickIcon.png`, `Knife_Icon.png`, `Pistol_Icon.png`)
                        slot.spawn((
                            HudHotbarIcon(idx),
                            Pickable::IGNORE,
                            Visibility::Hidden,
                            Node {
                                width: px(82.0),
                                height: px(82.0),
                                ..default()
                            },
                            ImageNode::default(),
                        ));
                    });
                }
            });

            // 4. Top-Right minimal `PlayersLeft` (`Timer` + `Jeff_icon.png` + alive count, matching `ref_08.jpg`!)
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    right: px(22.0),
                    top: px(14.0),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(14.0),
                    ..default()
                },
            ))
            .with_children(|tr| {
                tr.spawn((
                    HudTimerText,
                    Pickable::IGNORE,
                    Text::new("02:00"),
                    TextFont::from_font_size(28.0),
                    TextColor(Color::WHITE),
                ));

                // `PlayersLeft/Good`: Steam `Jeff_icon.png` (`50x50`) with alive count centered right at its bottom!
                tr.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: px(52.0),
                        height: px(56.0),
                        position_type: PositionType::Relative,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::FlexStart,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
                .with_children(|good| {
                    if let Some(h) = jeff_h.clone() {
                        good.spawn((
                            Pickable::IGNORE,
                            Node {
                                width: px(46.0),
                                height: px(46.0),
                                ..default()
                            },
                            ImageNode::new(h),
                        ));
                    }
                    good.spawn((
                        HudAliveText,
                        Pickable::IGNORE,
                        Node {
                            position_type: PositionType::Absolute,
                            bottom: px(-2.0),
                            ..default()
                        },
                        Text::new("12"),
                        TextFont::from_font_size(22.0),
                        TextColor(Color::WHITE),
                    ));
                });
            });

            // 5. Exact 1:1 `GameUI/IntroUI/IntroUI` during Freeze countdown (`level4#192/#193`):
            //    `LeftVignette` (`GradientLeftLong.png`, alpha 0.769) + `Vignette` (`vignette.png`, alpha 0.149)
            //    behind the left-side rules card.
            root.spawn((
                HudIntroCard,
                Pickable::IGNORE,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: percent(100),
                    ..default()
                },
            ))
            .with_children(|intro| {
                if let Some(lvh) = left_vignette_h {
                    intro.spawn((
                        Pickable::IGNORE,
                        Node {
                            position_type: PositionType::Absolute,
                            width: percent(100),
                            height: percent(100),
                            ..default()
                        },
                        ImageNode::new(lvh).with_color(Color::srgba(0.0, 0.0, 0.0, 0.769)),
                    ));
                }
                if let Some(vh) = vignette_h {
                    intro.spawn((
                        Pickable::IGNORE,
                        Node {
                            position_type: PositionType::Absolute,
                            width: percent(100),
                            height: percent(100),
                            ..default()
                        },
                        ImageNode::new(vh).with_color(Color::srgba(0.0, 0.0, 0.0, 0.149)),
                    ));
                }
                intro
                    .spawn((
                        Pickable::IGNORE,
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(48.0),
                            top: px(56.0),
                            width: px(420.0),
                            min_height: px(440.0),
                            padding: UiRect::axes(px(34.0), px(38.0)),
                            flex_direction: FlexDirection::Column,
                            row_gap: px(12.0),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.54)),
                    ))
                    .with_children(|card| {
                        card.spawn((
                            HudIntroMapTitle,
                            Pickable::IGNORE,
                            Text::new("Plains"),
                            TextFont::from_font_size(34.0),
                            TextColor(Color::WHITE),
                        ));
                        card.spawn((
                            HudIntroModeSub,
                            Pickable::IGNORE,
                            Text::new("Red Light Green Light"),
                            TextFont::from_font_size(20.0),
                            TextColor(Color::srgba(0.92, 0.94, 0.98, 0.90)),
                        ));
                        // Iconic cyan-blue divider line (`GameUI/IntroUI/IntroUI/Meta/Overlay/Line`)
                        card.spawn((
                            Pickable::IGNORE,
                            Node {
                                width: percent(100),
                                height: px(3.0),
                                margin: UiRect::vertical(px(4.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.22, 0.72, 1.0)),
                        ));
                        card.spawn((
                            HudIntroDesc,
                            Pickable::IGNORE,
                            Node {
                                margin: UiRect::top(px(6.0)),
                                ..default()
                            },
                            Text::new(""),
                            TextFont::from_font_size(18.0),
                            TextColor(Color::srgb(0.95, 0.96, 0.98)),
                        ));
                        // Blue `Continue` visual badge at bottom (`UiButtonKids`)
                        card.spawn((
                            Pickable::IGNORE,
                            Node {
                                margin: UiRect::top(px(28.0)),
                                align_self: AlignSelf::Center,
                                padding: UiRect::axes(px(24.0), px(8.0)),
                                border_radius: BorderRadius::all(px(3.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.14, 0.44, 0.95)),
                        ))
                        .with_children(|btn| {
                            btn.spawn((
                                Pickable::IGNORE,
                                Text::new("Starting Soon..."),
                                TextFont::from_font_size(18.0),
                                TextColor(Color::WHITE),
                            ));
                        });
                    });
            });

            // 6. Mode-specific status pill (Bomb Tag timer / Lava level / Lights Out — hidden on RLGL!)
            root.spawn((
                HudModeStatusPill,
                Pickable::IGNORE,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    top: px(128.0),
                    width: px(420.0),
                    margin: UiRect::left(px(-210.0)),
                    padding: UiRect::axes(px(16.0), px(7.0)),
                    justify_content: JustifyContent::Center,
                    border_radius: BorderRadius::all(px(5.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.08, 0.08, 0.12, 0.72)),
            ))
            .with_children(|pill| {
                pill.spawn((
                    HudModeStatusText,
                    Pickable::IGNORE,
                    Text::new(""),
                    TextFont::from_font_size(17.0),
                    TextColor(Color::WHITE),
                ));
            });

            // 7. Subtle Event Alert Banner (used only for SAFE! / ELIMINATED! / ROUND WON!)
            root.spawn((
                HudAlertBox,
                Pickable::IGNORE,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    top: px(140.0),
                    width: px(460.0),
                    margin: UiRect::left(px(-230.0)),
                    padding: UiRect::axes(px(20.0), px(12.0)),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(4.0),
                    border_radius: BorderRadius::all(px(6.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.62)),
            ))
            .with_children(|alert| {
                alert.spawn((
                    HudAlertTitle,
                    Pickable::IGNORE,
                    Text::new(""),
                    TextFont::from_font_size(32.0),
                    TextColor(Color::WHITE),
                ));
                alert.spawn((
                    HudAlertSub,
                    Pickable::IGNORE,
                    Text::new(""),
                    TextFont::from_font_size(17.0),
                    TextColor(Color::srgb(0.92, 0.94, 0.98)),
                ));
            });

            // 7. Bottom-Left auto-hiding `ChatBox` (`450x230` at `(20,20)`, `rgba(0,0,0,0.50)`)
            root.spawn((
                HudChatBox,
                Pickable::IGNORE,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(20.0),
                    bottom: px(20.0),
                    width: px(440.0),
                    padding: UiRect::all(px(12.0)),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::FlexEnd,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
            ))
            .with_children(|chat| {
                chat.spawn((
                    HudChatText,
                    Pickable::IGNORE,
                    Text::new(""),
                    TextFont::from_font_size(16.0),
                    TextColor(Color::WHITE),
                ));
            });

            // 8. Center-bottom Pickup Prompt (`[E] Pick up Bat`)
            root.spawn((
                HudPickupPrompt,
                Pickable::IGNORE,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    bottom: px(120.0),
                    width: px(260.0),
                    margin: UiRect::left(px(-130.0)),
                    padding: UiRect::axes(px(14.0), px(7.0)),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.62)),
            ))
            .with_children(|p| {
                p.spawn((
                    HudPickupPromptText,
                    Pickable::IGNORE,
                    Text::new("[E] Pick up"),
                    TextFont::from_font_size(18.0),
                    TextColor(Color::WHITE),
                ));
            });

            // 9. Bottom-Right `Status/BottomRight/Tab0`: `Ammo (1)` (85x85) + `Hp (1)` (85x85 `HollowCircle.png`!)
            root.spawn((
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    right: px(22.0),
                    bottom: px(18.0),
                    flex_direction: FlexDirection::Row,
                    column_gap: px(14.0),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .with_children(|br| {
                // Ammo Circle (`Ammo (1)`, visible only when holding ranged weapon)
                br.spawn((
                    HudAmmoBox,
                    Pickable::IGNORE,
                    Visibility::Hidden,
                    Node {
                        width: px(85.0),
                        height: px(85.0),
                        position_type: PositionType::Relative,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
                .with_children(|am| {
                    if let Some(h) = solid_h.clone() {
                        am.spawn((
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                width: px(78.0),
                                height: px(78.0),
                                ..default()
                            },
                            ImageNode::new(h).with_color(Color::srgba(0.0, 0.0, 0.0, 0.52)),
                        ));
                    }
                    if let Some(h) = hollow_h.clone() {
                        am.spawn((
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                width: px(85.0),
                                height: px(85.0),
                                ..default()
                            },
                            ImageNode::new(h).with_color(Color::srgb(0.73, 0.73, 0.73)),
                        ));
                    }
                    am.spawn((
                        HudAmmoMagText,
                        Pickable::IGNORE,
                        Text::new("12"),
                        TextFont::from_font_size(24.0),
                        TextColor(Color::WHITE),
                    ));
                    am.spawn((
                        Pickable::IGNORE,
                        Node {
                            width: px(46.0),
                            height: px(1.5),
                            margin: UiRect::vertical(px(2.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.8)),
                    ));
                    am.spawn((
                        HudAmmoReserveText,
                        Pickable::IGNORE,
                        Text::new("24"),
                        TextFont::from_font_size(16.0),
                        TextColor(Color::srgba(0.88, 0.90, 0.94, 0.92)),
                    ));
                });

                // HP Circle (`Hp (1)`: 85x85 `HollowCircle.png` tinted `(0.25, 1.0, 0.0)` + `100` ONLY, matching `ref_08.jpg`!)
                br.spawn((
                    Pickable::IGNORE,
                    Node {
                        width: px(85.0),
                        height: px(85.0),
                        position_type: PositionType::Relative,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ))
                .with_children(|hp| {
                    if let Some(h) = solid_h {
                        hp.spawn((
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                width: px(78.0),
                                height: px(78.0),
                                ..default()
                            },
                            ImageNode::new(h).with_color(Color::srgba(0.32, 0.24, 0.24, 0.56)),
                        ));
                    }
                    if let Some(h) = hollow_h {
                        hp.spawn((
                            HudHpRingImg,
                            Pickable::IGNORE,
                            Node {
                                position_type: PositionType::Absolute,
                                width: px(85.0),
                                height: px(85.0),
                                ..default()
                            },
                            ImageNode::new(h).with_color(Color::srgb(0.25, 1.0, 0.0)),
                        ));
                    }
                    hp.spawn((
                        HudHpText,
                        Pickable::IGNORE,
                        Text::new("100"),
                        TextFont::from_font_size(28.0),
                        TextColor(Color::WHITE),
                    ));
                });
            });

            // 10. Spectator Controls Bar (shown when eliminated)
            root.spawn((
                HudSpectatorBar,
                Pickable::IGNORE,
                Visibility::Hidden,
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50),
                    bottom: px(28.0),
                    width: px(500.0),
                    margin: UiRect::left(px(-250.0)),
                    padding: UiRect::axes(px(18.0), px(10.0)),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.68)),
            ))
            .with_children(|spec| {
                spec.spawn((
                    HudSpectatorText,
                    Pickable::IGNORE,
                    Text::new("SPECTATING: Karlson  |  [LMB/RMB] Cycle  |  [R] Restart"),
                    TextFont::from_font_size(17.0),
                    TextColor(Color::WHITE),
                ));
            });
        });
}

/// Sync top-right timer/alive, damage vignette, and bottom-right HP & Ammo rings.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_game_hud_status(
    match_state: Res<MatchState>,
    manifest: Res<GameplayManifest>,
    vitals: Res<PlayerVitals>,
    inv: Res<InventoryState>,
    mut vig_q: Query<&mut ImageNode, (With<HudDamageVignette>, Without<HudHpRingImg>)>,
    mut timer_q: Query<
        &mut Text,
        (
            With<HudTimerText>,
            Without<HudAliveText>,
            Without<HudHpText>,
            Without<HudAmmoMagText>,
            Without<HudAmmoReserveText>,
        ),
    >,
    mut alive_q: Query<
        &mut Text,
        (
            With<HudAliveText>,
            Without<HudTimerText>,
            Without<HudHpText>,
            Without<HudAmmoMagText>,
            Without<HudAmmoReserveText>,
        ),
    >,
    mut hp_txt_q: Query<
        &mut Text,
        (
            With<HudHpText>,
            Without<HudTimerText>,
            Without<HudAliveText>,
            Without<HudAmmoMagText>,
            Without<HudAmmoReserveText>,
        ),
    >,
    mut hp_ring_q: Query<&mut ImageNode, With<HudHpRingImg>>,
    mut ammo_box_q: Query<&mut Visibility, With<HudAmmoBox>>,
    mut ammo_mag_q: Query<
        &mut Text,
        (
            With<HudAmmoMagText>,
            Without<HudTimerText>,
            Without<HudAliveText>,
            Without<HudHpText>,
            Without<HudAmmoReserveText>,
        ),
    >,
    mut ammo_res_q: Query<
        &mut Text,
        (
            With<HudAmmoReserveText>,
            Without<HudTimerText>,
            Without<HudAliveText>,
            Without<HudHpText>,
            Without<HudAmmoMagText>,
        ),
    >,
) {
    if !match_state.is_active() {
        return;
    }

    if let Ok(mut img) = vig_q.single_mut() {
        let hp_ratio = (vitals.hp / vitals.max_hp).clamp(0.0, 1.0);
        let low_hp = ((0.35 - hp_ratio) / 0.35).clamp(0.0, 1.0) * 0.45;
        let hit_flash = vitals.damage_flash.clamp(0.0, 1.0) * 0.85;
        let alpha = hit_flash.max(low_hp).clamp(0.0, 0.90);
        img.color = Color::srgba(0.453, 0.0, 0.0, alpha);
    }

    let secs = match_state.time_remaining().ceil() as u32;
    if let Ok(mut t) = timer_q.single_mut() {
        if matches!(match_state.phase, MatchPhase::Freeze { .. }) {
            t.0 = format!("{}", secs);
        } else {
            t.0 = format!("{:02}:{:02}", secs / 60, secs % 60);
        }
    }
    if let Ok(mut t) = alive_q.single_mut() {
        t.0 = format!("{}", match_state.alive_count);
    }

    if let Ok(mut hp_t) = hp_txt_q.single_mut() {
        hp_t.0 = format!("{}", vitals.hp.ceil() as i32);
    }
    if let Ok(mut img) = hp_ring_q.single_mut() {
        let ratio = (vitals.hp / vitals.max_hp).clamp(0.0, 1.0);
        img.color = if ratio > 0.55 {
            Color::srgb(0.25, 1.0, 0.0)
        } else if ratio > 0.25 {
            Color::srgb(1.0, 0.78, 0.05)
        } else {
            Color::srgb(0.96, 0.16, 0.16)
        };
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
            if let Ok(mut mt) = ammo_mag_q.single_mut() {
                mt.0 = format!("{}", mag);
            }
            if let Ok(mut rt) = ammo_res_q.single_mut() {
                rt.0 = format!("{}", res);
            }
        } else {
            *av = Visibility::Hidden;
        }
    }
}

/// Sync top-center 4-slot hotbar (real Steam weapon icons), pickup prompt, crosshair, and reload bar.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_game_hud_hotbar(
    match_state: Res<MatchState>,
    visuals: Res<GameplayVisualAssets>,
    vitals: Res<PlayerVitals>,
    inv: Res<InventoryState>,
    mut slot_q: Query<(&HudHotbarSlot, &mut BackgroundColor), Without<HudCrosshairTick>>,
    mut num_q: Query<(&HudHotbarNum, &mut TextColor)>,
    mut icon_q: Query<
        (&HudHotbarIcon, &mut Visibility, &mut ImageNode),
        (Without<HudPickupPrompt>, Without<HudReloadBg>),
    >,
    mut pickup_vis_q: Query<
        &mut Visibility,
        (
            With<HudPickupPrompt>,
            Without<HudReloadBg>,
            Without<HudHotbarIcon>,
        ),
    >,
    mut pickup_txt_q: Query<&mut Text, With<HudPickupPromptText>>,
    mut ch_q: Query<&mut BackgroundColor, (With<HudCrosshairTick>, Without<HudHotbarSlot>)>,
    mut reload_bg_q: Query<
        &mut Visibility,
        (
            With<HudReloadBg>,
            Without<HudPickupPrompt>,
            Without<HudHotbarIcon>,
        ),
    >,
    mut reload_fill_q: Query<&mut Node, With<HudReloadFill>>,
) {
    if !match_state.is_active() {
        return;
    }

    // Selected slot gets Steam's exact translucent black box `rgba(0,0,0,0.48)`, unselected is transparent!
    for (slot_id, mut bg) in &mut slot_q {
        let sel = slot_id.0 == inv.selected;
        *bg = BackgroundColor(if sel {
            Color::srgba(0.0, 0.0, 0.0, 0.48)
        } else {
            Color::srgba(0.0, 0.0, 0.0, 0.0)
        });
    }
    for (num_id, mut tc) in &mut num_q {
        let sel = num_id.0 == inv.selected;
        tc.0 = if sel {
            Color::srgba(1.0, 1.0, 1.0, 0.96)
        } else {
            Color::srgba(1.0, 1.0, 1.0, 0.56)
        };
    }
    for (icon_id, mut vis, mut img) in &mut icon_q {
        if let Some(item) = &inv.slots[icon_id.0] {
            if let Some(h) = visuals.weapon_icons.get(&item.weapon_id) {
                img.image = h.clone();
                *vis = Visibility::Visible;
            } else {
                *vis = Visibility::Hidden;
            }
        } else {
            *vis = Visibility::Hidden;
        }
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
        Color::srgba(1.0, 1.0, 1.0, 0.95)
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

/// Sync left-side `IntroUI` card (during Freeze), subtle alerts, auto-fading chat, and spectator bar.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_game_hud_alerts_and_spectator(
    match_state: Res<MatchState>,
    vitals: Res<PlayerVitals>,
    spectator: Res<SpectatorState>,
    mut intro_vis_q: Query<
        &mut Visibility,
        (
            With<HudIntroCard>,
            Without<HudAlertBox>,
            Without<HudChatBox>,
            Without<HudSpectatorBar>,
        ),
    >,
    mut intro_map_q: Query<
        &mut Text,
        (
            With<HudIntroMapTitle>,
            Without<HudIntroModeSub>,
            Without<HudIntroDesc>,
            Without<HudAlertTitle>,
            Without<HudAlertSub>,
            Without<HudChatText>,
            Without<HudSpectatorText>,
        ),
    >,
    mut intro_mode_q: Query<
        &mut Text,
        (
            With<HudIntroModeSub>,
            Without<HudIntroMapTitle>,
            Without<HudIntroDesc>,
            Without<HudAlertTitle>,
            Without<HudAlertSub>,
            Without<HudChatText>,
            Without<HudSpectatorText>,
        ),
    >,
    mut intro_desc_q: Query<
        &mut Text,
        (
            With<HudIntroDesc>,
            Without<HudIntroMapTitle>,
            Without<HudIntroModeSub>,
            Without<HudAlertTitle>,
            Without<HudAlertSub>,
            Without<HudChatText>,
            Without<HudSpectatorText>,
        ),
    >,
    mut alert_box_q: Query<
        &mut Visibility,
        (
            With<HudAlertBox>,
            Without<HudIntroCard>,
            Without<HudChatBox>,
            Without<HudSpectatorBar>,
        ),
    >,
    mut alert_title_q: Query<
        (&mut Text, &mut TextColor),
        (
            With<HudAlertTitle>,
            Without<HudIntroMapTitle>,
            Without<HudIntroModeSub>,
            Without<HudIntroDesc>,
            Without<HudAlertSub>,
            Without<HudChatText>,
            Without<HudSpectatorText>,
        ),
    >,
    mut alert_sub_q: Query<
        &mut Text,
        (
            With<HudAlertSub>,
            Without<HudIntroMapTitle>,
            Without<HudIntroModeSub>,
            Without<HudIntroDesc>,
            Without<HudAlertTitle>,
            Without<HudChatText>,
            Without<HudSpectatorText>,
        ),
    >,
    mut chat_box_q: Query<
        &mut Visibility,
        (
            With<HudChatBox>,
            Without<HudIntroCard>,
            Without<HudAlertBox>,
            Without<HudSpectatorBar>,
        ),
    >,
    mut chat_q: Query<
        &mut Text,
        (
            With<HudChatText>,
            Without<HudIntroMapTitle>,
            Without<HudIntroModeSub>,
            Without<HudIntroDesc>,
            Without<HudAlertTitle>,
            Without<HudAlertSub>,
            Without<HudSpectatorText>,
        ),
    >,
    mut spec_vis_q: Query<
        &mut Visibility,
        (
            With<HudSpectatorBar>,
            Without<HudIntroCard>,
            Without<HudAlertBox>,
            Without<HudChatBox>,
        ),
    >,
    mut spec_txt_q: Query<
        &mut Text,
        (
            With<HudSpectatorText>,
            Without<HudIntroMapTitle>,
            Without<HudIntroModeSub>,
            Without<HudIntroDesc>,
            Without<HudAlertTitle>,
            Without<HudAlertSub>,
            Without<HudChatText>,
        ),
    >,
) {
    if !match_state.is_active() {
        return;
    }

    // Left-side `IntroUI` card shown during Freeze countdown (auto-dismissed once active play begins)
    if let Ok(mut iv) = intro_vis_q.single_mut() {
        let show_intro =
            matches!(match_state.phase, MatchPhase::Freeze { .. }) && !match_state.intro_dismissed;
        *iv = if show_intro {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if show_intro {
            if let Ok(mut t) = intro_map_q.single_mut() {
                t.0 = match_state.map_name.clone();
            }
            if let Ok(mut t) = intro_mode_q.single_mut() {
                t.0 = match_state.mode_title.clone();
            }
            if let Ok(mut t) = intro_desc_q.single_mut() {
                t.0 = match_state.mode_description.clone();
            }
        }
    }

    if let Ok(mut avis) = alert_box_q.single_mut() {
        if let Some(al) = &match_state.alert {
            *avis = Visibility::Visible;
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

    if let Ok(mut cbv) = chat_box_q.single_mut() {
        if match_state.chat_log.is_empty() {
            *cbv = Visibility::Hidden;
        } else {
            *cbv = Visibility::Visible;
            if let Ok(mut ct) = chat_q.single_mut() {
                ct.0 = match_state
                    .chat_log
                    .iter()
                    .map(|e| e.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
    }

    if let Ok(mut sv) = spec_vis_q.single_mut() {
        if !vitals.alive && spectator.active {
            *sv = Visibility::Visible;
            if let Ok(mut st) = spec_txt_q.single_mut() {
                st.0 = format!(
                    "SPECTATING: {}  |  [LMB/RMB] Cycle Player  |  [R] Restart",
                    spectator.target_name
                );
            }
        } else {
            *sv = Visibility::Hidden;
        }
    }
}

/// Update the mode-specific live status pill (Bomb Tag countdown, Lava height, Lights Out, Stepping Stones).
pub fn update_mode_status_banner(
    match_state: Res<MatchState>,
    mut pill_q: Query<(&mut Visibility, &mut BackgroundColor), With<HudModeStatusPill>>,
    mut txt_q: Query<(&mut Text, &mut TextColor), With<HudModeStatusText>>,
) {
    let Ok((mut vis, mut bg)) = pill_q.single_mut() else {
        return;
    };
    let Ok((mut txt, mut col)) = txt_q.single_mut() else {
        return;
    };
    if !matches!(match_state.phase, MatchPhase::Playing { .. }) || match_state.alert.is_some() {
        *vis = Visibility::Hidden;
        return;
    }
    match &match_state.rules {
        ActiveModeRules::BombTag(bt) => {
            if let Some(hid) = bt.holder_id {
                *vis = Visibility::Visible;
                if hid == 0 {
                    txt.0 = format!(
                        "BOMB: {:.1}s - YOU HAVE IT! PASS WITH [LMB]",
                        bt.bomb_timer.max(0.0)
                    );
                    col.0 = Color::srgb(1.0, 0.92, 0.85);
                    *bg = BackgroundColor(Color::srgba(0.72, 0.08, 0.06, 0.86));
                } else {
                    txt.0 = format!(
                        "BOMB: {:.1}s - Holder: {}",
                        bt.bomb_timer.max(0.0),
                        bt.holder_name
                    );
                    col.0 = Color::srgb(1.0, 0.82, 0.32);
                    *bg = BackgroundColor(Color::srgba(0.10, 0.08, 0.08, 0.78));
                }
            } else {
                *vis = Visibility::Hidden;
            }
        }
        ActiveModeRules::LavaRise(lava) => {
            *vis = Visibility::Visible;
            let pct = ((lava.current_y - lava.start_y) / (lava.max_y - lava.start_y).max(1.0)
                * 100.0)
                .clamp(0.0, 100.0);
            txt.0 = format!("LAVA RISING: {:+.1} m  ({:.0}%)", lava.current_y, pct);
            col.0 = Color::srgb(1.0, 0.56, 0.18);
            *bg = BackgroundColor(Color::srgba(0.18, 0.05, 0.02, 0.78));
        }
        ActiveModeRules::LightsOut(lo) if lo.lights_off => {
            *vis = Visibility::Visible;
            txt.0 = "LIGHTS OUT - SURVIVE IN THE DARK".into();
            col.0 = Color::srgb(0.62, 0.76, 1.0);
            *bg = BackgroundColor(Color::srgba(0.04, 0.06, 0.14, 0.80));
        }
        ActiveModeRules::SteppingStones(ss) => {
            *vis = Visibility::Visible;
            let broken: usize = ss
                .row_shattered
                .iter()
                .map(|r| (r[0] as usize) + (r[1] as usize))
                .sum();
            txt.0 = format!(
                "STEPPING STONES - {} ROWS  ({} BROKEN)",
                ss.row_zs.len(),
                broken
            );
            col.0 = Color::srgb(0.64, 0.92, 1.0);
            *bg = BackgroundColor(Color::srgba(0.05, 0.10, 0.16, 0.74));
        }
        _ => {
            *vis = Visibility::Hidden;
        }
    }
}
