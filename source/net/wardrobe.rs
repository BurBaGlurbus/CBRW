//! What this player has chosen to wear (`CosmeticsManager`). The original keeps the choice in its
//! save, which this program only reads.

use super::outfit::{Choice, Look, Worn};
use bevy::prelude::*;
use std::collections::BTreeMap;

/// Where something is worn (`CosmeticItem.type`), in the order in which the original asks Steam
/// for this player's own items (`CosmeticsManager.GetCosmetics` `0xFE8A70`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Hair,
    Hat,
    Face,
    Shoes,
    Top,
    Backpack,
}

impl Place {
    pub const ALL: [Self; 6] = [
        Self::Hair,
        Self::Hat,
        Self::Face,
        Self::Shoes,
        Self::Top,
        Self::Backpack,
    ];

    /// The field of the original's save (`PlayerSave`).
    fn field(self) -> &'static str {
        match self {
            Self::Hair => "hair",
            Self::Hat => "hat",
            Self::Face => "face",
            Self::Shoes => "shoes",
            Self::Top => "top",
            Self::Backpack => "backpack",
        }
    }
}

/// The copy of an item that is worn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// The number that Steam gives every single copy.
    pub id: u64,
    /// Which item it is (`CosmeticItem.itemdefid`), or 0 if only Steam knows that.
    pub item: i32,
    /// How this copy differs from others, as in `color:red;shiny:0.6`.
    pub tags: String,
}

/// What this player has chosen to wear. There is room for one thing at every place.
#[derive(Resource, Debug, Clone, PartialEq, Eq, Default)]
pub struct Wardrobe {
    worn: BTreeMap<Place, Chosen>,
}

impl Wardrobe {
    /// Reads the save of the original, an XML text. Besides the copies it names their items, so
    /// that they can be shown before Steam has said anything. Only their colours are missing.
    pub fn read_save(save: &str) -> Self {
        let number = |field: &str| -> Option<u64> {
            let (_, after) = save.split_once(&format!("<{field}>"))?;
            let (number, _) = after.split_once('<')?;
            number.trim().parse().ok()
        };
        let places = Place::ALL.into_iter().filter_map(|place| {
            let field = place.field();
            let id = number(field).filter(|&id| id != 0)?;
            let item = number(&format!("{field}DefId"));
            let chosen = Chosen {
                id,
                item: item.and_then(|item| item.try_into().ok()).unwrap_or(0),
                tags: String::new(),
            };
            Some((place, chosen))
        });
        Self {
            worn: places.collect(),
        }
    }

    /// The copies that Steam is asked about.
    pub fn choice(&self) -> Choice {
        Choice(Place::ALL.map(|place| self.worn.get(&place).map_or(0, |chosen| chosen.id)))
    }

    /// How that looks.
    pub fn worn(&self) -> Vec<Worn> {
        let worn = self.worn.values().map(|chosen| Worn {
            item: chosen.item,
            look: Look::read(&chosen.tags),
        });
        worn.collect()
    }
}

/// The save of the original. Unity keeps it in the registry, as a text with a zero at its end.
#[cfg(windows)]
pub fn original_save() -> Option<String> {
    use std::{ffi::c_void, ptr::null_mut};

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: *mut c_void,
            path: *const u16,
            name: *const u16,
            wanted: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }
    /// `HKEY_CURRENT_USER`, `RRF_RT_REG_BINARY` and `ERROR_SUCCESS`.
    const CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const BYTES: u32 = 0x8;
    const FOUND: i32 = 0;

    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let path = wide(r"Software\Dani\Crab Game");
    let name = wide("save_h2088338340");
    let read = |data: *mut c_void, size: &mut u32| {
        // SAFETY: both texts end with a zero, and Windows writes at most `size` bytes.
        unsafe {
            RegGetValueW(
                CURRENT_USER as *mut c_void,
                path.as_ptr(),
                name.as_ptr(),
                BYTES,
                null_mut(),
                data,
                size,
            )
        }
    };
    let mut size = 0;
    if read(null_mut(), &mut size) != FOUND {
        return None;
    }
    let mut save = vec![0_u8; size as usize];
    let is_read = read(save.as_mut_ptr().cast(), &mut size) == FOUND;
    is_read.then(|| String::from_utf8_lossy(&save).into_owned())
}

#[cfg(not(windows))]
pub fn original_save() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_read_from_the_save_of_the_original() {
        let save = "<PlayerSave>\r\n  <hairDefId>4</hairDefId>\r\n  <hatDefId>0</hatDefId>\r\n  \
                    <hair>76561198000000001</hair>\r\n  <face>0</face>\r\n  <hat>12</hat>\r\n  \
                    <shoes>x</shoes>\r\n  <top>7</top>\r\n</PlayerSave>";
        let wardrobe = Wardrobe::read_save(save);
        let choice = Choice([76_561_198_000_000_001, 12, 0, 0, 7, 0]);
        assert_eq!(wardrobe.choice(), choice);
        assert!(!choice.is_empty());
        // The save does not know which items the others are.
        let items: Vec<i32> = wardrobe.worn().iter().map(|worn| worn.item).collect();
        assert_eq!(items, [4, 0, 0]);

        let nothing = Wardrobe::read_save("");
        assert!(nothing.choice().is_empty());
        assert!(nothing.worn().is_empty());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "reads the save of the original"]
    fn the_save_of_the_original_is_found() {
        let wardrobe = Wardrobe::read_save(&original_save().unwrap());
        let items: Vec<i32> = wardrobe.worn().iter().map(|worn| worn.item).collect();
        println!("{} of its places are filled, with {items:?}", items.len());
        // Where the save names a copy, it also names its item.
        assert!(!items.contains(&0));
    }
}
