//! Bustling Buttons (`StageController`): five buttons on a stage that only the player whose
//! turn it is can enter.

use super::super::level::{Away, OfMap, PartKind, Parts};
use super::super::motion::MovingBody;
use super::super::{MapCue, Online, OnlineNews};
use crate::net::client::News;
use crate::net::facts::ButtonState;
use crate::net::packet::{HostPacket, ModeState};
use crate::net::round::Effect;
use crate::net::tables::ModeKind;
use bevy::prelude::*;

/// `BustlingButtonInteract`: how far a button comes out, and how many seconds it takes.
const HEIGHT: f32 = 2.0;
const RISE: f32 = 1.5;
const SINK: f32 = 3.0;

/// A button of the stage.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct StageButton {
    pub index: i32,
    /// Whether it can be pressed.
    pub ready: bool,
    height: f32,
    start: f32,
    /// Seconds since it began to move, and how many it needs.
    moved: f32,
    needs: f32,
}

impl StageButton {
    /// `BustlingButtonInteract.Press` `0x159FAB0`.
    fn send(&mut self, up: bool) {
        self.ready = up;
        self.start = self.height;
        self.moved = 0.0;
        self.needs = if up { RISE } else { SINK };
    }
}

/// Whether this player may enter the stage now.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StageOpen(pub bool);

/// A new map's buttons are down, and its stage is closed.
pub(in super::super) fn number_buttons(
    mut commands: Commands,
    parts: Res<Parts>,
    mut open: ResMut<StageOpen>,
) {
    open.set_if_neq(StageOpen(false));
    for (part, data) in parts.iter() {
        if let (PartKind::StageButton { index }, Some(entity)) = (data.kind, parts.entity(part)) {
            commands.entity(entity).try_insert(StageButton {
                index,
                ..StageButton::default()
            });
        }
    }
}

fn raise(buttons: &mut Query<(&mut StageButton, &Transform)>, cues: &mut MessageWriter<MapCue>) {
    for (mut button, _) in buttons {
        button.send(true);
    }
    cues.write(MapCue::ButtonsRise);
}

/// Other modes on this map leave the stage alone.
pub(in super::super) fn follow(
    mut commands: Commands,
    online: Res<Online>,
    parts: Res<Parts>,
    mut news: MessageReader<OnlineNews>,
    mut buttons: Query<(&mut StageButton, &Transform)>,
    mut open: ResMut<StageOpen>,
    mut cues: MessageWriter<MapCue>,
) {
    let mode = online.round().map(|round| round.mode.kind);
    if buttons.is_empty() || mode != Some(ModeKind::BustlingButtons) {
        return;
    }
    for OnlineNews(item) in news.read() {
        match item {
            // `GameModeButtons.OnFreezeOver` `0x11C7AB0`.
            News::Round(Effect::Phase(ModeState::Playing)) => raise(&mut buttons, &mut cues),
            News::Round(Effect::Mode(HostPacket::ButtonState { state }))
                if *state == i32::from(ButtonState::Reset) =>
            {
                raise(&mut buttons, &mut cues);
            }
            News::Round(Effect::Mode(HostPacket::ButtonPressed { button, .. })) => {
                for (mut pressed, place) in &mut buttons {
                    if pressed.index == *button {
                        pressed.send(false);
                        cues.write(MapCue::ButtonPressed {
                            place: place.translation,
                        });
                    }
                }
            }
            News::Round(Effect::Mode(HostPacket::ButtonNextPlayer { player, .. })) => {
                let is_mine = *player == online.me();
                open.set_if_neq(StageOpen(is_mine));
                let wall = parts.find(|kind| kind == PartKind::Stage);
                if let Some(wall) = wall.and_then(|wall| parts.entity(wall)) {
                    if is_mine {
                        commands.entity(wall).try_insert(Away);
                    } else {
                        commands.entity(wall).try_remove::<Away>();
                    }
                }
            }
            _ => {}
        }
    }
}

/// `BustlingButtonInteract.Update` `0x159FCE0`.
pub(in super::super) fn move_buttons(
    time: Res<Time>,
    parts: Res<Parts>,
    mut buttons: Query<(Entity, &mut StageButton), With<OfMap>>,
    mut bodies: Query<MovingBody>,
    mut pictures: Query<&mut Transform, Without<avian3d::prelude::RigidBody>>,
) {
    for (entity, mut button) in &mut buttons {
        if button.moved >= button.needs {
            continue;
        }
        button.moved += time.delta_secs();
        let goal = if button.ready { HEIGHT } else { 0.0 };
        let share = (button.moved / button.needs).min(1.0);
        button.height = button.start + (goal - button.start) * share;
        let Some(mut pose) = parts
            .find(|kind| {
                kind == PartKind::StageButton {
                    index: button.index,
                }
            })
            .and_then(|part| parts.pose(part))
        else {
            continue;
        };
        pose.translation.y += button.height;
        if let Ok(mut body) = bodies.get_mut(entity) {
            body.put(&pose);
        } else if let Ok(mut picture) = pictures.get_mut(entity) {
            *picture = pose;
        }
    }
}
