//! What players wear. A player's list of items is signed by Steam. Only Steam can make such a
//! list and read it, so the host and the others pass it on as it is. What stands here is how
//! Steam's answer about a list is understood.

use super::packet::PlayerId;
use super::transport::Link;
use std::collections::HashMap;

/// The places on a player, in the order in which the original asks Steam for this player's own
/// items (`CosmeticsManager.GetCosmetics` `0xFE8A70`).
pub const PLACES: [&str; 6] = ["hair", "hat", "face", "shoes", "top", "backpack"];

/// The longest list that is looked at, in bytes. Nobody wears more than six items.
pub(super) const LONGEST_LIST: usize = 16 * 1024;

/// The items that this player has chosen to wear, by the number that Steam gives every single
/// copy. 0 is nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Choice(pub [u64; PLACES.len()]);

impl Choice {
    /// Reads the choice out of the save of the original, an XML text (`PlayerSave`).
    pub fn read(save: &str) -> Self {
        let number = |place: &str| -> Option<u64> {
            let (_, after) = save.split_once(&format!("<{place}>"))?;
            let (number, _) = after.split_once('<')?;
            number.trim().parse().ok()
        };
        Self(PLACES.map(|place| number(place).unwrap_or(0)))
    }

    pub fn is_empty(&self) -> bool {
        self.0 == [0; PLACES.len()]
    }
}

/// An item on a player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worn {
    /// Which item it is (`CosmeticItem.itemdefid`).
    pub item: i32,
    pub look: Look,
}

/// How one copy of an item differs from the others (`OnlinePlayerCosmetics.ApplyProperties`
/// `0xFA6120`). Colours are red, green and blue as they are written.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Look {
    pub color: Option<[f32; 3]>,
    pub gloss: Option<f32>,
    pub glow: Option<[f32; 3]>,
    /// It carries the logo of a brand.
    pub has_brand: bool,
}

/// `Material.SetFloat("_Glossiness")` for whatever is golden.
const GOLDEN_GLOSS: f32 = 0.9;
/// `OnlinePlayerCosmetics.maxShineVal`: how bright an item with the shine 1 glows.
const FULL_SHINE: f32 = 4.0;

/// The colour of an item and that of its glow (`CosmeticItemUtils.GetHairColorString`
/// `0x17A9A80` and `GetEmissiveColor` `0x17A95F0`). A name that the original does not know is
/// blue, but glows in brown.
fn dye(name: &str) -> [u32; 2] {
    match name {
        "brown" => [0x824E31, 0x6F220F],
        "blond" => [0xD0D469, 0xBF8614],
        "gray" => [0xBCBCBC, 0x692DBF],
        "light blue" => [0x5BC3DE, 0x0166BF],
        "creme" => [0xD3E587, 0x2C3B08],
        "blue" => [0x2589EA, 0x0121BF],
        "green" => [0x14C63B, 0x02900B],
        "red" => [0xD21917, 0xBF0101],
        "orange" => [0xFF6900, 0xBF0601],
        "pink" => [0xE51B93, 0xC8034A],
        "black" => [0x0A0A0A, 0x0D01FF],
        "golden" => [0xFFD400, 0xBF8401],
        _ => [0x2589EA, 0x541E0E],
    }
}

fn parts(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| (color >> shift & 0xFF) as f32 / 255.0)
}

/// Red, green and blue of a colour that an item can have, as they are written.
pub fn paint(color: &str) -> [f32; 3] {
    let [paint, _] = dye(color);
    parts(paint)
}

impl Look {
    /// Reads the property "tags" of an item: names and values, as in `color:red;shiny:0.6`
    /// (`SteamInventory.SetAttributes` `0xD945C0`).
    pub fn read(tags: &str) -> Self {
        let value = |name: &str| {
            let mut tags = tags.split(';').filter_map(|tag| tag.split_once(':'));
            tags.find_map(|(key, value)| (key == name).then_some(value))
        };
        let color = value("color");
        let [paint, glow] = dye(color.unwrap_or_default()).map(parts);
        let shine = value("shiny").and_then(|shine| shine.trim().parse::<f32>().ok());
        let shine = shine.filter(|shine| shine.is_finite());
        Self {
            color: color.map(|_| paint),
            gloss: (color == Some("golden")).then_some(GOLDEN_GLOSS),
            glow: shine.map(|shine| glow.map(|part| part * shine * FULL_SHINE)),
            has_brand: value("brand").is_some_and(|brand| !brand.is_empty()),
        }
    }
}

/// What everybody in the lobby wears, as far as Steam has read it
/// (`SteamInventory.otherPlayerInventories`).
#[derive(Default)]
pub struct Outfits {
    /// The last list of every player. The host sends all of them again with every map, and Steam
    /// need not read them twice. Without an answer they are forgotten and asked about again.
    lists: HashMap<PlayerId, Vec<u8>>,
    known: HashMap<PlayerId, Vec<Worn>>,
}

impl Outfits {
    /// `None` as long as nobody knows what this player wears.
    pub fn of(&self, player: PlayerId) -> Option<&[Worn]> {
        self.known.get(&player).map(Vec::as_slice)
    }

    /// The host has passed on the list of a player. An empty one says nothing.
    pub fn hear(&mut self, link: &mut dyn Link, player: PlayerId, list: Vec<u8>) {
        let is_new = self.lists.get(&player) != Some(&list);
        if is_new && (1..=LONGEST_LIST).contains(&list.len()) {
            self.lists.insert(player, list.clone());
            link.read_outfit(player, list);
        }
    }

    /// Takes over what Steam has read. Whoever left in the meantime is not known any more.
    pub fn update(&mut self, link: &mut dyn Link, is_member: impl Fn(PlayerId) -> bool) {
        for (player, items) in link.outfits() {
            if let Some(items) = items.filter(|_| is_member(player)) {
                self.known.insert(player, items);
            } else {
                self.lists.remove(&player);
            }
        }
    }

    /// This player has left the lobby.
    pub fn forget(&mut self, player: PlayerId) {
        self.lists.remove(&player);
        self.known.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::super::transport::{MemoryLobby, signed};
    use super::*;

    const ANN: PlayerId = 2;
    const BOB: PlayerId = 3;

    #[test]
    fn players_are_dressed_when_their_inventory_is_known() {
        let mut link = MemoryLobby::new().join(1, "Me");
        let mut outfits = Outfits::default();
        let mut hear = |outfits: &mut Outfits, player: PlayerId, list: Vec<u8>| {
            outfits.hear(&mut link, player, list);
            outfits.update(&mut link, |player| player == ANN);
        };
        assert_eq!(outfits.of(ANN), None);
        hear(&mut outfits, ANN, Vec::new());
        assert_eq!(outfits.of(ANN), None);

        let list = signed(ANN, &[(200, "color:red"), (600, "")]);
        let look = Look::read;
        let clothes = [(200, look("color:red")), (600, look(""))];
        let clothes = clothes.map(|(item, look)| Worn { item, look });
        hear(&mut outfits, ANN, list.clone());
        assert_eq!(outfits.of(ANN), Some(&clothes[..]));
        // Nobody can show the items of somebody else, and nonsense changes nothing.
        hear(&mut outfits, ANN, signed(BOB, &[(216, "")]));
        hear(&mut outfits, ANN, vec![1, 2, 3]);
        assert_eq!(outfits.of(ANN), Some(&clothes[..]));
        // Whoever has put everything off is dressed, too.
        hear(&mut outfits, ANN, signed(ANN, &[]));
        assert_eq!(outfits.of(ANN), Some(&[][..]));

        outfits.forget(ANN);
        assert_eq!(outfits.of(ANN), None);
        hear(&mut outfits, ANN, list);
        assert_eq!(outfits.of(ANN), Some(&clothes[..]));
        hear(&mut outfits, BOB, signed(BOB, &[]));
        assert_eq!(outfits.of(BOB), None, "they are gone");
    }

    #[test]
    fn a_list_without_an_answer_is_read_again() {
        let mut link = MemoryLobby::new().join(1, "Me");
        let mut outfits = Outfits::default();
        let list = signed(ANN, &[(200, "")]);
        // She has just left, and comes back with the same clothes.
        outfits.hear(&mut link, ANN, list.clone());
        outfits.update(&mut link, |_| false);
        assert_eq!(outfits.of(ANN), None);
        outfits.hear(&mut link, ANN, list);
        outfits.update(&mut link, |_| true);
        assert_eq!(outfits.of(ANN).map(<[Worn]>::len), Some(1));
    }

    #[test]
    fn a_list_that_nobody_can_have_is_not_read() {
        let mut link = MemoryLobby::new().join(1, "Me");
        let mut outfits = Outfits::default();
        outfits.hear(&mut link, ANN, vec![b'2'; LONGEST_LIST + 1]);
        outfits.hear(&mut link, BOB, Vec::new());
        assert!(outfits.lists.is_empty());
    }

    #[test]
    fn the_choice_is_read_from_the_save_of_the_original() {
        let save = "<PlayerSave>\r\n  <hairDefId>4</hairDefId>\r\n  <hatDefId>0</hatDefId>\r\n  \
                    <hair>76561198000000001</hair>\r\n  <face>0</face>\r\n  <hat>12</hat>\r\n  \
                    <shoes>x</shoes>\r\n  <top>7</top>\r\n</PlayerSave>";
        let choice = Choice::read(save);
        assert_eq!(choice, Choice([76_561_198_000_000_001, 12, 0, 0, 7, 0]));
        assert!(!choice.is_empty());
        assert!(Choice::read("").is_empty());
    }

    #[test]
    fn tags_say_how_an_item_looks() {
        assert_eq!(Look::read(""), Look::default());
        assert_eq!(Look::read("rarity:rare"), Look::default());

        let red = Look::read("color:red;shiny:0.5;brand:yike");
        assert_eq!(
            red.color,
            Some([210.0, 25.0, 23.0].map(|part| part / 255.0))
        );
        let glow = red.glow.unwrap();
        assert!((glow[0] - 191.0 / 255.0 * 2.0).abs() < 1e-6, "{glow:?}");
        assert!(red.has_brand);
        assert_eq!(red.gloss, None);

        assert_eq!(Look::read("color:golden").gloss, Some(0.9));
        assert!(!Look::read("brand:").has_brand);
    }

    #[test]
    fn unknown_or_broken_tags_do_no_harm() {
        let odd = Look::read("color:octarine;shiny:very;;:;brand");
        assert_eq!(odd.color, Look::read("color:blue").color);
        assert_eq!(odd.glow, None);
        assert!(!odd.has_brand);
        assert_eq!(Look::read("shiny:inf").glow, None);
        // Without a colour, the shine is that of an unknown one.
        let glow = Look::read("shiny:0.25").glow.unwrap();
        assert_eq!(glow, [84.0, 30.0, 14.0].map(|part| part / 255.0));
    }
}
