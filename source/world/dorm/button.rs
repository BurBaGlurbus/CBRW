//! The ready button goes in for a moment when somebody presses it (`LobbyReadyInteract`).

use bevy::prelude::*;
use fps_controller::{
    net::{client::News, round::Effect},
    online::{
        OnlineNews,
        things::{Target, Usable},
    },
};

/// `Awake` `0x15EA370`: the share of its depth that is left right after a press.
const PRESSED: f32 = 0.05;
/// `Update` `0x15EC750`: how fast it comes out, and how fast its looks follow.
const RETURN: f32 = 10.0;
const FOLLOW: f32 = 15.0;

/// How far the button is out, as a share of its depth. Its scale follows.
#[derive(Component)]
pub(super) struct Depth(f32);

impl Default for Depth {
    fn default() -> Self {
        Self(1.0)
    }
}

impl Depth {
    /// `AllInteract` `0x15EA270`.
    pub fn press(&mut self) {
        self.0 = PRESSED;
    }
}

/// Everybody sees who presses the button.
pub(super) fn press(
    mut news: MessageReader<OnlineNews>,
    mut buttons: Query<(&Usable, &mut Depth)>,
) {
    for OnlineNews(item) in news.read() {
        let News::Round(Effect::Interacted { object, .. }) = *item else {
            continue;
        };
        for (usable, mut depth) in &mut buttons {
            if usable.0 == Target::Object(object) {
                depth.press();
            }
        }
    }
}

pub(super) fn spring(time: Res<Time>, mut buttons: Query<(&mut Depth, &mut Transform)>) {
    let seconds = time.delta_secs();
    for (mut depth, mut place) in &mut buttons {
        depth.0 += (1.0 - depth.0) * (RETURN * seconds).min(1.0);
        let gap = depth.0 - place.scale.z;
        place.scale.z += gap * (FOLLOW * seconds).min(1.0);
    }
}
