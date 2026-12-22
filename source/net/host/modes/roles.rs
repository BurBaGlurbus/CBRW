//! Tag, Bomb Tag and Hide and Seek: some players hold an item that makes them different.

use super::super::super::facts::{BombPlan, share};
use super::super::super::items::{BOMB, KNIFE, STICK};
use super::super::super::packet::{HostPacket, ModeState, PlayerId};
use super::super::Host;
use super::Rules;
use bevy::math::Vec3;

/// `tagged` when nobody passed the mark on.
const NOBODY: PlayerId = 0;
/// After the last explosion the round only lasts this long.
const LAST_SECONDS: f32 = 5.0;

/// `GameModeBombTag`.
#[derive(Default)]
pub(in super::super) struct Bombs {
    left: usize,
    fuse: f64,
    explodes_at: Option<f64>,
    next_at: Option<f64>,
    bomber: PlayerId,
}

impl Host {
    /// `GameModeTag.OnFreezeOver` `0x14FEAC0`.
    pub(super) fn tag_first_players(&mut self) {
        let players = self.bodies();
        let tagged = match players {
            0 | 1 => 0,
            4 | 5 => 2,
            _ => share(players, 0.3).max(1),
        };
        for player in self.draw_living(tagged) {
            self.tag(NOBODY, player);
        }
    }

    fn tag(&mut self, tagger: PlayerId, tagged: PlayerId) {
        self.tell_all(&HostPacket::TagPlayer { tagger, tagged });
        self.give(tagged, STICK);
    }

    /// `0x14FF6A0`.
    pub(super) fn pass_tag(&mut self, from: PlayerId, to: PlayerId) {
        self.tag(from, to);
        self.take_away(from, STICK);
    }

    /// `GameModeHnS.OnFreezeOver` `0xBB3E80`.
    pub(super) fn choose_seekers(&mut self) {
        let players = self.bodies();
        let count = match players {
            4 | 5 => 2,
            _ => share(players, 0.25).max(1),
        };
        let seekers = self.draw_living(count);
        for &player in &seekers {
            let seeker = true;
            self.tell_all(&HostPacket::MakeSeeker { player, seeker });
            self.give(player, KNIFE);
        }
        let mut others = self.living();
        others.retain(|player| !seekers.contains(player));
        self.rules = Rules::HideAndSeek(others);
    }

    /// One kill is enough for a seeker (`GameModeHnS.PlayerDied` `0xBB4990`).
    pub(super) fn reward_seeker(&mut self, dead: PlayerId, killer: PlayerId) {
        let known = self.position(killer).is_some();
        if self.phase() != ModeState::Playing || killer == dead || !known {
            return;
        }
        let seeker = false;
        self.tell_all(&HostPacket::MakeSeeker {
            player: killer,
            seeker,
        });
        self.send(killer, &HostPacket::GameModeAlert { alert: 0 });
        self.take_away(killer, KNIFE);
    }

    /// `GameModeBombTag.OnFreezeOver` `0x134B9B0`.
    pub(super) fn plan_bombs(&mut self) {
        let plan = BombPlan::new(self.living().len());
        self.rules = Rules::BombTag(Bombs {
            left: plan.bombs,
            fuse: plan.fuse.into(),
            ..Bombs::default()
        });
        self.choose_bomber();
    }

    /// `0x134E400`.
    fn choose_bomber(&mut self) {
        let bomber = self.draw_living(1).first().copied();
        let now = self.now;
        let Rules::BombTag(bombs) = &mut self.rules else {
            return;
        };
        bombs.next_at = None;
        let Some(player) = bomber.filter(|_| bombs.left > 0) else {
            return;
        };
        bombs.left -= 1;
        bombs.bomber = player;
        bombs.explodes_at = Some(now + bombs.fuse);
        self.tell_all(&HostPacket::SetBomber {
            from: NOBODY,
            to: player,
        });
        self.give(player, BOMB);
    }

    /// The fuse goes on burning (`0x134C5D0`).
    pub(super) fn pass_bomb(&mut self, from: PlayerId, to: PlayerId) {
        if let Rules::BombTag(bombs) = &mut self.rules {
            bombs.bomber = to;
        }
        self.tell_all(&HostPacket::SetBomber { from, to });
        self.give(to, BOMB);
        self.take_away(from, BOMB);
    }

    /// Neither the fuse nor the next choice cares about the end of the round (`ModeUpdate`
    /// `0x134B640`). When the bomber has left, only nobody dies.
    pub(super) fn run_bombs(&mut self) {
        let now = self.now;
        let Rules::BombTag(bombs) = &mut self.rules else {
            return;
        };
        if bombs.explodes_at.is_some_and(|due| now >= due) {
            bombs.explodes_at = None;
            bombs.next_at = Some(now + f64::from(BombPlan::PAUSE));
            let (bomber, last) = (bombs.bomber, bombs.left == 0);
            self.eliminate(bomber, Vec3::ZERO);
            if last {
                // The others learn about it with the next regular packet.
                let state = self.phase().into();
                let seconds = LAST_SECONDS;
                self.follow(&HostPacket::GameModeTimer { seconds, state });
            }
        } else if bombs.next_at.is_some_and(|due| now >= due) {
            self.choose_bomber();
        }
    }

    /// Any death counts, also while the last bomb still burns (`PlayerDied` `0x134C0E0`). The
    /// fuse of a dead bomber goes on burning until there is a new one.
    pub(super) fn shorten_bomb_tag(&mut self, dead: PlayerId) {
        let now = self.now;
        let Rules::BombTag(bombs) = &mut self.rules else {
            return;
        };
        if bombs.bomber == NOBODY {
            return;
        }
        if bombs.bomber == dead {
            bombs.next_at = Some(now + f64::from(BombPlan::PAUSE));
        }
        if bombs.left == 0 && self.seconds_left() > LAST_SECONDS {
            self.set_time_left(LAST_SECONDS);
        }
    }
}
