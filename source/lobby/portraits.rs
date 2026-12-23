//! The pictures that players have on Steam. The original asks for one when a player's body comes
//! into a map (`PlayerManager` `0xEE22C0`), and whoever Steam has no picture of by then keeps an
//! empty square until the next map. Here the square is filled as soon as Steam has it.

use super::is_online;
use crate::ui::copies::with_smaller_copies;
use bevy::{
    image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    ui::UiSystems,
};
use fps_controller::{
    net::{packet::PlayerId, transport::PORTRAIT},
    online::Online,
};
use std::collections::HashMap;

/// Seconds until somebody without a picture is asked for again.
const PATIENCE: f64 = 1.0;

/// The pictures of everybody in the lobby.
#[derive(Resource, Default)]
struct Portraits(HashMap<PlayerId, Answer>);

/// What has become of the last question about a player.
enum Answer {
    Picture(Handle<Image>),
    /// There was none. When to ask again.
    Nothing(f64),
}

impl Portraits {
    fn of(&self, player: PlayerId) -> Option<&Handle<Image>> {
        match self.0.get(&player)? {
            Answer::Picture(picture) => Some(picture),
            Answer::Nothing(_) => None,
        }
    }

    /// From when on a player is to be asked for. `None` if there is nothing more to ask.
    fn due(&self, player: PlayerId) -> Option<f64> {
        match self.0.get(&player) {
            None => Some(f64::NEG_INFINITY),
            Some(Answer::Nothing(again)) => Some(*again),
            Some(Answer::Picture(_)) => None,
        }
    }
}

/// Shows the picture of a player, or an empty square as long as there is none. The colour of its
/// [`ImageNode`] stays as it is.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(ImageNode = ImageNode::solid_color(Color::WHITE))]
pub struct PortraitOf(pub PlayerId);

/// Steam's rows go from top to bottom as those of Bevy do. The original has to turn them over for
/// Unity (`TextureUtility.FlipTexture` `0x12102E0`).
fn read(pixels: Vec<u8>) -> Option<Image> {
    if pixels.len() != 4 * PORTRAIT * PORTRAIT {
        return None;
    }
    let mut image = with_smaller_copies(pixels, PORTRAIT as u32, PORTRAIT as u32);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mipmap_filter: ImageFilterMode::Nearest,
        ..ImageSamplerDescriptor::linear()
    });
    Some(image)
}

/// Asks for one player in every frame, first for the one who has waited longest, so that a full
/// lobby does not hold up a frame.
fn collect(
    time: Res<Time<Real>>,
    online: Res<Online>,
    mut portraits: ResMut<Portraits>,
    mut images: ResMut<Assets<Image>>,
) {
    let now = time.elapsed_secs_f64();
    let link = online.link();
    let members = link.members();
    portraits.0.retain(|player, _| members.contains(player));
    let waiting = members.iter().filter_map(|&player| {
        let due = portraits.due(player)?;
        (due <= now).then_some((due, player))
    });
    let Some((_, player)) = waiting.min_by(|(a, _), (b, _)| a.total_cmp(b)) else {
        return;
    };
    let answer = match link.portrait(player).and_then(read) {
        Some(image) => Answer::Picture(images.add(image)),
        None => Answer::Nothing(now + PATIENCE),
    };
    portraits.0.insert(player, answer);
}

fn show(portraits: Res<Portraits>, mut places: Query<(&PortraitOf, &mut ImageNode)>) {
    for (place, mut node) in &mut places {
        if let Some(picture) = portraits.of(place.0)
            && node.image != *picture
        {
            node.image = picture.clone();
            node.image_mode = NodeImageMode::Stretch;
        }
    }
}

/// They go with the lobby.
fn forget(mut portraits: ResMut<Portraits>) {
    portraits.0.clear();
}

pub fn install(app: &mut App) {
    app.init_resource::<Portraits>()
        .add_systems(
            Update,
            (
                collect.run_if(is_online),
                forget.run_if(resource_removed::<Online>),
            ),
        )
        .add_systems(PostUpdate, show.before(UiSystems::Content));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use fps_controller::net::transport::MemoryLobby;
    use std::time::Duration;

    /// Frames in which everybody has been asked for at least twice.
    const A_WHILE: usize = 30;

    fn join(lobby: &MemoryLobby) -> App {
        let step = Duration::from_millis(100);
        let link = lobby.join(1, "You");
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .insert_resource(TimeUpdateStrategy::ManualDuration(step))
            .insert_resource(Online::join(0.0, Box::new(link), false));
        install(&mut app);
        app
    }

    fn wait(app: &mut App) {
        for _ in 0..A_WHILE {
            app.update();
        }
    }

    fn picture(app: &App, place: Entity) -> Option<&Handle<Image>> {
        let node = app.world().get::<ImageNode>(place)?;
        Some(&node.image).filter(|image| **image != Handle::default())
    }

    #[test]
    fn a_picture_can_come_late_or_never() {
        let lobby = MemoryLobby::new();
        let mut app = join(&lobby);
        let _others = [2, 3, 4].map(|player| lobby.join(player, "Somebody"));
        let square = |shade: u8| vec![shade; 4 * PORTRAIT * PORTRAIT];
        lobby.paint(1, square(1));
        // This is not what Steam promises.
        lobby.paint(4, vec![0; 7]);
        let places = [1, 2, 3, 4].map(|player| app.world_mut().spawn(PortraitOf(player)).id());
        wait(&mut app);
        let seen = |app: &App| places.map(|place| picture(app, place).is_some());
        assert_eq!(seen(&app), [true, false, false, false]);

        lobby.paint(2, square(2));
        wait(&mut app);
        assert_eq!(seen(&app), [true, true, false, false]);
        let images = app.world().resource::<Assets<Image>>();
        let image = picture(&app, places[1]).and_then(|picture| images.get(picture));
        let pixels = image.and_then(|image| image.data.as_ref());
        assert!(pixels.is_some_and(|pixels| pixels.starts_with(&square(2))));
    }

    #[test]
    fn the_picture_goes_with_its_player_and_all_go_with_the_lobby() {
        let lobby = MemoryLobby::new();
        let mut app = join(&lobby);
        let _other = lobby.join(2, "Somebody");
        for player in [1, 2] {
            lobby.paint(player, vec![9; 4 * PORTRAIT * PORTRAIT]);
        }
        let count = |app: &App| app.world().resource::<Assets<Image>>().iter().count();
        let none = count(&app);
        wait(&mut app);
        assert_eq!(count(&app), none + 2);
        lobby.leave(2);
        wait(&mut app);
        assert_eq!(count(&app), none + 1);
        app.world_mut().remove_resource::<Online>();
        wait(&mut app);
        assert_eq!(count(&app), none);
    }
}
