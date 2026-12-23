//! "Input Delay" in the settings: how many finished pictures may wait for the graphics card. The
//! fewer there are, the sooner a picture shows what mouse and keys did, but the more often card
//! and processor wait for each other.

use bevy::{
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp,
        sync_world::RenderEntity,
        view::{ExtractedWindow, SurfaceData},
    },
};
use fps_controller::settings::GameSettings;
use std::num::NonZero;

/// `CurrentSettings.UpdateInputDelay` (`0x10501D0`) hands the number to
/// `QualitySettings.maxQueuedFrames`. For 0 the engine takes two (`0x43F090` in
/// `UnityPlayer.dll`).
const USUAL: NonZero<u32> = NonZero::new(2).unwrap();

fn waiting_pictures(setting: i32) -> NonZero<u32> {
    let number = u32::try_from(setting).ok().and_then(NonZero::new);
    number.unwrap_or(USUAL)
}

fn set_delay(settings: Res<GameSettings>, mut windows: Query<&mut Window>) {
    let wanted = Some(waiting_pictures(settings.input_delay));
    for mut window in &mut windows {
        if window.desired_maximum_frame_latency != wanted {
            window.desired_maximum_frame_latency = wanted;
        }
    }
}

/// Bevy only asks for the number when it connects a window with the graphics card. So another
/// number needs another connection.
fn connect_again(
    mut commands: Commands,
    windows: Extract<Query<(RenderEntity, &Window)>>,
    mut connected: Query<&mut ExtractedWindow>,
) {
    for (entity, window) in &windows {
        let Ok(mut connected) = connected.get_mut(entity) else {
            continue;
        };
        if connected.desired_maximum_frame_latency != window.desired_maximum_frame_latency {
            connected.desired_maximum_frame_latency = window.desired_maximum_frame_latency;
            connected.swap_chain_texture_view = None;
            connected.swap_chain_texture = None;
            commands.entity(entity).remove::<SurfaceData>();
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(PostUpdate, set_delay);
    if let Some(drawing) = app.get_sub_app_mut(RenderApp) {
        drawing.add_systems(ExtractSchedule, connect_again);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_pictures_wait_as_the_player_has_set() {
        let mut app = App::new();
        app.init_resource::<GameSettings>()
            .add_systems(PostUpdate, set_delay);
        let window = app.world_mut().spawn(Window::default()).id();
        let mut waiting = |setting: Option<i32>| {
            if let Some(setting) = setting {
                app.world_mut().resource_mut::<GameSettings>().input_delay = setting;
            }
            app.update();
            let window = app.world().get::<Window>(window).unwrap();
            window.desired_maximum_frame_latency.map(NonZero::get)
        };
        assert_eq!(waiting(None), Some(2));
        assert_eq!(waiting(Some(1)), Some(1));
        assert_eq!(waiting(Some(5)), Some(5));
        assert_eq!(waiting(Some(0)), Some(2));
    }
}
