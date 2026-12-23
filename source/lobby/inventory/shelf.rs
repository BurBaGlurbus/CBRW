//! Which of the player's things the page shows, and in which order (`GeneralUiInventory`).

use super::super::art::Art;
use bevy::prelude::*;
use fps_controller::net::{
    loot::Loot,
    wardrobe::{Kind, Stack},
};
use std::cmp::Reverse;

/// So many things are on one page (`itemsPerPage`).
pub const TILES: usize = 24;

/// A button at the top of the window and what it shows. `None` is everything.
pub type Tab = (&'static str, Option<Kind>);

/// In the main menu (`level0`). Tops are the only things that "Other" has.
pub const MENU_TABS: [Tab; 8] = [
    ("All", None),
    ("Boxes", Some(Kind::Box)),
    ("Hair", Some(Kind::Hair)),
    ("Hats", Some(Kind::Hat)),
    ("Face", Some(Kind::Face)),
    ("Shoes", Some(Kind::Shoes)),
    ("Back", Some(Kind::Backpack)),
    ("Other", Some(Kind::Top)),
];
/// In a game (`level2`), where the last two have changed places.
pub const GAME_TABS: [Tab; 8] = [
    MENU_TABS[0],
    MENU_TABS[1],
    MENU_TABS[2],
    MENU_TABS[3],
    MENU_TABS[4],
    MENU_TABS[5],
    MENU_TABS[7],
    MENU_TABS[6],
];

/// `GeneralUiInventory.SortType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    /// As Steam lists them.
    #[default]
    Default,
    /// The rarest first.
    Rarity,
}

impl Order {
    pub const ALL: [(Self, &'static str); 2] =
        [(Self::Default, "Default"), (Self::Rarity, "Rarity")];

    pub fn name(self) -> &'static str {
        let (_, name) = Self::ALL[self as usize];
        name
    }
}

/// What the page shows. The original has a new window in every scene, so this begins again with
/// each of them.
#[derive(Resource, Debug, Default)]
pub struct Shelf {
    kind: Option<Kind>,
    page: usize,
    order: Order,
    /// `inventorySorted`.
    is_sorted: bool,
    things: Vec<Stack>,
}

impl Shelf {
    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn order(&self) -> Order {
        self.order
    }

    /// `GeneralUiInventory.OnEnable` `0xAE9BF0`: the window begins with the first page of what it
    /// has shown last.
    pub fn open(&mut self, owned: &[Stack], art: &Art) {
        self.page = 0;
        self.fill(owned, art);
    }

    /// `ShowItemsOfType` `0xAE9FD0`.
    pub fn show(&mut self, kind: Option<Kind>, owned: &[Stack], art: &Art) {
        if self.kind != kind {
            self.kind = kind;
            self.open(owned, art);
        }
    }

    /// `RefreshInventory` `0xAE9D30`: Steam has listed everything again. The original forgets to
    /// count the pages again. Here the first list comes so late that this would be seen.
    pub fn refresh(&mut self, owned: &[Stack], art: &Art) {
        self.fill(owned, art);
        self.page = self.page.min(self.last_page());
    }

    fn fill(&mut self, owned: &[Stack], art: &Art) {
        // The original leaves out what it does not know, too.
        let is_shown = |stack: &&Stack| {
            let good = art.good(stack.item);
            good.is_some_and(|good| self.kind.is_none_or(|kind| kind == good.kind))
        };
        self.things = owned.iter().filter(is_shown).cloned().collect();
        self.sort(art);
    }

    /// `ChangeSortType` `0xAE94D0`. The way back to Steam's order only shows on the next list.
    pub fn sort_by(&mut self, order: Order, art: &Art) {
        self.order = order;
        self.is_sorted = false;
        self.sort(art);
    }

    /// `UpdatePage` `0xAEAB00` sorts once after the player has chosen an order. The original does
    /// not do it again for another list, although "Rarity" is still chosen. Among things that are
    /// equally rare, its order is chance; here it stays that of Steam.
    fn sort(&mut self, art: &Art) {
        if self.order == Order::Rarity && !self.is_sorted {
            self.things
                .sort_by_cached_key(|stack| Reverse(score(stack, art)));
            self.is_sorted = true;
        }
    }

    /// `NextPage` `0xAE9AD0`.
    pub fn turn(&mut self, step: isize) {
        self.page = self.next(step);
    }

    fn next(&self, step: isize) -> usize {
        let page = self.page.saturating_add_signed(step);
        page.min(self.last_page())
    }

    /// Whether there is a page in this direction.
    pub fn goes_on(&self, step: isize) -> bool {
        self.next(step) != self.page
    }

    fn last_page(&self) -> usize {
        self.things.len().saturating_sub(1) / TILES
    }

    /// There is always one page.
    pub fn pages(&self) -> usize {
        self.last_page() + 1
    }

    /// What is on this page.
    pub fn tiles(&self) -> &[Stack] {
        let pages = self.things.chunks(TILES);
        pages.skip(self.page).next().unwrap_or_default()
    }
}

/// How rare something is, all in all.
pub fn score(stack: &Stack, art: &Art) -> i32 {
    let rarity = art.good(stack.item).map(|good| good.rarity);
    rarity.map_or(0, |rarity| {
        Loot::read(stack.item, &stack.tags).score(rarity)
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::art::Good;
    use super::*;
    use fps_controller::net::loot::Rarity;

    const HAT: i32 = 200;
    const RARE_HAT: i32 = 201;
    const CRATE: i32 = 1000;
    const UNKNOWN: i32 = 5000;

    fn art() -> Art {
        let good = |kind, rarity| Good::of_kind(kind, "Thing", rarity);
        Art::with_goods([
            (HAT, good(Kind::Hat, Rarity::Common)),
            (RARE_HAT, good(Kind::Hat, Rarity::Rare)),
            (CRATE, good(Kind::Box, Rarity::Common)),
        ])
    }

    fn stack(id: u64, item: i32, tags: &str) -> Stack {
        Stack {
            id,
            item,
            count: 1,
            tags: tags.into(),
        }
    }

    fn ids(shelf: &Shelf) -> Vec<u64> {
        shelf.tiles().iter().map(|stack| stack.id).collect()
    }

    /// Forty hats and a crate, and something that this version of the game does not know.
    fn owned() -> Vec<Stack> {
        let hats = (1..=40).map(|id| stack(id, HAT, ""));
        let others = [stack(41, UNKNOWN, ""), stack(42, CRATE, "")];
        hats.chain(others).collect()
    }

    #[test]
    fn a_page_has_24_things() {
        let (art, owned) = (art(), owned());
        let mut shelf = Shelf::default();
        assert_eq!((shelf.pages(), shelf.tiles()), (1, &[][..]));
        shelf.open(&owned, &art);
        assert_eq!(shelf.pages(), 2);
        assert_eq!(ids(&shelf), (1..=24).collect::<Vec<_>>());
        shelf.turn(-1);
        assert_eq!(shelf.page(), 0);
        for _ in 0..2 {
            shelf.turn(1);
            assert_eq!(shelf.page(), 1);
        }
        let last: Vec<u64> = (25..=40).chain([42]).collect();
        assert_eq!(ids(&shelf), last, "nobody knows what the 41st is");
        // Exactly one page is no reason for a second one.
        shelf.open(&owned[..24], &art);
        assert_eq!(shelf.pages(), 1);
    }

    #[test]
    fn every_tab_begins_with_its_first_page() {
        let (art, owned) = (art(), owned());
        let mut shelf = Shelf::default();
        shelf.open(&owned, &art);
        shelf.turn(1);
        // The same tab changes nothing.
        shelf.show(None, &owned, &art);
        assert_eq!(shelf.page(), 1);
        shelf.show(Some(Kind::Box), &owned, &art);
        assert_eq!((shelf.page(), ids(&shelf)), (0, vec![42]));
        shelf.show(Some(Kind::Face), &owned, &art);
        assert_eq!((shelf.pages(), ids(&shelf)), (1, vec![]));

        // Opening the window again shows the same tab from its beginning.
        shelf.show(Some(Kind::Hat), &owned, &art);
        shelf.turn(1);
        shelf.open(&owned, &art);
        assert_eq!((shelf.kind(), shelf.page()), (Some(Kind::Hat), 0));
        // The page stays when Steam answers, unless it is gone.
        shelf.turn(1);
        shelf.refresh(&owned, &art);
        assert_eq!(shelf.page(), 1);
        shelf.refresh(&owned[..3], &art);
        assert_eq!((shelf.page(), ids(&shelf)), (0, vec![1, 2, 3]));
    }

    #[test]
    fn the_rarest_come_first_until_there_is_another_list() {
        let art = art();
        let owned = [
            stack(1, HAT, ""),
            stack(2, HAT, "color:red"),
            stack(3, CRATE, ""),
            stack(4, RARE_HAT, ""),
            stack(5, HAT, "shiny:0.6"),
        ];
        let mut shelf = Shelf::default();
        shelf.open(&owned, &art);
        shelf.sort_by(Order::Rarity, &art);
        // The second one is as rare as the fourth, and the first one as the third.
        assert_eq!(ids(&shelf), [5, 2, 4, 1, 3]);
        // As in the original, the next list is not sorted any more.
        shelf.show(Some(Kind::Hat), &owned, &art);
        assert_eq!(shelf.order(), Order::Rarity);
        assert_eq!(ids(&shelf), [1, 2, 4, 5]);
        shelf.sort_by(Order::Rarity, &art);
        assert_eq!(ids(&shelf), [5, 2, 4, 1]);
        shelf.sort_by(Order::Default, &art);
        assert_eq!(ids(&shelf), [5, 2, 4, 1]);
        shelf.show(None, &owned, &art);
        assert_eq!(ids(&shelf), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn both_windows_have_the_same_tabs() {
        let kinds = |tabs: [Tab; 8]| tabs.map(|(_, kind)| kind.map(|kind| kind as u8));
        let [mut menu, mut game] = [MENU_TABS, GAME_TABS].map(kinds);
        assert_ne!(menu, game);
        menu.sort();
        game.sort();
        assert_eq!(menu, game);
        for (order, name) in Order::ALL {
            assert_eq!(order.name(), name);
        }
    }
}
