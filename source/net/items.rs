//! The items of Crab Game (`ItemManager`, `ItemData`). `ItemManager` numbers them at startup
//! in the order of the game's resources, so these are list positions like the maps.

/// Places in a player's inventory.
pub const SLOTS: usize = 4;

/// Where an item is carried (`ItemData.ItemType`, `PlayerInventory.GetSlot` `0x101A060`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Primary,
    Secondary,
    Melee,
    Throwable,
    /// Fits nowhere: the original stops working through its packets when somebody picks such
    /// an item up (`FindAvailableSlot` `0x1019CA0`).
    Other,
}

impl Slot {
    /// The place in the inventory.
    pub fn index(self) -> Option<usize> {
        (self != Self::Other).then_some(self as usize)
    }
}

/// One kind of item (`ItemData` and its `GunComponent`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Item {
    pub name: &'static str,
    pub slot: Slot,
    /// Shots in a full magazine; 0 for items that need no ammunition.
    pub ammo: i32,
    /// `maxDamage`. Every hit counts in full, whatever the attacker says and however far the
    /// shot went (`GameManager.PlayerTookDamage` `0xE29340`).
    pub damage: i32,
    /// `minDamage`, and the distances between which the damage falls to it. Only the number
    /// that the attacker sees depends on them.
    pub least_damage: i32,
    pub falloff: [f32; 2],
    /// `pushOtherForce`: the speed that a hit gives its victim.
    pub push: f32,
    /// `rpm`: how often the item can be used in a minute.
    pub uses_per_minute: f32,
    /// Degrees that a shot throws the view up.
    pub recoil: f32,
    /// `cameraShake`: how strongly the camera shakes with every use.
    pub shake: f32,
    /// `pushSelfForce`: the speed that a shot gives its shooter. Only guns do that.
    pub push_self: f32,
    /// `sphereRadius`: how far from its way a bullet still finds a body.
    pub width: f32,
}

impl Item {
    /// Seconds between two uses.
    pub fn period(&self) -> f64 {
        60.0 / f64::from(self.uses_per_minute)
    }

    /// How far a bullet or a blade reaches (`GetMaxBulletDistance` `0x105D880`).
    pub fn reach(&self) -> f32 {
        self.falloff[1]
    }

    /// The damage that the attacker sees (`GunComponent.GetDamage` `0x105D710`).
    pub fn damage_at(&self, distance: f32) -> i32 {
        let [near, far] = self.falloff;
        if distance < near {
            return self.damage;
        }
        if distance > far {
            return self.least_damage;
        }
        let way = (distance - near) / (far - near).max(f32::EPSILON);
        self.damage - (way * (self.damage - self.least_damage) as f32) as i32
    }
}

/// An item in somebody's inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldItem {
    /// Number in [`ITEMS`].
    pub item: i32,
    /// The host's number for this one object.
    pub object: i32,
    pub ammo: i32,
}

/// What a player carries: one item for each [`Slot`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Inventory {
    slots: [Option<HeldItem>; SLOTS],
}

impl Inventory {
    /// Puts an item into its slot and returns what was there (`Client.AddItem` `0xD36E20`).
    pub fn add(&mut self, new: HeldItem) -> Option<HeldItem> {
        self.slots[item(new.item)?.slot.index()?].replace(new)
    }

    pub fn get(&self, slot: usize) -> Option<HeldItem> {
        *self.slots.get(slot)?
    }

    pub fn holds(&self, item: i32, object: i32) -> bool {
        self.slots
            .iter()
            .flatten()
            .any(|held| held.item == item && held.object == object)
    }

    pub fn holds_kind(&self, item: i32) -> bool {
        self.slots.iter().flatten().any(|held| held.item == item)
    }

    /// Takes the first item that fits.
    pub fn take(&mut self, wanted: impl Fn(&HeldItem) -> bool) -> Option<HeldItem> {
        self.slots
            .iter_mut()
            .find(|slot| slot.as_ref().is_some_and(&wanted))?
            .take()
    }

    pub fn take_everything(&mut self) -> Vec<HeldItem> {
        self.slots.iter_mut().filter_map(Option::take).collect()
    }
}

pub const RIFLE: i32 = 0;
pub const PISTOL: i32 = 1;
pub const REVOLVER: i32 = 2;
pub const DOUBLE_BARREL: i32 = 3;
pub const BAT: i32 = 4;
pub const BOMB: i32 = 5;
pub const KATANA: i32 = 6;
pub const KNIFE: i32 = 7;
pub const PIPE: i32 = 8;
pub const SNOWBALL: i32 = 9;
pub const STICK: i32 = 10;

const fn item_data(name: &'static str, slot: Slot, ammo: i32, uses_per_minute: f32) -> Item {
    Item {
        name,
        slot,
        ammo,
        damage: 0,
        push: 0.0,
        least_damage: 0,
        falloff: [0.0; 2],
        uses_per_minute,
        recoil: 0.0,
        shake: 1.0,
        push_self: 0.0,
        width: 0.0,
    }
}

impl Item {
    /// Highest and lowest damage, push and the distances of the falloff.
    const fn hits(self, damage: [i32; 2], push: f32, falloff: [f32; 2]) -> Self {
        Self {
            damage: damage[0],
            least_damage: damage[1],
            push,
            falloff,
            ..self
        }
    }

    const fn kicks(self, recoil: f32) -> Self {
        Self { recoil, ..self }
    }

    const fn shakes(self, shake: f32) -> Self {
        Self { shake, ..self }
    }

    const fn throws_back(self, push_self: f32) -> Self {
        Self { push_self, ..self }
    }

    const fn wide(self, width: f32) -> Self {
        Self { width, ..self }
    }
}

/// Every item, indexed by its network number.
pub const ITEMS: [Item; 14] = [
    item_data("Rifle", Slot::Primary, 30, 600.0)
        .hits([20, 10], 10.0, [20.0, 100.0])
        .kicks(10.0),
    item_data("Pistol", Slot::Secondary, 12, 400.0)
        .hits([15, 8], 5.0, [15.0, 80.0])
        .kicks(6.0),
    item_data("Revolver", Slot::Secondary, 6, 200.0)
        .hits([0, 0], 8.0, [999.0, 999.0])
        .kicks(40.0)
        .shakes(7.0)
        .throws_back(8.0)
        .wide(0.7),
    item_data("Double Barrel", Slot::Primary, 2, 150.0)
        .hits([100, 0], 10.0, [3.0, 15.0])
        .kicks(35.0)
        .shakes(4.0)
        .throws_back(100.0),
    item_data("Bat", Slot::Melee, 0, 60.0).hits([12, 12], 41.0, [3.0, 3.0]),
    item_data("Bomb", Slot::Melee, 0, 80.0).hits([0, 0], 20.0, [2.0, 2.0]),
    item_data("Katana", Slot::Melee, 0, 80.0).hits([18, 18], 15.0, [4.0, 4.0]),
    item_data("Knife", Slot::Melee, 0, 80.0).hits([12, 12], 10.0, [2.0, 2.0]),
    item_data("Pipe", Slot::Melee, 0, 50.0).hits([20, 20], 25.0, [4.0, 4.0]),
    item_data("Snowball", Slot::Throwable, 1, 60.0)
        .hits([13, 13], 10.0, [3.0, 3.0])
        .shakes(1.4),
    item_data("Stick", Slot::Melee, 0, 90.0).hits([0, 0], 20.0, [3.0, 3.0]),
    // These have no `GunComponent`: nobody can be hit with them.
    item_data("Milk", Slot::Other, 0, 60.0),
    item_data("PizzaSteve", Slot::Other, 0, 60.0),
    item_data("Grenade", Slot::Throwable, 0, 60.0),
];

/// The item with this network number.
pub fn item(number: i32) -> Option<Item> {
    ITEMS.get(usize::try_from(number).ok()?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(item: i32, object: i32) -> HeldItem {
        HeldItem {
            item,
            object,
            ammo: 0,
        }
    }

    #[test]
    fn bullets_get_weaker_with_the_distance() {
        let pistol = ITEMS[PISTOL as usize];
        let damage = [0.0, 15.0, 47.5, 80.0, 90.0].map(|distance| pistol.damage_at(distance));
        assert_eq!(damage, [15, 15, 12, 8, 8]);
        let bat = ITEMS[BAT as usize];
        assert_eq!((bat.damage_at(1.0), bat.damage_at(3.0)), (12, 12));
    }

    #[test]
    fn items_of_one_kind_replace_each_other() {
        let mut inventory = Inventory::default();
        assert_eq!(inventory.add(held(BAT, 5)), None);
        assert_eq!(inventory.add(held(SNOWBALL, 6)), None);
        assert_eq!(inventory.add(held(STICK, 7)), Some(held(BAT, 5)));
        assert!(inventory.holds(STICK, 7) && !inventory.holds(STICK, 5));
        assert!(inventory.holds_kind(SNOWBALL) && !inventory.holds_kind(BAT));
        assert_eq!(
            inventory.take(|held| held.item == SNOWBALL),
            Some(held(SNOWBALL, 6))
        );
        assert_eq!(inventory.take_everything(), [held(STICK, 7)]);
        assert_eq!(inventory, Inventory::default());
    }
}
