//! One player in a lobby: everything the original's client does except showing it.
//!
//! The game calls [`Client::update`] in every frame with what the network delivered and with
//! the state of its own player, and gets back what to load, show and play ([`News`]). The
//! same code plays the bots in the offline tests, because it needs no window and no physics.

use super::hands::Hands;
use super::items::{HeldItem, Item, SNOWBALL, Slot};
use super::movement::{Movement, MovementSender, OwnMovement, Whereabouts};
use super::packet::{ClientPacket, HostPacket, LoadingState, PlayerId};
use super::round::{Effect, LobbyRules, Round};
use super::session::{Event, Leaving, Session, Stage};
use super::transport::{Incoming, Link};
use bevy::math::Vec3;

/// `PunchPlayers.Punch` `0xCEB020`: seconds between two punches.
pub const PUNCH_PERIOD: f64 = 0.75;
/// Seconds between two chat lines. `Client..ctor` `0xD38580`: the host drops lines that
/// arrive within 0.5 s of each other, and they do not travel equally fast.
const CHAT_PERIOD: f64 = 0.6;
/// `Chatbox..ctor` `0xEFE490`: `maxMsgLength` and `maxConsecutiveChars`.
pub const LONGEST_MESSAGE: usize = 80;
const LONGEST_REPETITION: usize = 4;
/// `item` in [`ClientPacket::DamagePlayer`] for falls and deadly places.
const HURT_BY_WORLD: i32 = -2;
/// The same for things in the map that hit players: hammers, boulders and the crab.
const HURT_BY_THING: i32 = -1;
/// `object` in [`ClientPacket::DamagePlayer`] when nothing was thrown.
const NO_OBJECT: i32 = -1;
/// `item` of damage that a player takes without telling anybody.
const HURT_ALONE: i32 = 0;
/// Seconds after which the host has ignored a throw, so the snowball can be thrown again.
const THROW_LIMIT: f64 = 2.0;

/// This player's body in the game's world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnBody {
    pub movement: OwnMovement,
    pub crouching: bool,
}

/// What the game has to do or show.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    MemberJoined(PlayerId),
    MemberLeft(PlayerId),
    /// Load this map (`net::tables`), then call [`Client::map_loaded`].
    LoadMap {
        map: i32,
        mode: i32,
    },
    /// Why the loading screen is still there.
    Waiting(LoadingState),
    /// Show the loaded map, then call [`Client::scene_started`].
    EnterMap,
    /// Something happened in the round.
    Round(Effect),
    /// The lobby is over for this player.
    Left(Leaving),
}

pub struct Client {
    session: Session,
    rules: LobbyRules,
    round: Option<Round>,
    hands: Hands,
    sender: Option<MovementSender>,
    /// Players alive when the last map ended: the next round is as long as they need.
    starters: usize,
    /// The host has been told that this player watches them.
    watched: Option<PlayerId>,
    /// When this player threw a snowball that the host has not confirmed yet.
    thrown_at: Option<f64>,
    next_punch: f64,
    next_message: f64,
    now: f64,
}

impl Client {
    /// Starts in a lobby that this player has just entered.
    pub fn new(now: f64, link: &dyn Link, streamer_mode: bool) -> Self {
        Self {
            session: Session::new(now, link, streamer_mode),
            rules: LobbyRules::default(),
            round: None,
            hands: Hands::default(),
            sender: None,
            starters: 0,
            watched: None,
            thrown_at: None,
            next_punch: now,
            next_message: now,
            now,
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The round of the map that is shown, if there is one.
    pub fn round(&self) -> Option<&Round> {
        self.round.as_ref()
    }

    /// What this player carries.
    pub fn hands(&self) -> &Hands {
        &self.hands
    }

    /// Runs once in every frame. `own` is this player's body while it is in the world.
    pub fn update(
        &mut self,
        now: f64,
        link: &mut dyn Link,
        incoming: &[Incoming],
        own: Option<OwnBody>,
    ) -> Vec<News> {
        let seconds = (now - self.now) as f32;
        self.now = now;
        if let (Some(round), Some(own)) = (&mut self.round, own) {
            round.place_own_body(own.movement);
        }
        let mut news = Vec::new();
        for event in self.session.update(now, link, incoming) {
            self.follow(event, link, &mut news);
        }
        if let Some(round) = &mut self.round {
            news.extend(round.update(seconds).into_iter().map(News::Round));
        }
        self.thrown_at = self.thrown_at.filter(|&at| now - at < THROW_LIMIT);
        if let Some(own) = own {
            self.send_movement(link, own);
        }
        news
    }

    /// One physics step: the other players' bodies move on.
    pub fn fixed_step(&mut self, seconds: f32) {
        if let Some(round) = &mut self.round {
            round.fixed_step(seconds);
        }
    }

    /// The map from [`News::LoadMap`] is ready to be shown.
    pub fn map_loaded(&mut self) {
        self.session.map_loaded();
    }

    /// The world from [`News::EnterMap`] exists. Returns `false` when the host has moved on
    /// in the meantime; another [`News::LoadMap`] follows then.
    pub fn scene_started(&mut self, link: &mut dyn Link) -> bool {
        let Some((_, mode)) = self.session.map() else {
            return false;
        };
        if !self.session.scene_started(link) {
            return false;
        }
        self.round = Some(Round::new(link.me(), mode, self.starters, self.rules));
        self.hands = Hands::default();
        self.thrown_at = None;
        self.sender = None;
        self.watched = None;
        true
    }

    /// The world of the last map is gone. What arrives until the next one stands is about
    /// nobody (`GameManager.Instance` is null then).
    pub fn scene_ended(&mut self) {
        self.round = None;
        self.sender = None;
        self.hands = Hands::default();
        self.thrown_at = None;
        self.watched = None;
    }

    /// Who is in the safe zone, on the hill or behind the finish line. Every game looks into
    /// its own world.
    pub fn set_safe(&mut self, players: Vec<PlayerId>) {
        if let Some(round) = &mut self.round {
            round.set_safe(players);
        }
    }

    /// Whether this player can do something in the round now.
    pub fn can_act(&self) -> bool {
        self.session.stage() == Stage::InRound
            && self
                .round
                .as_ref()
                .is_some_and(|round| round.is_alive() && !round.frozen())
    }

    /// This player punches. `target` is the player who was hit, if any; `forward` is the view
    /// direction. Returns `false` while the last punch is still going on.
    pub fn punch(&mut self, link: &mut dyn Link, target: Option<PlayerId>, forward: Vec3) -> bool {
        if !self.can_act() || self.now < self.next_punch {
            return false;
        }
        self.next_punch = self.now + PUNCH_PERIOD;
        let direction = match target {
            // Nobody is pushed into the ground.
            Some(_) => forward.with_y(forward.y.max(0.0)).normalize_or_zero(),
            None => Vec3::ZERO,
        };
        let target = target.unwrap_or(0);
        self.session
            .send(link, &ClientPacket::PunchPlayer { target, direction })
    }

    /// This player wants to use an object of the map; the host answers with
    /// [`Effect::Interacted`].
    pub fn interact(&mut self, link: &mut dyn Link, object: i32) -> bool {
        self.can_act()
            && self
                .session
                .send(link, &ClientPacket::TryInteract { object })
    }

    /// Takes the item of a slot in the hand. This works before a round starts, too.
    pub fn choose_slot(&mut self, link: &mut dyn Link, slot: usize) {
        if self.round.as_ref().is_some_and(Round::is_alive) {
            let packet = self.hands.choose(slot, self.now);
            self.tell(link, packet);
        }
    }

    /// Drops the item in the hand (`PlayerInventory.TryDropItem` `0x101AEE0`).
    pub fn drop_item(&mut self, link: &mut dyn Link) -> bool {
        let Some(held) = self.hands.held().filter(|_| self.can_act()) else {
            return false;
        };
        let role = self
            .round
            .as_ref()
            .is_some_and(|round| round.mode.kind.keeps_items());
        if role || held.item == SNOWBALL {
            return false;
        }
        let packet = self.hands.lose(|item| item.object == held.object);
        self.tell(link, packet);
        let HeldItem { item, object, ammo } = held;
        self.session
            .send(link, &ClientPacket::TryDropItem { item, object, ammo })
    }

    /// The item that an attack would use now.
    pub fn ready_item(&self) -> Option<(HeldItem, Item)> {
        let snowball_flies = self.thrown_at.is_some();
        self.hands
            .ready(self.now)
            .filter(|(held, _)| self.can_act() && !(snowball_flies && held.item == SNOWBALL))
    }

    /// Uses the item in the hand. `aim` is the view direction for melee weapons, and the
    /// place in the world that the player aims at for everything else. A bullet hits at
    /// once, so [`Client::hit`] comes first then.
    pub fn use_item(&mut self, link: &mut dyn Link, aim: Vec3) -> Option<HeldItem> {
        let (held, kind) = self.ready_item()?;
        let packet = ClientPacket::UseItem {
            item: held.item,
            direction: aim,
        };
        if !self.session.send(link, &packet) {
            return None;
        }
        self.hands.used(self.now);
        if kind.slot == Slot::Throwable {
            self.thrown_at = Some(self.now);
        }
        Some(held)
    }

    /// This player's bullet, blade or snowball has hit somebody. `direction` points from
    /// the victim to where the hit came from, and `damage` is [`Round::hit_damage`].
    pub fn hit(
        &mut self,
        link: &mut dyn Link,
        target: PlayerId,
        held: HeldItem,
        direction: Vec3,
        damage: i32,
    ) -> bool {
        self.round.is_some()
            && self.session.send(
                link,
                &ClientPacket::DamagePlayer {
                    target,
                    damage,
                    direction,
                    item: held.item,
                    object: held.object,
                },
            )
    }

    /// This player's snowball has hit the crab.
    pub fn hit_crab(&mut self, link: &mut dyn Link, object: i32) -> bool {
        let item = SNOWBALL;
        self.round.is_some()
            && self
                .session
                .send(link, &ClientPacket::DamageCrab { item, object })
    }

    /// Presses a button in Bustling Buttons.
    pub fn press_button(&mut self, link: &mut dyn Link, button: i32) -> bool {
        self.can_act()
            && self
                .session
                .send(link, &ClientPacket::PressButton { button })
    }

    /// A fall or a deadly place hurts this player. The host tells everybody, and only its
    /// answer takes health away.
    pub fn hurt_by_world(&mut self, link: &mut dyn Link, damage: i32) -> bool {
        self.hurt_self(link, damage, Vec3::NEG_Y, HURT_BY_WORLD)
    }

    /// The same for a hammer, a boulder or the crab. They push by themselves.
    pub fn hurt_by_thing(&mut self, link: &mut dyn Link, damage: i32) -> bool {
        self.hurt_self(link, damage, Vec3::ZERO, HURT_BY_THING)
    }

    fn hurt_self(&mut self, link: &mut dyn Link, damage: i32, direction: Vec3, item: i32) -> bool {
        let Some(round) = self.round.as_ref().filter(|round| round.is_alive()) else {
            return false;
        };
        let packet = ClientPacket::DamagePlayer {
            target: round.me(),
            damage,
            direction,
            item,
            object: NO_OBJECT,
        };
        self.session.stage() == Stage::InRound && self.session.send(link, &packet)
    }

    /// Lava takes health away at once, and the host only hears about the death
    /// (`RisingLava` `0x1475DC0`).
    pub fn burn(&mut self, link: &mut dyn Link, damage: i32) -> Vec<News> {
        let mut news = Vec::new();
        if let Some(round) = &mut self.round {
            let effects = round.hurt(damage, Vec3::ZERO, round.me(), HURT_ALONE);
            self.tell_news(effects, link, &mut news);
        }
        news
    }

    /// Writes into the chat. Returns the line as the others see it, or `None` when the game
    /// would not send or show it.
    pub fn say(&mut self, link: &mut dyn Link, text: &str) -> Option<String> {
        let text = chat_text(text)?;
        if self.round.is_none() || self.now < self.next_message {
            return None;
        }
        self.next_message = self.now + CHAT_PERIOD;
        let packet = ClientPacket::ChatMessage { text: text.clone() };
        self.session.send(link, &packet).then_some(text)
    }

    /// This player watches somebody else now. With voice chat the others hear the spectator
    /// there, so the host is told (`ClientSend.SendSpectating` `0x1263DC0`).
    pub fn watch(&mut self, link: &mut dyn Link, player: PlayerId) {
        if self.watched != Some(player) && self.rules.proximity_chat {
            self.watched = Some(player);
            let packet = ClientPacket::SpectatingWho { target: player };
            self.session.send(link, &packet);
        }
    }

    fn follow(&mut self, event: Event, link: &mut dyn Link, news: &mut Vec<News>) {
        let effects = match event {
            Event::MemberJoined(player) => return news.push(News::MemberJoined(player)),
            Event::MemberLeft(player) => {
                if let Some(round) = &mut self.round {
                    round.left(player);
                }
                return news.push(News::MemberLeft(player));
            }
            Event::LoadMap { map, mode } => {
                // The old round stays visible until the screen is black.
                if let Some(round) = &self.round {
                    self.starters = round.alive();
                }
                return news.push(News::LoadMap { map, mode });
            }
            Event::Waiting(state) => return news.push(News::Waiting(state)),
            Event::EnterMap => return news.push(News::EnterMap),
            Event::Left(leaving) => return news.push(News::Left(leaving)),
            Event::Moved { player, position } => {
                if let Some(round) = &mut self.round {
                    round.moved(player, position);
                }
                return;
            }
            Event::Turned { player, yaw, pitch } => {
                if let Some(round) = &mut self.round {
                    round.turned(player, yaw, pitch);
                }
                return;
            }
            Event::Host(HostPacket::LobbySettings {
                proximity_chat,
                max_players,
            }) => {
                self.rules = LobbyRules {
                    proximity_chat: proximity_chat != 0,
                    max_players: usize::try_from(max_players).unwrap_or_default(),
                };
                if let Some(round) = &mut self.round {
                    round.set_rules(self.rules);
                }
                return;
            }
            Event::Host(HostPacket::RedLight { red, seconds }) => {
                if let Some(sender) = self.sender.as_mut().filter(|_| red) {
                    let seconds = f64::from(seconds.max(0.0));
                    sender.force_update_at(self.now + seconds / 2.0);
                    sender.force_update_at(self.now + seconds);
                }
                self.hear(HostPacket::RedLight { red, seconds })
            }
            Event::Host(packet) => self.hear(packet),
        };
        self.tell_news(effects, link, news);
    }

    /// Does this player's part of what has happened, and passes it on to the game.
    fn tell_news(&mut self, effects: Vec<Effect>, link: &mut dyn Link, news: &mut Vec<News>) {
        for effect in effects {
            self.follow_items(&effect, link);
            match effect {
                Effect::Tell(packet) => {
                    self.session.send(link, &packet);
                }
                Effect::Spawned { .. } => {
                    self.sender = Some(MovementSender::new(self.now));
                    news.push(News::Round(effect));
                }
                Effect::Respawned { player, .. } => {
                    if let Some(sender) = self.sender.as_mut().filter(|_| player == link.me()) {
                        sender.restart(self.now);
                    }
                    news.push(News::Round(effect));
                }
                effect => news.push(News::Round(effect)),
            }
        }
    }

    /// Keeps this player's inventory like the host's.
    fn follow_items(&mut self, effect: &Effect, link: &mut dyn Link) {
        let (me, now) = (link.me(), self.now);
        let packet = match *effect {
            Effect::ItemGiven { held } => self.hands.receive(held, now),
            Effect::ItemPickedUp { player, held } if player == me => self.hands.pick_up(held, now),
            Effect::ItemTaken { object } => self.hands.lose(|held| held.object == object),
            // The snowball leaves the hand when it flies, not when it is thrown.
            Effect::ItemUsed { player, item, .. } if player == me => {
                self.thrown_at = None;
                self.hands.lose(|held| held.item == item)
            }
            // The host drops what the dead carried.
            Effect::Died { player, .. } if player == me => {
                self.hands = Hands::default();
                self.thrown_at = None;
                None
            }
            _ => None,
        };
        self.tell(link, packet);
    }

    fn tell(&mut self, link: &mut dyn Link, packet: Option<ClientPacket>) {
        if let Some(packet) = packet {
            self.session.send(link, &packet);
        }
    }

    fn hear(&mut self, packet: HostPacket) -> Vec<Effect> {
        match &mut self.round {
            Some(round) => round.hear(packet),
            None => Vec::new(),
        }
    }

    /// Where this player is, for everybody else (`PlayerServerCommunication`).
    fn send_movement(&mut self, link: &mut dyn Link, own: OwnBody) {
        let (Some(round), Some(sender)) = (&self.round, &mut self.sender) else {
            return;
        };
        if !round.is_alive() {
            return;
        }
        // A host that passes movement on is the only one who gets it, and needs all of it.
        let others = if self.session.relayed() {
            let near = Whereabouts::Playing(own.movement.position);
            vec![(self.session.host(), near)]
        } else {
            round.whereabouts(self.session.others())
        };
        let messages: Vec<Movement> = sender.update(self.now, own.movement, &others, round.alive());
        for message in &messages {
            self.session.send_movement(link, message);
        }
        if let Some(packet) = sender.crouch_update(self.now, own.crouching) {
            self.session.send(link, &packet);
        }
    }
}

/// The text as it goes to the host (`Chatbox.TrimMessage` `0xEF75B0`): one line, at most
/// [`LONGEST_MESSAGE`] characters, no double spaces. `None` for what nobody would see: an
/// empty line, or one that every game hides because it repeats a character too often
/// (`Chatbox.HasConsecutiveChars` `0xEF5220`).
fn chat_text(text: &str) -> Option<String> {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.extend(word.chars().filter(|c| !c.is_control()));
    }
    let line: String = line.chars().take(LONGEST_MESSAGE).collect();
    let characters: Vec<char> = line.chars().collect();
    let hidden = characters
        .chunk_by(|a, b| a == b)
        .any(|run| run.len() > LONGEST_REPETITION);
    (!hidden && !line.trim().is_empty()).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_lines_are_cleaned_like_the_original() {
        assert_eq!(chat_text("  hi   there\n"), Some("hi there".into()));
        assert_eq!(chat_text(" \t "), None);
        assert_eq!(chat_text("aaaa"), Some("aaaa".into()));
        assert_eq!(chat_text("nooooo"), None);
        let long = "ab".repeat(100);
        assert_eq!(chat_text(&long).map(|line| line.len()), Some(80));
    }
}
