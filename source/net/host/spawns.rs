//! Who gets a body, and where (`ServerHandle.GameRequestToSpawn` `0xBEAE30`,
//! `GameServer.PlayerSpawnRequest` `0x126B5C0`, `SpawnZoneManager` `0x170B100`).

use super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::tables::ModeKind;
use super::super::wire::Blob;
use super::modes::Rules;
use super::{Host, SHOW_PERIOD, SpawnArea, World};
use bevy::math::{Vec3, Vec3Swizzles};

/// Bodies appear this far above the ground, except the host's own first one.
const HEIGHT: f32 = 3.8;
const LOW_HEIGHT: f32 = 1.5;
/// A place is taken when a ball of [`BODY_RADIUS`] that falls from [`FALL`] above it touches
/// somebody. After this many tries a taken place has to do.
const TRIES: usize = 100;
const BODY_RADIUS: f32 = 0.6;
const BODY_HALF_HEIGHT: f32 = 1.9;
const FALL: f32 = 5.0;

impl Host {
    pub(super) fn asked_to_spawn(
        &mut self,
        player: PlayerId,
        streamer_mode: bool,
        world: &mut dyn World,
    ) {
        if let Some(member) = self.members.get_mut(player) {
            member.streamer_mode = streamer_mode;
        }
        // The player asked again before the answer arrived.
        if let Some(position) = self.position(player) {
            let now = self.now;
            match self.members.get_mut(player) {
                Some(member) if now >= member.shows_own_at => {
                    member.shows_own_at = now + SHOW_PERIOD;
                }
                _ => return,
            }
            if let Some(packet) = self.spawn_packet(player, position) {
                self.send(player, &packet);
            }
            return;
        }
        if !self.kind().is_free_play() {
            let freeze = self.phase() == ModeState::Freeze;
            let Some(member) = self.members.get_mut(player) else {
                return;
            };
            member.takes_part &= freeze;
            if !member.takes_part {
                return self.let_watch(player);
            }
        }
        let position = self.find_place(player, world);
        let Some(packet) = self.spawn_packet(player, position) else {
            return;
        };
        self.follow(&packet);
        // `GameModeWaiting.OnPlayerSpawnOrDespawn` `0x105A120`.
        if self.kind() == ModeKind::Waiting && player != self.me {
            let players = self.round.iter().flat_map(|round| round.players());
            let ready = players.map(|(id, player)| (id, player.ready)).collect();
            self.send(player, &HostPacket::AllReadyPlayers { ready });
        }
        for (member, _) in self.present.clone() {
            self.send(member, &packet);
        }
    }

    fn let_watch(&mut self, player: PlayerId) {
        let packet = HostPacket::SpawnSpectator { player };
        if self.lobby_rules.proximity_chat {
            self.tell_all(&packet);
        } else {
            self.send(player, &packet);
        }
    }

    /// Everybody who is already there (`ServerHandle.GameRequestAllPlayers` `0xBEA8E0`).
    /// Nobody learns about the dead.
    pub(super) fn show_all_players(&mut self, to: PlayerId) {
        let now = self.now;
        match self.members.get_mut(to) {
            Some(member) if now >= member.shows_all_at => member.shows_all_at = now + SHOW_PERIOD,
            _ => return,
        }
        for player in self.living() {
            let position = self.position(player).filter(|_| player != to);
            if let Some(packet) = position.and_then(|at| self.spawn_packet(player, at)) {
                self.send(to, &packet);
            }
        }
        if !self.lobby_rules.proximity_chat {
            return;
        }
        let spectators = self.round.as_ref().map(|round| round.spectators().to_vec());
        for player in spectators.unwrap_or_default() {
            if player != to {
                self.send(to, &HostPacket::SpawnSpectator { player });
            }
        }
    }

    fn spawn_packet(&self, player: PlayerId, position: Vec3) -> Option<HostPacket> {
        let member = self.members.get(player)?;
        Some(HostPacket::SpawnPlayer {
            player,
            position,
            number: self.members.number(player)?,
            streamer_mode: member.streamer_mode,
            inventory: member.cosmetics.clone().unwrap_or(Blob(Vec::new())),
        })
    }

    /// A dead player comes back.
    pub(super) fn respawn(&mut self, player: PlayerId, world: &mut dyn World) {
        if self.position(player).is_some() {
            let position = self.find_place(player, world);
            self.tell_all(&HostPacket::RespawnPlayer { player, position });
        }
    }

    fn find_place(&mut self, player: PlayerId, world: &mut dyn World) -> Vec3 {
        let area = match &mut self.rules {
            Rules::Platforms(platforms) => platforms.free_place(&mut self.random),
            Rules::DodgeBall(teams) => SpawnArea::Side(teams.join(player)),
            _ => SpawnArea::Anywhere,
        };
        let host_is_there = self
            .round
            .as_ref()
            .is_some_and(|round| round.own().is_some());
        let height = match area {
            SpawnArea::Anywhere if host_is_there => HEIGHT,
            _ => LOW_HEIGHT,
        };
        let mut place = Vec3::ZERO;
        for _ in 0..TRIES {
            place = world
                .ground(area, &mut self.random)
                .map_or(Vec3::ZERO, |ground| ground + Vec3::Y * height);
            if !self.is_taken(place) {
                break;
            }
        }
        place
    }

    fn is_taken(&self, place: Vec3) -> bool {
        let reach = BODY_HALF_HEIGHT + BODY_RADIUS;
        let mut players = self.round.iter().flat_map(|round| round.players());
        players.any(|(_, player)| {
            let body = player.body.position;
            let above = body.y - place.y;
            place.xz().distance(body.xz()) < 2.0 * BODY_RADIUS
                && (-reach..FALL + reach).contains(&above)
        })
    }
}
