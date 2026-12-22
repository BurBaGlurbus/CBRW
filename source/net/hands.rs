//! What this player carries and holds (`PlayerInventory`), and when it can be used. The host
//! keeps its own list of what everybody carries; the packets keep the two alike.

use super::items::{HeldItem, Inventory, Item, SLOTS, Slot, item};
use super::packet::ClientPacket;

/// `ItemPrefab.Equip` `0x12D89D0`: seconds before an item that was just taken in the hand
/// can be used.
const READY: f64 = 0.5;
/// The number that stands for empty hands.
const NOTHING: i32 = -1;

#[derive(Debug, Clone)]
pub struct Hands {
    inventory: Inventory,
    /// The chosen slot. It can be empty.
    slot: usize,
    /// The number of the held item that the others know.
    shown: i32,
    ready_at: f64,
}

impl Default for Hands {
    fn default() -> Self {
        Self {
            inventory: Inventory::default(),
            slot: 0,
            shown: NOTHING,
            ready_at: 0.0,
        }
    }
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

    /// The item in the hand, if it can be used now.
    pub fn ready(&self, now: f64) -> Option<(HeldItem, Item)> {
        let held = self.held().filter(|_| now >= self.ready_at)?;
        let kind = item(held.item)?;
        let loaded = kind.ammo == 0 || held.ammo > 0;
        loaded.then_some((held, kind))
    }

    /// Chooses a slot, which may be empty (`EquipItem` `0x1019530`). Returns what the host
    /// has to hear, here as in the functions below.
    pub(super) fn choose(&mut self, slot: usize, now: f64) -> Option<ClientPacket> {
        if slot >= SLOTS {
            return None;
        }
        self.slot = slot;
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

    /// The item has been used and rests for a moment.
    pub(super) fn used(&mut self, now: f64) {
        let Some(held) = self.held() else {
            return;
        };
        let Some(kind) = item(held.item) else {
            return;
        };
        self.ready_at = now + kind.period();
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
    fn items_need_time_and_ammunition() {
        let mut hands = Hands::default();
        hands.receive(held(PISTOL, 1, 2), 10.0);
        assert!(hands.ready(10.4).is_none());
        assert!(hands.ready(10.5).is_some());
        hands.used(10.5);
        assert!(hands.ready(10.6).is_none(), "400 shots in a minute");
        assert!(hands.ready(10.66).is_some());
        hands.used(10.66);
        assert!(hands.ready(20.0).is_none(), "the magazine is empty");
        assert_eq!(hands.held(), Some(held(PISTOL, 1, 0)));
    }
}
