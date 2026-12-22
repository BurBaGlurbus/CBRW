//! Objects, items and hits on the host (`SharedObjectManager`, `ServerHandle`,
//! `GameServer`).

use super::super::items::{DOUBLE_BARREL, HeldItem, RIFLE, SNOWBALL, Slot, item};
use super::super::packet::{HostPacket, PlayerId};
use super::super::round::NO_KILLER;
use super::super::tables::ModeKind;
use super::{Host, MapObject};
use bevy::math::Vec3;
use std::collections::BTreeMap;

/// `SnowballPile.maxInteractDistance`.
const PILE_REACH: f32 = 12.0;
/// `ServerHandle.PunchPlayer` `0xBEC970`.
const PUNCH_REACH: f32 = 8.0;
const PUNCH_PERIOD: f64 = 0.5;
/// `item` of a hit when the world did it.
const HURT_BY_WORLD: i32 = -2;
/// `object` in [`HostPacket::UseItem`] when nothing flies away.
const NO_OBJECT: i32 = -1;
/// Seconds after which a snowball that has hit nobody is gone. In the original it is the
/// time until it hits the ground, plus three seconds.
const SNOWBALL_LIFE: f64 = 10.0;

/// Something with a number that all players share.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Object {
    Map(MapObject),
    /// An item on the ground.
    Item(HeldItem),
    /// A snowball in the air, and when nobody can be hit by it any more.
    Snowball {
        until: f64,
    },
}

/// `SharedObjectManager`: every object of the round by its number.
#[derive(Default)]
pub(super) struct Objects {
    all: BTreeMap<i32, Object>,
    /// Where the search for a free number begins.
    next: i32,
}

impl Objects {
    pub fn new(map: Vec<(i32, MapObject)>) -> Self {
        let mut objects = Self::default();
        for (number, object) in map {
            objects.put(number, Object::Map(object));
        }
        objects
    }

    /// `0x11BFB80`.
    pub fn put(&mut self, number: i32, object: Object) {
        self.next = self.next.max(number.saturating_add(1));
        self.all.insert(number, object);
    }

    /// `0x11BFD00`: a number that no object has.
    pub fn new_number(&mut self) -> i32 {
        while self.all.contains_key(&self.next) {
            self.next += 1;
        }
        self.next += 1;
        self.next - 1
    }

    pub fn get(&self, number: i32) -> Option<Object> {
        self.all.get(&number).copied()
    }

    pub fn take(&mut self, number: i32) -> Option<Object> {
        self.all.remove(&number)
    }

    /// Takes a snowball out of the air.
    fn catch(&mut self, number: i32) -> bool {
        let flies = matches!(self.get(number), Some(Object::Snowball { .. }));
        if flies {
            self.take(number);
        }
        flies
    }

    pub fn remove_old(&mut self, now: f64) {
        self.all
            .retain(|_, object| !matches!(object, Object::Snowball { until } if now >= *until));
    }

    /// The breakable stepping stones of the map.
    pub fn stones(&self) -> usize {
        self.all
            .values()
            .filter(|object| matches!(object, Object::Map(MapObject::Stone(_))))
            .count()
    }

    /// Stones that hold are no longer objects (`GlassBreak.MakeSolid` `0x1083EE0`).
    pub fn harden(&mut self, stones: &[i32]) {
        self.all.retain(|_, object| {
            !matches!(object, Object::Map(MapObject::Stone(place)) if stones.contains(place))
        });
    }
}

impl Host {
    /// A player gets an item (`GameServer.ForceGiveWeapon` `0x126A970`).
    pub(super) fn give(&mut self, player: PlayerId, number: i32) {
        let Some(kind) = item(number) else {
            return;
        };
        let object = self.objects.new_number();
        let new = HeldItem {
            item: number,
            object,
            ammo: kind.ammo,
        };
        self.put_into_inventory(player, new);
        self.send(
            player,
            &HostPacket::ForceGiveItem {
                item: number,
                object,
            },
        );
    }

    /// An item of the same kind makes room for the new one.
    fn put_into_inventory(&mut self, player: PlayerId, new: HeldItem) {
        let old = self
            .members
            .get_mut(player)
            .and_then(|member| member.inventory.add(new));
        if let Some(old) = old {
            self.drop_item(player, old);
        }
    }

    /// Takes one item of this kind away from a player.
    pub(super) fn take_away(&mut self, player: PlayerId, number: i32) {
        let taken = self
            .members
            .get_mut(player)
            .and_then(|member| member.inventory.take(|held| held.item == number));
        if let Some(HeldItem { object, .. }) = taken {
            self.send(player, &HostPacket::ForceRemoveItem { object });
        }
    }

    /// `GameServer.ForceRemoveAllWeapons` `0x126AB40`.
    pub(super) fn take_all_items(&mut self) {
        for player in self.living() {
            let items = self
                .members
                .get_mut(player)
                .map(|member| member.inventory.take_everything());
            for HeldItem { object, .. } in items.unwrap_or_default() {
                self.send(player, &HostPacket::ForceRemoveItem { object });
            }
        }
    }

    fn drop_item(&mut self, player: PlayerId, held: HeldItem) {
        let HeldItem { item, object, ammo } = held;
        self.objects.put(object, Object::Item(held));
        self.tell_all(&HostPacket::DropItem {
            player,
            item,
            object,
            ammo,
        });
    }

    /// `Client.DropInventory` `0xD35A20`. The original would drop money as well, but no map
    /// has any.
    pub(super) fn drop_everything(&mut self, player: PlayerId) {
        let Some(member) = self.members.get_mut(player) else {
            return;
        };
        for held in member.inventory.take_everything() {
            self.drop_item(player, held);
        }
    }

    /// `ServerHandle.TryInteract` `0xBED680`.
    pub(super) fn interact(&mut self, player: PlayerId, object: i32) {
        const NAME: &str = "TryInteract";
        if !self.can_interact(player, NAME) {
            return;
        }
        match self.objects.get(object) {
            None => return self.complain(player, NAME, "names an unknown object"),
            Some(Object::Snowball { .. }) => return,
            Some(Object::Item(held)) => {
                if item(held.item).is_none_or(|item| item.slot == Slot::Other) {
                    return self.complain(player, NAME, "names something that nobody can carry");
                }
                self.objects.take(object);
                self.put_into_inventory(player, held);
            }
            // Lights Out is played in the same place, without the button. Original games
            // fail on the answer outside of the waiting room.
            Some(Object::Map(MapObject::ReadyButton)) if self.kind() != ModeKind::Waiting => {
                return self.complain(player, NAME, "names a button of another mode");
            }
            Some(Object::Map(MapObject::ReadyButton)) => self.toggle_ready(player),
            Some(Object::Map(MapObject::SnowPile(pile))) => {
                let near = self
                    .position(player)
                    .is_some_and(|at| at.distance(pile) <= PILE_REACH);
                let has_one = self
                    .members
                    .get(player)
                    .is_none_or(|member| member.inventory.holds_kind(SNOWBALL));
                if near && !has_one {
                    self.give(player, SNOWBALL);
                }
            }
            Some(Object::Map(MapObject::Stone(_))) => {
                self.objects.take(object);
            }
            Some(Object::Map(MapObject::Other)) => {
                return self.complain(player, NAME, "names something that nobody can carry");
            }
        }
        self.tell_all(&HostPacket::Interact { player, object });
    }

    /// `LobbyReadyInteract.ServerInteract` `0x15EA3F0`.
    fn toggle_ready(&mut self, player: PlayerId) {
        let ready = self
            .round
            .as_ref()
            .and_then(|round| round.player(player))
            .map(|player| !player.ready);
        if let Some(ready) = ready {
            self.tell_all(&HostPacket::PlayerReady { player, ready });
        }
    }

    /// `ServerHandle.TryDropItem` `0xBED370`.
    pub(super) fn asked_to_drop(&mut self, player: PlayerId, number: i32, object: i32, ammo: i32) {
        const NAME: &str = "TryDropItem";
        if self.kind().keeps_items() || number == SNOWBALL {
            return self.complain(player, NAME, "cannot be dropped");
        }
        let taken = self.members.get_mut(player).and_then(|member| {
            member
                .inventory
                .take(|held| held.item == number && held.object == object)
        });
        match taken {
            Some(held) => self.drop_item(player, HeldItem { ammo, ..held }),
            None => self.complain(player, NAME, "is not in the inventory"),
        }
    }

    /// `ServerHandle.UseItem` `0xBFB4E0`.
    pub(super) fn use_item(&mut self, player: PlayerId, number: i32, direction: Vec3) {
        const NAME: &str = "UseItem";
        if !self.can_interact(player, NAME) || !self.may_use(player, NAME, number) {
            return;
        }
        let thrown = number == SNOWBALL;
        let held = self.members.get_mut(player).is_some_and(|member| {
            if thrown {
                member.inventory.take(|held| held.item == number).is_some()
            } else {
                member.inventory.holds_kind(number)
            }
        });
        if !held {
            return self.complain(player, NAME, "is not in the inventory");
        }
        let object = if thrown {
            let object = self.objects.new_number();
            let until = self.now + SNOWBALL_LIFE;
            self.objects.put(object, Object::Snowball { until });
            object
        } else {
            NO_OBJECT
        };
        let packet = HostPacket::UseItem {
            player,
            item: number,
            direction,
            object,
        };
        if thrown {
            // The thrower needs the number to report a hit.
            self.tell_all(&packet);
        } else {
            self.tell_others(player, &packet);
        }
    }

    /// No mode hands out the two big guns, so whoever uses one has a modified game.
    fn may_use(&mut self, player: PlayerId, packet: &'static str, number: i32) -> bool {
        if number == RIFLE || number == DOUBLE_BARREL {
            self.complain(player, packet, "is a banned weapon");
            self.ban(player);
            return false;
        }
        let known = item(number).is_some();
        if !known {
            self.complain(player, packet, "names an unknown item");
        }
        known
    }

    /// `ServerHandle.PlayerDamage` `0xBEBB60`.
    pub(super) fn damage(
        &mut self,
        attacker: PlayerId,
        target: PlayerId,
        damage: i32,
        direction: Vec3,
        number: i32,
        object: i32,
    ) {
        const NAME: &str = "DamagePlayer";
        if !self.can_interact(attacker, NAME) {
            return;
        }
        if number >= 0 {
            if !self.may_use(attacker, NAME, number) {
                return;
            }
            // Original games fail on a hit with a thing that is no weapon.
            if item(number).is_none_or(|item| item.reach() == 0.0) {
                return self.complain(attacker, NAME, "names something harmless");
            }
        } else if target != attacker || number < HURT_BY_WORLD {
            self.complain(attacker, NAME, "claims a hit without a weapon");
            return self.ban(attacker);
        }
        let packet = HostPacket::DamagePlayer {
            attacker,
            target,
            damage,
            direction,
            item: number,
        };
        if self.kind() == ModeKind::Practice {
            return self.tell_all(&packet);
        }
        if number == SNOWBALL {
            return self.snowball_hit(attacker, target, damage, direction, object);
        }
        let holds = self
            .members
            .get(attacker)
            .is_some_and(|member| member.inventory.holds(number, object));
        if target != attacker && !holds {
            return self.complain(attacker, NAME, "is not in the inventory");
        }
        self.tell_all(&packet);
        self.hit(attacker, target, number);
    }

    /// `GameServer.SnowballHit` `0x126BA90`.
    fn snowball_hit(
        &mut self,
        attacker: PlayerId,
        target: PlayerId,
        damage: i32,
        direction: Vec3,
        object: i32,
    ) {
        // Somebody else may have been hit first.
        if !self.objects.catch(object) {
            return;
        }
        match self.dodgeball_hit(attacker, target) {
            // Whoever is out keeps their snowball.
            Some(true) => {
                self.announce_death(target, NO_KILLER, direction.normalize_or_zero());
            }
            Some(false) => {}
            None => self.tell_all(&HostPacket::DamagePlayer {
                attacker,
                target,
                damage,
                direction: direction.normalize_or_zero(),
                item: SNOWBALL,
            }),
        }
    }

    /// `ServerHandle.CrabDamage` `0xBEA420`.
    pub(super) fn damage_crab(&mut self, player: PlayerId, number: i32, object: i32) {
        const NAME: &str = "DamageCrab";
        if !self.can_interact(player, NAME) || number >= 0 && !self.may_use(player, NAME, number) {
            return;
        }
        if number < HURT_BY_WORLD {
            self.complain(player, NAME, "claims a hit without a weapon");
            return self.ban(player);
        }
        if self.objects.catch(object) || number != SNOWBALL {
            self.hurt_crab();
        }
    }

    /// `ServerHandle.PunchPlayer` `0xBEC970`.
    pub(super) fn punch(&mut self, puncher: PlayerId, target: PlayerId, direction: Vec3) {
        const NAME: &str = "PunchPlayer";
        if !self.can_interact(puncher, NAME) {
            return;
        }
        let now = self.now;
        let Some(member) = self.members.get_mut(puncher) else {
            return;
        };
        if now < member.may_punch_at {
            return self.complain(puncher, NAME, "comes too soon");
        }
        member.may_punch_at = now + PUNCH_PERIOD;
        if let (Some(from), Some(to)) = (self.position(puncher), self.position(target))
            && from.distance(to) > PUNCH_REACH
        {
            return self.complain(puncher, NAME, "reaches too far");
        }
        self.punched(puncher, target);
        self.tell_all(&HostPacket::PunchPlayer {
            puncher,
            target,
            direction: direction.normalize_or_zero(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_get_numbers_that_nobody_has() {
        let stones = [(0, MapObject::Stone(1)), (3, MapObject::Stone(0))];
        let button = [(4, MapObject::ReadyButton)];
        let mut objects = Objects::new([&button[..], &stones].concat());
        assert_eq!((objects.new_number(), objects.stones()), (5, 2));
        objects.put(6, Object::Snowball { until: 5.0 });
        assert_eq!(objects.new_number(), 7);
        objects.remove_old(4.0);
        assert!(objects.get(6).is_some());
        objects.remove_old(5.0);
        assert_eq!(objects.new_number(), 8, "old numbers do not come back");
        assert_eq!(objects.get(6), None);
        objects.harden(&[1]);
        assert_eq!((objects.get(0), objects.stones()), (None, 1));
    }
}
