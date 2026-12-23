//! What belongs to this player (`SteamInventory.inventory`), as far as Steam has said it.

use super::{
    super::{
        notice::Notices,
        service::{Service, ServiceNews},
    },
    page::Page,
};
use bevy::prelude::*;
use fps_controller::net::{
    lobby::LobbyEvent,
    wardrobe::{Stack, USUAL, Wardrobe},
};

/// Steam has not said anything yet.
const UNKNOWN: &str = "Steam does not say what belongs to you. Until it does, you only see what \
                       everybody has and what you wear.";
/// It has, but does not do it again.
const OUT_OF_DATE: &str = "Steam does not say what belongs to you now. You see what it said \
                           before, which may be out of date.";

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

/// `SteamInventory`'s answer (`0xD90F70`). Steam can take so long that the page is closed by then
/// and the player runs around again. A message would take the controls away, so it only comes
/// over a page. The next one asks again.
pub fn hear(
    mut news: MessageReader<ServiceNews>,
    mut wardrobe: ResMut<Wardrobe>,
    mut belongings: ResMut<Belongings>,
    mut notices: ResMut<Notices>,
    pages: Query<(), With<Page>>,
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
                if !pages.is_empty() {
                    let is_old = belongings.are_known;
                    notices.tell("Steam", if is_old { OUT_OF_DATE } else { UNKNOWN });
                }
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

    /// What the page needs, without a page and without a service that could start.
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
    fn only_who_looks_at_the_page_is_told_that_steam_is_silent() {
        let mut app = app(Wardrobe::default());
        // The page is closed, and the player runs around in a round.
        answer(&mut app, None);
        assert!(app.world().resource::<Notices>().is_empty());

        app.world_mut().spawn(Page::Game);
        let told = |app: &mut App| {
            answer(app, None);
            let mut notices = app.world_mut().resource_mut::<Notices>();
            notices.close().map(|prompt| prompt.text)
        };
        assert_eq!(told(&mut app).as_deref(), Some(UNKNOWN));
        // The whole list of before is still on the page.
        answer(&mut app, Some(vec![stack(7, 205), stack(10, 1000)]));
        assert_eq!(told(&mut app).as_deref(), Some(OUT_OF_DATE));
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
