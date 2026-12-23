//! The ears of the player. Under water everything sounds dull.
//!
//! In the original the camera of the player is the listener. It has a low pass
//! (`AudioLowPassFilter`, quality 1) and a script that moves its edge (`AudioFreqController`
//! `0x12AAD40`). No `AudioSource` of the game bypasses that, so music, voices and the clicks of
//! windows get dull as well.

use super::filters::{Edge, LowPass};
use bevy::prelude::*;
use fps_controller::controller::FpsController;
use std::num::NonZeroU32;

/// The edge above the water, in Hz. Nobody hears then that there is a filter.
const CLEAR: f32 = 22_000.0;
/// Under water it goes down to this share.
const DULL: f32 = 0.05;
/// Share of the way that it goes per second.
const SPEED: f32 = 8.0;
/// It has arrived when so many Hz are left.
const NEAR: f32 = 1.0;

/// The edge that the ears should have.
#[derive(Resource)]
pub(super) struct Hearing(pub Edge);

/// Stands between the mixer and whoever reads it.
pub(super) struct Ears(LowPass);

impl Ears {
    /// `rate` is that of the mixer.
    pub fn new(edge: Edge, rate: NonZeroU32) -> Self {
        Self(LowPass::new(edge, 1.0, rate))
    }

    /// `sound` has the left and the right side in turns.
    pub fn hear(&mut self, sound: &mut [f32]) {
        for frame in sound.as_chunks_mut::<2>().0 {
            // The filter always works, so that it knows the sound when it is needed.
            let dull = self.0.pass(*frame);
            if self.0.edge() < CLEAR {
                *frame = dull;
            }
        }
    }
}

pub(super) fn clear() -> Edge {
    Edge::new(CLEAR)
}

/// Whoever dies in the water hears clearly again, because the original only asks a body that is
/// there (`activeInHierarchy`), and `GameManager.PlayerDied` `0xE28C10` puts it away. Where nobody
/// has a body, the listener is another one.
fn dive(time: Res<Time>, hearing: Res<Hearing>, players: Query<&FpsController>) {
    let last = hearing.0.get();
    let next = match players.iter().next() {
        Some(player) => {
            let goal = if player.underwater && !player.dead {
                DULL * CLEAR
            } else {
                CLEAR
            };
            let next = last + (goal - last) * (SPEED * time.delta_secs()).min(1.0);
            if (goal - next).abs() < NEAR {
                goal
            } else {
                next
            }
        }
        None => CLEAR,
    };
    if next != last {
        hearing.0.set(next);
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(Update, dive.run_if(resource_exists::<Hearing>));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use fps_controller::controller::FpsTuning;
    use std::{f32::consts::TAU, time::Duration};

    const RATE: NonZeroU32 = NonZeroU32::new(44_100).unwrap();

    /// The greatest value of a tone after a second.
    fn strength(ears: &mut Ears, pitch: f32) -> f32 {
        let rate = RATE.get() as f32;
        let tone = |frame: usize| (TAU * pitch * frame as f32 / rate).sin();
        let mut sound: Vec<f32> = (0..2 * RATE.get() as usize)
            .map(|sample| tone(sample / 2))
            .collect();
        ears.hear(&mut sound);
        let end = &sound[RATE.get() as usize..];
        end.iter().fold(0.0, |most, sample| most.max(sample.abs()))
    }

    #[test]
    fn a_diver_hears_dully() {
        let mut app = App::new();
        let frame = Duration::from_secs_f32(1.0 / 60.0);
        let edge = clear();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
            .insert_resource(Hearing(edge.clone()));
        install(&mut app);
        let mut ears = Ears::new(edge.clone(), RATE);
        let mut sound = [0.25, -0.5, 1.0, 0.75];
        ears.hear(&mut sound);
        assert_eq!(sound, [0.25, -0.5, 1.0, 0.75], "nothing happens on land");

        let mut diver = FpsController::new(&FpsTuning::default());
        diver.underwater = true;
        let diver = app.world_mut().spawn(diver).id();
        let wait = |app: &mut App, seconds: f32| {
            for _ in 0..(60.0 * seconds) as usize {
                app.update();
            }
            edge.get()
        };
        // 22 kHz become 1100 Hz, by 8/60 of the way in each frame.
        let expected = 1100.0 + 20_900.0 * (1.0_f32 - 8.0 / 60.0).powi(29);
        let edge = wait(&mut app, 0.5);
        assert!((edge - expected).abs() < 10.0, "{edge}, {expected}");
        assert_eq!(wait(&mut app, 2.0), DULL * CLEAR);
        assert!((strength(&mut ears, 1100.0) - 0.5_f32.sqrt()).abs() < 0.01);
        assert!(strength(&mut ears, 110.0) > 0.99);
        assert!(strength(&mut ears, 4400.0) < 0.005);

        app.world_mut()
            .get_mut::<FpsController>(diver)
            .unwrap()
            .underwater = false;
        assert_eq!(wait(&mut app, 2.0), CLEAR);
        app.world_mut()
            .get_mut::<FpsController>(diver)
            .unwrap()
            .underwater = true;
        assert!(wait(&mut app, 2.0) < CLEAR);
        app.world_mut()
            .get_mut::<FpsController>(diver)
            .unwrap()
            .dead = true;
        assert_eq!(
            wait(&mut app, 2.0),
            CLEAR,
            "the body still lies in the water"
        );
        app.world_mut()
            .get_mut::<FpsController>(diver)
            .unwrap()
            .dead = false;
        assert!(wait(&mut app, 2.0) < CLEAR);
        app.world_mut().despawn(diver);
        assert_eq!(wait(&mut app, 0.1), CLEAR, "another scene");
    }
}
