//! What this player has chosen to wear (`CosmeticsManager`), and the rules for it.
//!
//! The original keeps the choice in its save, which this program only reads. What the player
//! chooses here goes into a file of this program. As long as there is no such file, the choice of
//! the original counts, also when it changes there.

use super::outfit::{Choice, Look, Worn};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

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

    /// The field of the original's save (`PlayerSave`), and of the own file.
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

/// What kind of thing something is (`CosmeticItem.type`).
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Hair,
    Hat,
    Face,
    Shoes,
    /// Nothing in the game is of this kind.
    Other,
    Box,
    Top,
    Backpack,
    Rags,
}

impl Kind {
    /// Where it is worn, or `None` for what nobody can wear.
    pub fn place(self) -> Option<Place> {
        match self {
            Self::Hair => Some(Place::Hair),
            Self::Hat => Some(Place::Hat),
            Self::Face => Some(Place::Face),
            Self::Shoes => Some(Place::Shoes),
            Self::Top => Some(Place::Top),
            Self::Backpack => Some(Place::Backpack),
            Self::Other | Self::Box | Self::Rags => None,
        }
    }
}

/// The hair and the top of everybody who has chosen none (`CosmeticsManager.Start` `0xFEA150`).
/// Steam does not list them.
pub const USUAL: [i32; 2] = [1, 0];

/// Things of the same kind that somebody owns (`SteamItemDetails_t`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stack {
    /// The number that Steam gives every single one, or 0 for the [`USUAL`] ones.
    pub id: u64,
    /// Which item it is (`CosmeticItem.itemdefid`).
    pub item: i32,
    pub count: u32,
    /// How it differs from others of its kind, as in `color:red;shiny:0.6`.
    pub tags: String,
}

/// The copy of an item that is worn.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Chosen {
    pub id: u64,
    /// As in [`Stack`], or 0 if only Steam knows that.
    pub item: i32,
    /// As in [`Stack`], and empty until Steam has said it.
    pub tags: String,
}

/// What this player has chosen to wear. There is room for one thing at every place.
#[derive(Resource, Debug, Clone, PartialEq, Eq, Default)]
pub struct Wardrobe {
    worn: BTreeMap<Place, Chosen>,
    /// The player has chosen something with this program, so that the choice of the original does
    /// not count any more.
    is_own: bool,
    /// Copies that Steam does not name any more. The original then empties their places in its
    /// save. This program only reads that save, which goes on naming them until the original
    /// starts the next time.
    gone: BTreeSet<u64>,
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
            ..Self::default()
        }
    }

    /// Reads the own file. `None`: there is no such file, so that the original's choice counts.
    pub fn read_file(path: &Path) -> io::Result<Option<Self>> {
        match fs::read(path) {
            Ok(text) => Ok(Some(Self::read(&text)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// A place that cannot be read is empty, and one with an unknown name is left out.
    fn read(text: &[u8]) -> serde_json::Result<Self> {
        let file: BTreeMap<String, Value> = serde_json::from_slice(text)?;
        let places = Place::ALL.into_iter().filter_map(|place| {
            let chosen = Chosen::deserialize(file.get(place.field())?).ok()?;
            (chosen.id != 0).then_some((place, chosen))
        });
        Ok(Self {
            worn: places.collect(),
            is_own: true,
            ..Self::default()
        })
    }

    /// Writes the own file, unless the player has not chosen anything here. A file that cannot be
    /// read stays beside the new one.
    pub fn write_file(&self, path: &Path) -> io::Result<()> {
        if !self.is_own {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if Self::read_file(path).is_err() {
            let copy = path.with_extension("unreadable.json");
            fs::copy(path, &copy)?;
            warn!("What could not be read is in {} now", copy.display());
        }
        let places = self.worn.iter();
        let places: BTreeMap<&str, &Chosen> = places
            .map(|(place, chosen)| (place.field(), chosen))
            .collect();
        fs::write(path, serde_json::to_string_pretty(&places)?)
    }

    /// Deletes the own file, so that what has been chosen here does not count any more.
    pub fn forget(&mut self, path: &Path) -> io::Result<()> {
        if let Err(error) = fs::remove_file(path)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        self.is_own = false;
        Ok(())
    }

    /// Takes over what has been read. The choice of the original only counts as long as this
    /// player has not chosen anything here. What Steam has already said stays known: how the same
    /// copies look, and which ones are gone.
    pub fn follow(&mut self, read: Self) {
        if self.is_own && !read.is_own {
            return;
        }
        self.is_own = read.is_own;
        let known = std::mem::replace(&mut self.worn, read.worn);
        self.worn
            .retain(|_, chosen| !self.gone.contains(&chosen.id));
        for (place, chosen) in &mut self.worn {
            if let Some(known) = known.get(place).filter(|known| known.id == chosen.id) {
                *chosen = known.clone();
            }
        }
    }

    /// `GeneralUiInventory.EquipItem` `0xAE9510`: whatever is worn at the same place goes.
    pub fn wear(&mut self, place: Place, stack: &Stack) {
        self.is_own = true;
        self.worn.insert(place, Chosen::from(stack));
    }

    /// `GeneralUiInventory.UnEquip` `0xAF6EB0`.
    pub fn take_off(&mut self, place: Place) {
        self.is_own = true;
        self.worn.remove(&place);
    }

    /// `CosmeticsManager.IsItemEquipped` `0xFE9BA0`, and for the [`USUAL`] things whether nothing
    /// else has been chosen.
    pub fn is_worn(&self, place: Place, id: u64) -> bool {
        self.worn.get(&place).map_or(0, |chosen| chosen.id) == id
    }

    /// Steam has named everything that this player owns (`CosmeticsManager.InventoryUpdated`
    /// `0xFE9190`). What is gone cannot be worn any more, and the rest may look different.
    pub fn compare(&mut self, owned: &[Stack]) {
        let find = |id: u64| owned.iter().find(|stack| stack.id == id);
        self.gone.retain(|&id| find(id).is_none());
        self.worn.retain(|_, chosen| {
            if let Some(stack) = find(chosen.id) {
                *chosen = Chosen::from(stack);
                return true;
            }
            self.gone.insert(chosen.id);
            false
        });
    }

    /// The copies that Steam is asked about.
    pub fn choice(&self) -> Choice {
        Choice(Place::ALL.map(|place| self.worn.get(&place).map_or(0, |chosen| chosen.id)))
    }

    /// Everything that is worn.
    pub fn chosen(&self) -> impl Iterator<Item = (Place, &Chosen)> {
        self.worn.iter().map(|(place, chosen)| (*place, chosen))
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

impl From<&Stack> for Chosen {
    fn from(stack: &Stack) -> Self {
        Self {
            id: stack.id,
            item: stack.item,
            tags: stack.tags.clone(),
        }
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

    fn stack(id: u64, item: i32, tags: &str) -> Stack {
        Stack {
            id,
            item,
            count: 1,
            tags: tags.into(),
        }
    }

    fn items(wardrobe: &Wardrobe) -> Vec<i32> {
        wardrobe.worn().iter().map(|worn| worn.item).collect()
    }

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
        assert_eq!(items(&wardrobe), [4, 0, 0]);

        let nothing = Wardrobe::read_save("");
        assert!(nothing.choice().is_empty());
        assert!(nothing.worn().is_empty());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "reads the save of the original"]
    fn the_save_of_the_original_is_found() {
        let wardrobe = Wardrobe::read_save(&original_save().unwrap());
        let items = items(&wardrobe);
        println!("{} of its places are filled, with {items:?}", items.len());
        // Where the save names a copy, it also names its item.
        assert!(!items.contains(&0));
    }

    #[test]
    fn one_thing_is_worn_at_every_place() {
        let mut wardrobe = Wardrobe::default();
        wardrobe.wear(Place::Hat, &stack(5, 200, "color:red"));
        wardrobe.wear(Place::Hair, &stack(6, 4, ""));
        assert!(wardrobe.is_worn(Place::Hat, 5) && wardrobe.is_worn(Place::Hair, 6));
        // The other hat goes, the hair stays.
        wardrobe.wear(Place::Hat, &stack(7, 205, ""));
        assert!(!wardrobe.is_worn(Place::Hat, 5));
        assert_eq!(wardrobe.choice(), Choice([6, 7, 0, 0, 0, 0]));
        assert_eq!(items(&wardrobe), [4, 205]);

        wardrobe.take_off(Place::Hair);
        assert_eq!(wardrobe.choice(), Choice([0, 7, 0, 0, 0, 0]));
        wardrobe.take_off(Place::Backpack);
        assert_eq!(wardrobe.choice(), Choice([0, 7, 0, 0, 0, 0]));
    }

    #[test]
    fn the_usual_things_are_worn_when_nothing_else_is() {
        let [hair, _] = USUAL.map(|item| stack(0, item, ""));
        let mut wardrobe = Wardrobe::default();
        assert!(wardrobe.is_worn(Place::Hair, hair.id));
        wardrobe.wear(Place::Hair, &stack(6, 4, ""));
        assert!(!wardrobe.is_worn(Place::Hair, hair.id));
        wardrobe.wear(Place::Hair, &hair);
        assert!(wardrobe.is_worn(Place::Hair, hair.id));
        // Steam need not be asked about them.
        assert!(wardrobe.choice().is_empty());
    }

    #[test]
    fn what_is_gone_is_not_worn_any_more() {
        let save = "<hat>5</hat><hatDefId>200</hatDefId><face>8</face><faceDefId>400</faceDefId>";
        let mut wardrobe = Wardrobe::read_save(save);
        // Another copy of the same glasses does not count.
        let owned = [stack(5, 200, "color:red"), stack(9, 400, "")];
        wardrobe.compare(&owned);
        assert_eq!(wardrobe.choice(), Choice([0, 5, 0, 0, 0, 0]));
        // Steam has also said how the hat looks.
        let red = Look::read("color:red");
        assert_eq!(
            wardrobe.worn(),
            [Worn {
                item: 200,
                look: red
            }]
        );
    }

    #[test]
    fn the_choice_of_the_original_counts_until_there_is_an_own_one() {
        let save = |hat: u64, shoes: u64| {
            let save = format!("<hat>{hat}</hat><hatDefId>200</hatDefId><shoes>{shoes}</shoes>");
            Wardrobe::read_save(&save)
        };
        let mut wardrobe = Wardrobe::default();
        wardrobe.follow(save(5, 6));
        wardrobe.compare(&[stack(5, 200, "color:red"), stack(6, 600, "")]);
        // Other shoes have been put on in the original, and the hat keeps its colour.
        wardrobe.follow(save(5, 7));
        assert_eq!(wardrobe.choice(), Choice([0, 5, 0, 7, 0, 0]));
        assert_eq!(wardrobe.worn()[0].look, Look::read("color:red"));

        // The hat has been sold. The save goes on naming it, but it does not come back.
        wardrobe.compare(&[stack(7, 600, "")]);
        wardrobe.follow(save(5, 7));
        assert_eq!(wardrobe.choice(), Choice([0, 0, 0, 7, 0, 0]));
        // Another hat has been put on in the original, and Steam has not been asked since.
        wardrobe.follow(save(8, 7));
        assert_eq!(wardrobe.choice(), Choice([0, 8, 0, 7, 0, 0]));
        // What Steam names again counts again.
        wardrobe.compare(&[stack(5, 200, ""), stack(7, 600, "")]);
        wardrobe.follow(save(5, 7));
        assert_eq!(wardrobe.choice(), Choice([0, 5, 0, 7, 0, 0]));

        wardrobe.take_off(Place::Shoes);
        wardrobe.follow(save(8, 7));
        assert_eq!(wardrobe.choice(), Choice([0, 5, 0, 0, 0, 0]));
    }

    #[test]
    fn the_own_file_keeps_the_choice() {
        let folder = std::env::temp_dir().join(format!("cbrw-wardrobe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let path = folder.join("wardrobe.json");
        assert_eq!(Wardrobe::read_file(&path).unwrap(), None);
        // The original's choice is not copied into it.
        let original = Wardrobe::read_save("<hat>5</hat>");
        original.write_file(&path).unwrap();
        assert!(!path.exists());

        let mut wardrobe = original;
        let id = 0x0102_0304_0506_0708;
        wardrobe.wear(Place::Shoes, &stack(id, 600, "color:light blue;shiny:0.5"));
        wardrobe.write_file(&path).unwrap();
        assert_eq!(Wardrobe::read_file(&path).unwrap(), Some(wardrobe));

        // Files that are older or newer than this program, or written by hand.
        let read = |text: &str| Wardrobe::read(text.as_bytes()).unwrap().choice();
        assert_eq!(read("{}"), Choice::default());
        assert_eq!(read(r#"{"hat": {"id": 4}}"#), Choice([0, 4, 0, 0, 0, 0]));
        let odd = r#"{"hat": 3, "gloves": {"id": 1}, "face": {"id": 2, "size": 9}}"#;
        assert_eq!(read(odd), Choice([0, 0, 2, 0, 0, 0]));

        fs::write(&path, "nonsense").unwrap();
        assert!(Wardrobe::read_file(&path).is_err());
        let mut wardrobe = Wardrobe::default();
        wardrobe.take_off(Place::Hat);
        wardrobe.write_file(&path).unwrap();
        // Nothing at all is a choice, too.
        assert_eq!(Wardrobe::read_file(&path).unwrap(), Some(wardrobe));
        let copy = fs::read(folder.join("wardrobe.unreadable.json")).unwrap();
        assert_eq!(copy, b"nonsense");

        // Without a file the original's choice counts again.
        let mut wardrobe = Wardrobe::default();
        wardrobe.wear(Place::Hat, &stack(5, 200, ""));
        wardrobe.forget(&path).unwrap();
        wardrobe.write_file(&path).unwrap();
        assert!(!path.exists());
        wardrobe.follow(Wardrobe::read_save("<hat>8</hat>"));
        assert_eq!(wardrobe.choice(), Choice([0, 8, 0, 0, 0, 0]));
        wardrobe.forget(&path).unwrap();
        fs::remove_dir_all(folder).unwrap();
    }
}
