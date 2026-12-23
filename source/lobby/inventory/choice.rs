//! What this player wears, from one start of the program to the next.

use super::super::{
    demo,
    pause::Pause,
    service::{Service, ServiceNews},
};
use crate::{AppMode, settings::ui::SaveReset};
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

/// The own choice is beside the settings. Tests have a place of their own.
#[derive(Resource)]
struct OwnFile(PathBuf);

impl Default for OwnFile {
    fn default() -> Self {
        Self(GameSettings::settings_path().with_file_name("wardrobe.json"))
    }
}

/// Automatic runs have to look alike on every computer, and what somebody wears in the lobby
/// with made-up players does not exist.
fn is_real(settings: Res<GameSettings>) -> bool {
    !settings.is_automatic && !demo::is_wanted()
}

/// Until the player has chosen something here, the choice of the original counts. It can change
/// while this program runs.
fn read(mut wardrobe: ResMut<Wardrobe>, file: Res<OwnFile>) {
    let own = Wardrobe::read_file(&file.0).unwrap_or_else(|error| {
        warn!("What you have chosen to wear cannot be read: {error}");
        None
    });
    let read = own.unwrap_or_else(|| {
        let original = original_save().unwrap_or_default();
        Wardrobe::read_save(&original)
    });
    let mut next = wardrobe.clone();
    next.follow(read);
    wardrobe.set_if_neq(next);
}

/// `SaveManager.Save`, but into the file of this program.
fn save(wardrobe: Res<Wardrobe>, file: Res<OwnFile>) {
    if let Err(error) = wardrobe.write_file(&file.0) {
        warn!("What you have chosen to wear cannot be saved: {error}");
    }
}

/// `Settings.ResetSaveFile` `0xEA69E0` empties the six places, too (`SaveManager.NewSave`
/// `0x1060BF0`), and the original shows the usual clothes from its next start on
/// (`CosmeticsManager.Start` `0xFEA150`). Here everything is as at the first start of this
/// program, and at once: the choice in the original's save counts again.
fn forget(mut wardrobe: ResMut<Wardrobe>, file: Res<OwnFile>) {
    if let Err(error) = wardrobe.forget(&file.0) {
        warn!("What you have chosen to wear cannot be forgotten: {error}");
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
    let is_reset = on_message::<SaveReset>;
    app.init_resource::<Wardrobe>()
        .init_resource::<OwnFile>()
        .add_systems(
            OnEnter(AppMode::Menu),
            read.in_set(ChoiceSystems).run_if(is_real),
        )
        .add_systems(
            Update,
            (
                (
                    forget.run_if(is_reset),
                    read.run_if(has_entered_lobby.or_eager(is_reset)),
                    save.run_if(is_new),
                )
                    .chain()
                    .run_if(is_real),
                tell.run_if(has_to_know),
            )
                .chain(),
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::state::app::StatesPlugin;
    use fps_controller::net::wardrobe::{Place, Stack};
    use std::{env, fs, process};

    /// Steam has no copy with such a small number.
    const HAT: u64 = 5;

    /// A player who has put on a hat with this program, and the file with it.
    fn player_with_hat(test: &str) -> (App, PathBuf) {
        let folder = env::temp_dir().join(format!("cbrw-choice-{test}-{}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        let file = folder.join("wardrobe.json");
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .init_state::<AppMode>()
            .init_resource::<GameSettings>()
            .init_resource::<Service>()
            .init_resource::<Pause>()
            .add_message::<ServiceNews>()
            .add_message::<SaveReset>()
            .insert_resource(OwnFile(file.clone()));
        install(&mut app);
        app.update();
        let hat = Stack {
            id: HAT,
            item: 200,
            count: 1,
            tags: String::new(),
        };
        let mut wardrobe = app.world_mut().resource_mut::<Wardrobe>();
        wardrobe.wear(Place::Hat, &hat);
        app.update();
        assert!(file.exists() && wears_hat(&app));
        (app, file)
    }

    fn wears_hat(app: &App) -> bool {
        app.world().resource::<Wardrobe>().is_worn(Place::Hat, HAT)
    }

    #[test]
    fn resetting_the_save_file_forgets_the_own_choice() {
        let (mut app, file) = player_with_hat("reset");
        app.world_mut().write_message(SaveReset);
        app.update();
        assert!(!file.exists() && !wears_hat(&app));
        // It is not written again either.
        app.update();
        assert!(!file.exists());
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    /// The random player presses that button, too.
    #[test]
    fn an_automatic_run_resets_nothing() {
        let (mut app, file) = player_with_hat("automatic");
        let mut settings = app.world_mut().resource_mut::<GameSettings>();
        settings.is_automatic = true;
        app.world_mut().write_message(SaveReset);
        app.update();
        assert!(file.exists() && wears_hat(&app));
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
