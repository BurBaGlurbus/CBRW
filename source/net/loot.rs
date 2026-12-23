//! Items that players have just got, as the others hear of it. Whoever opens a crate sends Steam's
//! signed answer around, and whoever Steam gives something for playing says so in plain words.
//! This program only shows what the others report: it never asks Steam to grant, open, trade or
//! use up anything.

use serde::Deserialize;

/// The original's own values have at most ten letters. A changed host can send anything.
const LONGEST_VALUE: usize = 16;

/// How rare an item is (`CosmeticItem.rarity`).
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Extraordinary,
    Legendary,
    Original,
    Unique,
}

impl Rarity {
    /// `CosmeticItemUtils.GetRarityScore` `0x17AA060`.
    fn score(self) -> i32 {
        match self {
            Self::Common => 1,
            Self::Uncommon => 2,
            Self::Rare => 3,
            Self::Extraordinary => 4,
            Self::Unique => 5,
            Self::Legendary => 6,
            Self::Original => 30,
        }
    }
}

/// An item, and what one copy of it has that others lack (`SteamInventory.CosmeticItem`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Loot {
    /// Which item it is (`CosmeticItem.itemdefid`).
    pub item: i32,
    pub color: Option<String>,
    /// How much it glows, from 0 to 1, as Steam writes it.
    pub shine: Option<String>,
    pub brand: Option<String>,
}

impl Loot {
    /// Takes what the original shows out of the names and values of an item. The first value
    /// counts if a name stands there twice.
    fn new<'a>(item: i32, tags: impl Iterator<Item = (&'a str, &'a str)> + Clone) -> Self {
        let value = |name: &str| {
            let (_, value) = tags.clone().find(|(key, _)| *key == name)?;
            let letters = value.chars().filter(|letter| !letter.is_control());
            let value: String = letters.take(LONGEST_VALUE).collect();
            (!value.is_empty()).then_some(value)
        };
        Self {
            item,
            color: value("color"),
            shine: value("shiny"),
            brand: value("brand"),
        }
    }

    /// Reads the property "tags" that Steam has for an item, as in `color:red;shiny:0.6`
    /// (`SteamInventory.SetAttributes` `0xD945C0`).
    pub fn read(item: i32, tags: &str) -> Self {
        Self::new(item, tags.split(';').filter_map(|tag| tag.split_once(':')))
    }

    /// The same from the pairs of a packet.
    pub fn from_pairs(item: i32, pairs: &[(String, String)]) -> Self {
        Self::new(item, pairs.iter().map(|(name, value)| (&**name, &**value)))
    }

    /// How rare this copy is, all in all (`SteamInventory.CosmeticItem.GetRarity` `0xF77B70`).
    /// The original only tells the others about 3 and more.
    pub fn score(&self, rarity: Rarity) -> i32 {
        let color = self.color.as_deref().map(color_rarity);
        let shine = self.shine.as_deref().map_or(0, shine_score);
        let brand = self.brand.as_deref().map_or(0, brand_score);
        rarity.score() + color.map_or(0, Rarity::score) + shine + brand
    }
}

/// How rare it is that a thing has this colour (`CosmeticItemUtils.HairColorToRarity`
/// `0x17AA410`).
pub fn color_rarity(color: &str) -> Rarity {
    match color {
        "blue" | "green" | "red" => Rarity::Uncommon,
        "orange" | "pink" | "black" => Rarity::Rare,
        "golden" => Rarity::Legendary,
        _ => Rarity::Common,
    }
}

/// `GetRarityScore` for a shine. Nothing below 0.4 counts.
fn shine_score(shine: &str) -> i32 {
    match shine {
        "0.4" | "0.5" => 9,
        "0.6" => 10,
        "0.7" => 11,
        "0.8" => 12,
        "0.9" => 13,
        "1.0" => 14,
        _ => 0,
    }
}

/// `GetRarityScore` for a brand. There is only one.
fn brand_score(brand: &str) -> i32 {
    if brand.eq_ignore_ascii_case("yike") {
        5
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(tags: &[(&str, &str)]) -> Vec<(String, String)> {
        let pairs = tags.iter();
        let pairs = pairs.map(|&(name, value)| (name.to_owned(), value.to_owned()));
        pairs.collect()
    }

    #[test]
    fn steam_and_packets_say_the_same_about_an_item() {
        let loot = Loot::read(200, "color:light blue;shiny:0.6;brand:yike");
        assert_eq!(loot.color.as_deref(), Some("light blue"));
        assert_eq!(loot.shine.as_deref(), Some("0.6"));
        assert_eq!(loot.brand.as_deref(), Some("yike"));
        let said = [
            ("rarity", "Common"),
            ("color", "light blue"),
            ("shiny", "0.6"),
            ("brand", "yike"),
        ];
        assert_eq!(Loot::from_pairs(200, &pairs(&said)), loot);
        // A crate has no properties, and an empty one is none.
        let plain = Loot {
            item: 1000,
            ..Loot::default()
        };
        assert_eq!(Loot::read(1000, ""), plain);
        assert_eq!(Loot::from_pairs(1000, &pairs(&[("color", "")])), plain);
    }

    #[test]
    fn what_a_changed_host_sends_stays_small() {
        let flood = "ab\n".repeat(5000);
        let loot = Loot::from_pairs(-1, &pairs(&[("color", &flood), ("color", "red")]));
        assert_eq!(loot.color, Some("ab".repeat(LONGEST_VALUE / 2)));
        let odd = Loot::read(1, ";;:;color;:red;shiny:\u{7}\u{0}");
        assert_eq!(
            odd,
            Loot {
                item: 1,
                ..Loot::default()
            }
        );
    }

    #[test]
    fn everything_special_makes_an_item_rarer() {
        let score = |tags, rarity| Loot::read(1, tags).score(rarity);
        assert_eq!(score("", Rarity::Common), 1);
        assert_eq!(score("color:brown", Rarity::Common), 2);
        assert_eq!(score("color:octarine", Rarity::Common), 2);
        assert_eq!(score("color:red", Rarity::Common), 3);
        assert_eq!(score("color:black", Rarity::Rare), 6);
        assert_eq!(score("color:golden", Rarity::Common), 7);
        assert_eq!(score("shiny:0.3", Rarity::Uncommon), 2);
        assert_eq!(score("shiny:0.4", Rarity::Uncommon), 11);
        assert_eq!(score("shiny:1.0;brand:Yike", Rarity::Legendary), 25);
        assert_eq!(score("brand:crab", Rarity::Original), 30);
    }
}
