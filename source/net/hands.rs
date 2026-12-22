//! What this player carries and holds (`PlayerInventory`), and when it can be used. The host
//! keeps its own list of what everybody carries; the packets keep the two alike.

use super::items::{HeldItem, Inventory, Item, SLOTS, Slot, item};
use super::packet::ClientPacket;

/// `ItemPrefab.Equip` `0x12D89D0`: seconds before an item that was just taken in the hand
/// can be used.
const READY: f64 = 0.5;
/// The number that stands for empty hands.
const NOTHING: i32 = -1;

/// An item in the hand, from the moment on when it was taken. Whoever chooses the same slot
/// again takes it anew (`EquipItem` `0x1019530` makes another object then).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grip {
    pub item: i32,
    /// The host's number for this one object.
    pub object: i32,
    pub since: f64,
}

#[derive(Debug, Clone)]
pub struct Hands {
    inventory: Inventory,
    /// The chosen slot. It can be empty.
    slot: usize,
    /// The number of the held item that the others know.
    shown: i32,
    ready_at: f64,
    chosen_at: f64,
}

impl Default for Hands {
    fn default() -> Self {
        Self {
            inventory: Inventory::default(),
            slot: 0,
            shown: NOTHING,
            ready_at: 0.0,
            chosen_at: f64::NEG_INFINITY,
        }
    }
}

/// Blades need no ammunition, but nothing can be thrown without (`ItemThrowable.TryUse`
/// `0xEE3820`).
fn is_loaded(held: &HeldItem, kind: &Item) -> bool {
    let endless = kind.ammo == 0 && kind.slot != Slot::Throwable;
    endless || held.ammo > 0
}

impl Hands {
    pub fn inventory(&self) -> &Inventory {
        &self.inventory
    }

    /// The chosen slot, from 0 to 3.
    pub fn slot(&self) -> usize {
        self.slot
    }

    /// The item in the hand.
    pub fn held(&self) -> Option<HeldItem> {
        self.inventory.get(self.slot)
    }

    pub fn grip(&self) -> Option<Grip> {
        let HeldItem { item, object, .. } = self.held()?;
        let since = self.chosen_at;
        Some(Grip {
            item,
            object,
            since,
        })
    }

    /// How much of the time is over that an item needs after it was taken in the hand. From
    /// `1.0` on it can be used.
    pub fn taken_share(&self, now: f64) -> f32 {
        ((now - self.chosen_at) / READY) as f32
    }

    /// The item in the hand, if it can be used now.
    pub fn ready(&self, now: f64) -> Option<(HeldItem, Item)> {
        self.rested(now)
            .filter(|(held, kind)| is_loaded(held, kind))
    }

    /// Whether the item in the hand only lacks ammunition.
    pub fn is_out_of_ammo(&self, now: f64) -> bool {
        self.rested(now)
            .is_some_and(|(held, kind)| !is_loaded(&held, &kind))
    }

    /// The item in the hand, if its last use is over.
    fn rested(&self, now: f64) -> Option<(HeldItem, Item)> {
        let held = self.held().filter(|_| now >= self.ready_at)?;
        Some((held, item(held.item)?))
    }

    /// Chooses a slot, which may be empty (`EquipItem` `0x1019530`). Returns what the host
    /// has to hear, here as in the functions below.
    pub(super) fn choose(&mut self, slot: usize, now: f64) -> Option<ClientPacket> {
        if slot >= SLOTS {
            return None;
        }
        self.slot = slot;
        self.chosen_at = now;
        self.ready_at = now + READY;
        self.show()
    }

    /// The host gives an item to this player (`ForceGiveItem` `0x1019DE0`). Empty hands take
    /// it at once.
    pub(super) fn receive(&mut self, new: HeldItem, now: f64) -> Option<ClientPacket> {
        let slot = item(new.item)?.slot.index()?;
        let empty = self.held().is_none();
        self.inventory.add(new);
        if empty || slot == self.slot {
            self.choose(slot, now)
        } else {
            None
        }
    }

    /// This player has picked something up (`PickupItem` `0x101A4C0`). It is only shown when
    /// its slot is the chosen one.
    pub(super) fn pick_up(&mut self, new: HeldItem, now: f64) -> Option<ClientPacket> {
        let slot = item(new.item)?.slot.index()?;
        self.inventory.add(new);
        if slot == self.slot {
            self.choose(slot, now)
        } else {
            None
        }
    }

    /// An item is gone: dropped, thrown or taken away (`RemoveItem` `0x101AAD0`).
    pub(super) fn lose(&mut self, gone: impl Fn(&HeldItem) -> bool) -> Option<ClientPacket> {
        let held = self.held().is_some_and(|held| gone(&held));
        self.inventory.take(gone)?;
        if !held {
            return None;
        }
        // Sent even when the others have never seen the item.
        self.shown = NOTHING;
        Some(ClientPacket::ActiveItem { item: NOTHING })
    }

    /// The player has died (`ClearInventory` `0x1019450`, then `EquipItem` with the first
    /// slot).
    pub(super) fn clear(&mut self, now: f64) -> Option<ClientPacket> {
        self.inventory = Inventory::default();
        self.choose(0, now)
    }

    /// The item in the hand rests for a moment, as it does after every try.
    pub(super) fn rest(&mut self, now: f64) {
        if let Some(kind) = self.held().and_then(|held| item(held.item)) {
            self.ready_at = now + kind.period();
        }
    }

    /// The item has been used.
    pub(super) fn used(&mut self, now: f64) {
        self.rest(now);
        let Some(held) = self.held() else {
            return;
        };
        let Some(kind) = item(held.item) else {
            return;
        };
        // A snowball stays in the hand until the host has let it fly.
        if kind.ammo > 0 && kind.slot != Slot::Throwable {
            let ammo = held.ammo - 1;
            self.inventory.add(HeldItem { ammo, ..held });
        }
    }

    fn show(&mut self) -> Option<ClientPacket> {
        let item = self.held().map_or(NOTHING, |held| held.item);
        if item == self.shown {
            return None;
        }
        self.shown = item;
        Some(ClientPacket::ActiveItem { item })
    }
}

#[cfg(test)]
mod tests {
    use super::super::items::{BAT, PISTOL, SNOWBALL};
    use super::*;

    fn held(item: i32, object: i32, ammo: i32) -> HeldItem {
        HeldItem { item, object, ammo }
    }

    fn shows(item: i32) -> Option<ClientPacket> {
        Some(ClientPacket::ActiveItem { item })
    }

    #[test]
    fn only_empty_hands_take_a_new_item() {
        let mut hands = Hands::default();
        assert_eq!(hands.receive(held(BAT, 7, 0), 1.0), shows(BAT));
        assert_eq!((hands.slot(), hands.held()), (2, Some(held(BAT, 7, 0))));
        assert_eq!(hands.receive(held(SNOWBALL, 8, 1), 1.0), None);
        assert_eq!(hands.held(), Some(held(BAT, 7, 0)));
        assert_eq!(hands.choose(3, 1.0), shows(SNOWBALL));
        assert_eq!(hands.choose(0, 1.0), shows(NOTHING));
        assert_eq!(hands.pick_up(held(BAT, 9, 0), 1.0), None);
        assert_eq!(hands.held(), None);
        assert_eq!(hands.choose(1, 1.0), None, "still nothing in the hand");
    }

    #[test]
    fn whoever_chooses_the_same_slot_takes_its_item_anew() {
        let mut hands = Hands::default();
        assert_eq!(hands.grip(), None);
        hands.receive(held(PISTOL, 7, 2), 1.0);
        let first = hands.grip();
        assert!(first.is_some());
        hands.used(2.0);
        assert_eq!(hands.grip(), first, "one shot less, but the same grip");
        assert_eq!(hands.choose(1, 3.0), None, "nobody has to hear of it");
        assert!(hands.grip().is_some() && hands.grip() != first);
        assert!(hands.ready(3.4).is_none() && hands.ready(3.5).is_some());
    }

    #[test]
    fn a_lost_item_leaves_the_hand_empty() {
        let mut hands = Hands::default();
        hands.receive(held(SNOWBALL, 8, 1), 0.0);
        hands.receive(held(BAT, 9, 0), 0.0);
        let bat = |held: &HeldItem| held.object == 9;
        assert_eq!(hands.lose(bat), None, "the bat was not in the hand");
        let snowball = |held: &HeldItem| held.item == SNOWBALL;
        assert_eq!(hands.lose(snowball), shows(NOTHING));
        assert_eq!(hands.lose(snowball), None);
        assert_eq!(hands.held(), None);
    }

    #[test]
    fn the_dead_have_empty_hands_and_say_so_once() {
        let mut hands = Hands::default();
        hands.receive(held(BAT, 7, 0), 0.0);
        hands.receive(held(SNOWBALL, 8, 1), 0.0);
        assert_eq!(hands.clear(3.0), shows(NOTHING));
        assert_eq!((hands.slot(), hands.held()), (0, None));
        assert!(!hands.inventory().holds_kind(SNOWBALL));
        assert_eq!(hands.clear(3.1), None);
    }

    #[test]
    fn nothing_can_be_thrown_without_ammunition() {
        const GRENADE: i32 = 13;
        let mut hands = Hands::default();
        hands.receive(held(GRENADE, 1, 0), 0.0);
        assert!(hands.held().is_some() && hands.ready(9.0).is_none());
        assert!(hands.is_out_of_ammo(9.0));
        let mut hands = Hands::default();
        hands.receive(held(BAT, 2, 0), 0.0);
        assert!(!hands.is_out_of_ammo(9.0), "a bat needs none");
    }

    #[test]
    fn items_need_time_and_ammunition() {
        let mut hands = Hands::default();
        hands.receive(held(PISTOL, 1, 2), 10.0);
        assert_eq!(hands.taken_share(10.25), 0.5);
        assert!(hands.ready(10.4).is_none());
        assert!(hands.ready(10.5).is_some());
        hands.used(10.5);
        assert!(hands.ready(10.6).is_none(), "400 shots in a minute");
        assert!(hands.ready(10.66).is_some());
        hands.used(10.66);
        assert!(!hands.is_out_of_ammo(10.7), "it does not even click yet");
        assert!(hands.is_out_of_ammo(20.0) && hands.ready(20.0).is_none());
        hands.rest(20.0);
        assert!(!hands.is_out_of_ammo(20.1) && hands.is_out_of_ammo(20.2));
        assert_eq!(hands.held(), Some(held(PISTOL, 1, 0)));
    }
}
