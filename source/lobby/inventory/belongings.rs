//! What belongs to this player (`SteamInventory.inventory`), as far as Steam has said it.

use super::super::{
    notice::Notices,
    service::{Service, ServiceNews},
};
use bevy::prelude::*;
use fps_controller::net::{
    lobby::LobbyEvent,
    wardrobe::{Stack, USUAL, Wardrobe},
};

#[derive(Resource, Debug, Default)]
pub struct Belongings {
    stacks: Vec<Stack>,
    /// They come from Steam. Without it, they are what everybody has and what is worn.
    are_known: bool,
    is_asked: bool,
}

impl Belongings {
    #[cfg(test)]
    pub fn known(stacks: Vec<Stack>) -> Self {
        Self {
            stacks,
            are_known: true,
            is_asked: false,
        }
    }

    pub fn stacks(&self) -> &[Stack] {
        &self.stacks
    }

    /// There is nothing to show yet, but an answer is on its way.
    pub fn is_awaited(&self) -> bool {
        self.is_asked && self.stacks.is_empty()
    }

    /// Steam does not say anything. What it has said before still counts.
    fn make_do(&mut self, wardrobe: &Wardrobe) {
        self.is_asked = false;
        if self.are_known {
            return;
        }
        let usual = USUAL.map(|item| Stack {
            item,
            count: 1,
            ..default()
        });
        let worn = wardrobe.chosen().map(|(_, chosen)| Stack {
            id: chosen.id,
            item: chosen.item,
            count: 1,
            tags: chosen.tags.clone(),
        });
        // The original's save does not always say what the numbers stand for.
        let worn = worn.filter(|stack| stack.id != 0 && stack.item != 0);
        for stack in usual.into_iter().chain(worn) {
            let is_same = |other: &Stack| (other.id, other.item) == (stack.id, stack.item);
            if !self.stacks.iter().any(is_same) {
                self.stacks.push(stack);
            }
        }
    }
}

/// `GeneralUiInventory.OnEnable` `0xAE9BF0` asks each time when the page opens, and shows
/// what is known until the answer is there.
pub fn ask(
    mut service: ResMut<Service>,
    wardrobe: Res<Wardrobe>,
    mut belongings: ResMut<Belongings>,
    mut notices: ResMut<Notices>,
) {
    match service.connect() {
        Ok(service) => {
            service.lock().ask_belongings();
            belongings.is_asked = true;
        }
        Err(error) => {
            belongings.make_do(&wardrobe);
            notices.tell("Steam", error);
        }
    }
}

/// `SteamInventory`'s answer (`0xD90F70`).
pub fn hear(
    mut news: MessageReader<ServiceNews>,
    mut wardrobe: ResMut<Wardrobe>,
    mut belongings: ResMut<Belongings>,
    mut notices: ResMut<Notices>,
) {
    for ServiceNews(event) in news.read() {
        let LobbyEvent::Belongings(answer) = event else {
            continue;
        };
        match answer {
            // The original does not believe this either.
            Some(stacks) if stacks.is_empty() => belongings.is_asked = false,
            Some(stacks) => {
                *belongings = Belongings {
                    stacks: stacks.clone(),
                    are_known: true,
                    is_asked: false,
                };
                let mut compared = wardrobe.clone();
                compared.compare(stacks);
                wardrobe.set_if_neq(compared);
            }
            None => {
                belongings.make_do(&wardrobe);
                notices.tell(
                    "Steam",
                    "Steam does not say what belongs to you. Until it does, you only see what \
                     everybody has and what you wear.",
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fps_controller::net::wardrobe::Place;

    fn stack(id: u64, item: i32) -> Stack {
        Stack {
            id,
            item,
            count: 1,
            tags: String::new(),
        }
    }

    /// The page without a service that could start.
    fn app(wardrobe: Wardrobe) -> App {
        let mut app = App::new();
        app.add_message::<ServiceNews>()
            .init_resource::<Belongings>()
            .init_resource::<Notices>()
            .insert_resource(wardrobe)
            .add_systems(Update, hear);
        app
    }

    fn answer(app: &mut App, stacks: Option<Vec<Stack>>) {
        let news = ServiceNews(LobbyEvent::Belongings(stacks));
        app.world_mut().write_message(news);
        app.update();
    }

    fn items(app: &App) -> Vec<i32> {
        let belongings = app.world().resource::<Belongings>();
        assert!(!belongings.is_awaited());
        belongings.stacks().iter().map(|stack| stack.item).collect()
    }

    #[test]
    fn without_steam_there_is_what_everybody_has() {
        let mut wardrobe = Wardrobe::default();
        wardrobe.wear(Place::Hat, &stack(7, 205));
        // Only the number of this copy is known.
        wardrobe.wear(Place::Shoes, &stack(8, 0));
        let mut app = app(wardrobe);
        answer(&mut app, None);
        assert_eq!(items(&app), [1, 0, 205]);
        assert!(!app.world().resource::<Notices>().is_empty());

        // The hat does not vanish from the page when it is taken off.
        app.world_mut()
            .resource_mut::<Wardrobe>()
            .take_off(Place::Hat);
        answer(&mut app, None);
        assert_eq!(items(&app), [1, 0, 205]);
    }

    #[test]
    fn what_steam_has_said_counts() {
        let mut wardrobe = Wardrobe::default();
        wardrobe.wear(Place::Hat, &stack(7, 205));
        wardrobe.wear(Place::Face, &stack(9, 400));
        let mut app = app(wardrobe);
        answer(&mut app, None);
        answer(&mut app, Some(vec![stack(7, 205), stack(10, 1000)]));
        assert_eq!(items(&app), [205, 1000]);
        // The face is gone.
        let wardrobe = app.world().resource::<Wardrobe>();
        assert!(wardrobe.is_worn(Place::Hat, 7) && wardrobe.is_worn(Place::Face, 0));
        answer(&mut app, None);
        assert_eq!(items(&app), [205, 1000]);
    }

    #[test]
    fn an_empty_list_undresses_nobody() {
        let mut wardrobe = Wardrobe::default();
        wardrobe.wear(Place::Hat, &stack(7, 205));
        let mut app = app(wardrobe);
        let mut belongings = app.world_mut().resource_mut::<Belongings>();
        belongings.is_asked = true;
        assert!(belongings.is_awaited());
        answer(&mut app, Some(vec![]));
        assert!(items(&app).is_empty());
        assert!(app.world().resource::<Wardrobe>().is_worn(Place::Hat, 7));
        assert!(app.world().resource::<Notices>().is_empty());

        // What has been known before stays on the page.
        answer(&mut app, Some(vec![stack(7, 205)]));
        answer(&mut app, Some(vec![]));
        assert_eq!(items(&app), [205]);
    }
}
