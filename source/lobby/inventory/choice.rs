//! What this player wears, from one start of the program to the next.

use super::super::{
    demo,
    pause::Pause,
    service::{Service, ServiceNews},
};
use crate::AppMode;
use bevy::prelude::*;
use fps_controller::{
    net::{
        lobby::LobbyEvent,
        wardrobe::{Wardrobe, original_save},
    },
    settings::GameSettings,
};
use std::path::PathBuf;

/// At the beginning of the main menu the choice is known after this.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChoiceSystems;

/// The own choice is beside the settings.
fn file() -> PathBuf {
    GameSettings::settings_path().with_file_name("wardrobe.json")
}

/// Automatic runs have to look alike on every computer, and what somebody wears in the lobby
/// with made-up players does not exist.
fn is_real(settings: Res<GameSettings>) -> bool {
    !settings.is_automatic && !demo::is_wanted()
}

/// Until the player has chosen something here, the choice of the original counts. It can change
/// while this program runs.
fn read(mut wardrobe: ResMut<Wardrobe>) {
    let own = Wardrobe::read_file(&file()).unwrap_or_else(|error| {
        warn!("What you have chosen to wear cannot be read: {error}");
        None
    });
    let next = own.unwrap_or_else(|| {
        let original = original_save().unwrap_or_default();
        let mut next = wardrobe.clone();
        next.follow(Wardrobe::read_save(&original));
        next
    });
    wardrobe.set_if_neq(next);
}

/// `SaveManager.Save`, but into the file of this program.
fn save(wardrobe: Res<Wardrobe>) {
    if let Err(error) = wardrobe.write_file(&file()) {
        warn!("What you have chosen to wear cannot be saved: {error}");
    }
}

fn has_entered_lobby(mut news: MessageReader<ServiceNews>) -> bool {
    let mut news = news.read();
    news.any(|ServiceNews(event)| matches!(event, LobbyEvent::Entered(_)))
}

/// Steam signs a list of it, which the others in a lobby can read. They see what this player has
/// changed there when the page is closed (`UpdateInventoryInGame.OnDisable` `0x17F40F0`).
fn tell(service: Res<Service>, wardrobe: Res<Wardrobe>, pause: Res<Pause>) {
    if let Some(service) = service.get()
        && *pause != Pause::Inventory
    {
        service.lock().wear(wardrobe.choice());
    }
}

pub fn install(app: &mut App) {
    let is_new = resource_changed::<Wardrobe>;
    let has_to_know = is_new
        .or_eager(resource_changed::<Service>)
        .or_eager(resource_changed::<Pause>);
    app.init_resource::<Wardrobe>()
        .add_systems(
            OnEnter(AppMode::Menu),
            read.in_set(ChoiceSystems).run_if(is_real),
        )
        .add_systems(
            Update,
            (
                read.run_if(is_real).run_if(has_entered_lobby),
                save.run_if(is_real).run_if(is_new),
                tell.run_if(has_to_know),
            )
                .chain(),
        );
}
