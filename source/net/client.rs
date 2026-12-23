//! One player in a lobby: everything the original's client does except showing it.
//!
//! The game calls [`Client::update`] in every frame with what the network delivered and with
//! the state of its own player, and gets back what to load, show and play ([`News`]). The
//! same code plays the bots in the offline tests, because it needs no window and no physics.

use super::hands::Hands;
use super::items::{HeldItem, Item, SNOWBALL, Slot};
use super::lobby::{has_voice_chat, key};
use super::loot::Loot;
use super::movement::{Movement, MovementSender, OwnMovement, Whereabouts};
use super::outfit::{LONGEST_LIST, Outfits, Worn};
use super::packet::{ClientPacket, HostPacket, LoadingState, PlayerId};
use super::round::{Effect, LobbyRules, Round};
use super::session::{Event, Leaving, Session, Stage};
use super::tables::ModeKind;
use super::text::replace_word;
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
/// Steam has no longer names. A changed host can send anything.
const LONGEST_NAME: usize = 32;
/// What the original writes in place of the words on its list.
const REPLACEMENT: &str = "muck";
/// `item` in [`ClientPacket::DamagePlayer`] for falls and deadly places.
pub const HURT_BY_WORLD: i32 = -2;
/// The same for things in the map that hit players: hammers, boulders and the crab.
const HURT_BY_THING: i32 = -1;
/// `object` in [`ClientPacket::DamagePlayer`] when nothing was thrown.
const NO_OBJECT: i32 = -1;
/// `item` of damage that a player takes without telling anybody.
const HURT_ALONE: i32 = 0;
/// So many things of a crate are shown. There is only one in it.
const MOST_UNBOXED: usize = 4;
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
    /// The host has told them.
    knows_rules: bool,
    round: Option<Round>,
    hands: Hands,
    outfits: Outfits,
    /// This player's own list, as it was in the last frame.
    own_outfit: Vec<u8>,
    sender: Option<MovementSender>,
    /// Players alive when the last map ended: the next round is as long as they need.
    starters: usize,
    /// The host has been told that this player watches them.
    watched: Option<PlayerId>,
    /// When this player threw a snowball that the host has not confirmed yet.
    thrown_at: Option<f64>,
    next_punch: f64,
    next_message: f64,
    /// Words that this player's lines must not contain, in small letters.
    unwanted: Vec<String>,
    now: f64,
}

impl Client {
    /// Starts in a lobby that this player has just entered.
    pub fn new(now: f64, link: &dyn Link, streamer_mode: bool) -> Self {
        Self {
            session: Session::new(now, link, streamer_mode),
            rules: LobbyRules::default(),
            knows_rules: false,
            round: None,
            hands: Hands::default(),
            outfits: Outfits::default(),
            own_outfit: Vec::new(),
            sender: None,
            starters: 0,
            watched: None,
            thrown_at: None,
            next_punch: now,
            next_message: now,
            unwanted: Vec::new(),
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

    /// What a player wears, this one included. `None` as long as that is not known.
    pub fn outfit(&self, player: PlayerId) -> Option<&[Worn]> {
        self.outfits.of(player)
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
        if !self.knows_rules {
            // An original host tells them only once, and Steam can lose the first messages of a
            // connection. Nobody should be heard in a lobby that has no voice chat, or whose
            // data have not arrived yet.
            let is_known = link.lobby_data(key::VERSION).is_some();
            let proximity_chat = is_known && has_voice_chat(|key| link.lobby_data(key));
            self.set_rules(LobbyRules {
                proximity_chat,
                ..self.rules
            });
        }
        // The original does not listen to the host for this number either.
        if let Some(max_players) = link.member_limit() {
            self.set_rules(LobbyRules {
                max_players,
                ..self.rules
            });
        }
        if let (Some(round), Some(own)) = (&mut self.round, own) {
            round.place_own_body(own.movement);
        }
        let mut news = Vec::new();
        for event in self.session.update(now, link, incoming) {
            self.follow(event, link, &mut news);
        }
        // The host tells only the others when this player's clothes have changed.
        let own_outfit = link.own_outfit();
        if self.own_outfit != own_outfit {
            self.own_outfit.clone_from(&own_outfit);
            let me = link.me();
            self.outfits.hear(link, me, own_outfit);
        }
        let session = &self.session;
        self.outfits
            .update(link, |player| session.is_member(player));
        let crates = link.crates().into_iter();
        for (player, items) in crates.filter(|(player, _)| session.is_member(*player)) {
            // The first one is the crate itself.
            let items = items.into_iter().skip(1).take(MOST_UNBOXED);
            news.extend(items.map(|loot| News::Round(Effect::Unboxed { player, loot })));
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

    /// The host, who is this player, has sent somebody away. That player is gone at the next
    /// [`update`](Self::update).
    pub fn dismiss(&mut self, link: &dyn Link, player: PlayerId) {
        self.session.dismiss(link, player);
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

    /// What the host has said about the lobby.
    pub fn rules(&self) -> LobbyRules {
        self.rules
    }

    fn set_rules(&mut self, rules: LobbyRules) {
        self.rules = rules;
        if let Some(round) = &mut self.round {
            round.set_rules(rules);
        }
    }

    /// Whether this player can do something in the round now.
    pub fn can_act(&self) -> bool {
        self.session.world_runs()
            && self
                .round
                .as_ref()
                .is_some_and(|round| round.is_alive() && !round.frozen())
    }

    /// The round, as long as it counts what happens in it: not any more once the host has
    /// announced the next map, although the world is still there for a moment.
    fn counting(&mut self) -> Option<&mut Round> {
        let counts = self.session.stage() == Stage::InRound;
        self.round.as_mut().filter(|_| counts)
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

    /// This player wants to use an object; the host answers with [`Effect::Interacted`]. The
    /// object must still exist: an unmodified host cannot bear the numbers of others.
    pub fn interact(&mut self, link: &mut dyn Link, object: i32) -> bool {
        self.can_act()
            && self
                .session
                .send(link, &ClientPacket::TryInteract { object })
    }

    /// Takes the item of a slot in the hand. This works before a round starts, too.
    pub fn choose_slot(&mut self, link: &mut dyn Link, slot: usize) {
        if self.counting().is_some_and(|round| round.is_alive()) {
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

    /// The item in the hand clicks if it could attack now and only lacks ammunition. That
    /// takes as long as a shot (`ItemGun.TryUse` `0x118C560`).
    pub fn click_empty(&mut self) -> bool {
        let clicks = self.can_act() && self.hands.is_out_of_ammo(self.now);
        if clicks {
            self.hands.rest(self.now);
        }
        clicks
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
        self.counting().is_some()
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
        self.counting().is_some()
            && self
                .session
                .send(link, &ClientPacket::DamageCrab { item, object })
    }

    /// Presses a button in Bustling Buttons. No other mode has buttons, and an unmodified
    /// host cannot bear the packet there.
    pub fn press_button(&mut self, link: &mut dyn Link, button: i32) -> bool {
        let has_buttons = |round: &Round| round.mode.kind == ModeKind::BustlingButtons;
        self.can_act()
            && self.round.as_ref().is_some_and(has_buttons)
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
        let Some(round) = self.counting().filter(|round| round.is_alive()) else {
            return false;
        };
        let packet = ClientPacket::DamagePlayer {
            target: round.me(),
            damage,
            direction,
            item,
            object: NO_OBJECT,
        };
        self.session.send(link, &packet)
    }

    /// Lava takes health away at once, and the host only hears about the death
    /// (`RisingLava` `0x1475DC0`).
    pub fn burn(&mut self, link: &mut dyn Link, damage: i32) -> Vec<News> {
        let mut news = Vec::new();
        if let Some(round) = self.counting() {
            let effects = round.hurt(damage, Vec3::ZERO, round.me(), HURT_ALONE);
            self.tell_news(effects, link, &mut news);
        }
        news
    }

    /// The original has a list of words that it replaces in what its player writes.
    pub fn replace_words(&mut self, words: impl IntoIterator<Item = String>) {
        let words = words.into_iter().map(|word| word.to_lowercase());
        self.unwanted = words.filter(|word| !word.is_empty()).collect();
    }

    /// Whether the host would pass a line on now. People also talk on the win screen.
    pub fn can_say(&self) -> bool {
        matches!(self.session.stage(), Stage::InRound | Stage::WinScreen)
            && self.now >= self.next_message
    }

    /// Writes into the chat. Returns the line as the others see it, or `None` when the game
    /// would not send or show it.
    pub fn say(&mut self, link: &mut dyn Link, text: &str) -> Option<String> {
        let text = own_line(text, &self.unwanted)?;
        if !self.can_say() {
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
            let packet = ClientPacket::SpectatingWho { target: player };
            if self.session.send(link, &packet) {
                self.watched = Some(player);
            }
        }
    }

    fn follow(&mut self, event: Event, link: &mut dyn Link, news: &mut Vec<News>) {
        let effects = match event {
            Event::MemberJoined(player) => return news.push(News::MemberJoined(player)),
            Event::MemberLeft(player) => {
                if let Some(round) = &mut self.round {
                    round.left(player);
                }
                self.outfits.forget(player);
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
                self.knows_rules = true;
                let told = usize::try_from(max_players).unwrap_or_default();
                return self.set_rules(LobbyRules {
                    proximity_chat: proximity_chat != 0,
                    max_players: link.member_limit().unwrap_or(told),
                });
            }
            Event::Host(HostPacket::RedLight { red, seconds }) => {
                if let Some(sender) = self.sender.as_mut().filter(|_| red) {
                    let seconds = f64::from(seconds.max(0.0));
                    sender.force_update_at(self.now + seconds / 2.0);
                    sender.force_update_at(self.now + seconds);
                }
                self.hear(HostPacket::RedLight { red, seconds })
            }
            // A changed host could name others, or somebody who is not here, for ever.
            Event::Host(HostPacket::SerializedDrop { player, drop }) => {
                let is_plausible = (1..=LONGEST_LIST).contains(&drop.0.len());
                if is_plausible && self.session.is_member(player) {
                    link.read_crate(player, drop.0);
                }
                return;
            }
            Event::Host(HostPacket::PlayerReceivedDrop {
                player,
                item_definition,
                attributes,
            }) => {
                if self.session.is_member(player) {
                    let loot = Loot::from_pairs(item_definition, &attributes);
                    news.push(News::Round(Effect::GotDrop { player, loot }));
                }
                return;
            }
            Event::Host(packet) => {
                if let HostPacket::SerializedInventory { player, inventory }
                | HostPacket::SpawnPlayer {
                    player, inventory, ..
                } = &packet
                    && *player != link.me()
                    // Others could be named for ever. Whoever has just come is dressed when they
                    // get their body.
                    && self.session.is_member(*player)
                {
                    self.outfits.hear(link, *player, inventory.0.clone());
                }
                self.hear(packet)
            }
        };
        self.tell_news(effects, link, news);
    }

    /// Does this player's part of what has happened, and passes it on to the game.
    fn tell_news(&mut self, effects: Vec<Effect>, link: &mut dyn Link, news: &mut Vec<News>) {
        for effect in effects {
            self.follow_items(&effect, link);
            match effect {
                Effect::Tell(packet) => {
                    let is_death = matches!(packet, ClientPacket::PlayerDied { .. });
                    if self.session.send(link, &packet) && is_death {
                        self.empty_hands(link);
                    }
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
            Effect::Died { player, .. } if player == me => return self.empty_hands(link),
            _ => None,
        };
        self.tell(link, packet);
    }

    /// The dead carry nothing. That happens as soon as this player notices the own death
    /// (`PlayerStatus` `0x103C8C0`), and again when the host has decided it. The others have
    /// to hear it, or they see the last item in the hand of a player who comes back.
    fn empty_hands(&mut self, link: &mut dyn Link) {
        self.thrown_at = None;
        let packet = self.hands.clear(self.now);
        self.tell(link, packet);
    }

    fn tell(&mut self, link: &mut dyn Link, packet: Option<ClientPacket>) {
        if let Some(packet) = packet {
            self.session.send(link, &packet);
        }
    }

    fn hear(&mut self, packet: HostPacket) -> Vec<Effect> {
        match (packet, &mut self.round) {
            // The win screen has no round, but a winner and a chat.
            (HostPacket::ShowWinner { winner, prize }, _) => {
                vec![Effect::Winner { winner, prize }]
            }
            (HostPacket::ChatMessage { sender, name, text }, _) => shown_line(&text)
                .map(|text| Effect::Said {
                    player: sender,
                    name: trimmed(&name).chars().take(LONGEST_NAME).collect(),
                    text,
                })
                .into_iter()
                .collect(),
            (packet, Some(round)) => round.hear(packet),
            (_, None) => Vec::new(),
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

/// This player's line as it is shown and sent (`Chatbox.SendMessage` `0xEF54A0`). `None` for
/// what nobody would see.
fn own_line(text: &str, unwanted: &[String]) -> Option<String> {
    let mut line = trimmed(text);
    for word in unwanted {
        line = replace_word(&line, word, REPLACEMENT);
    }
    (!line.is_empty() && !is_hidden(&line)).then_some(line)
}

/// Somebody else's line as it is shown (`Chatbox.AppendMessage` `0xEF49B0`). The host passes
/// on whatever it gets.
fn shown_line(text: &str) -> Option<String> {
    (!is_hidden(text)).then(|| trimmed(text))
}

/// Every game hides lines that repeat a character too often (`Chatbox.HasConsecutiveChars`
/// `0xEF5220`).
fn is_hidden(line: &str) -> bool {
    let characters: Vec<char> = line.chars().collect();
    characters
        .chunk_by(|a, b| a == b)
        .any(|run| run.len() > LONGEST_REPETITION)
}

/// One line without double spaces (`Chatbox.TrimMessage` `0xEFB440`). Only the first
/// [`LONGEST_MESSAGE`] characters count, and .NET counts two for one outside of Unicode's
/// basic plane.
fn trimmed(text: &str) -> String {
    let mut left = LONGEST_MESSAGE;
    let short: String = text
        .chars()
        .take_while(|character| {
            let fits = character.len_utf16() <= left;
            left = left.saturating_sub(character.len_utf16());
            fits
        })
        .collect();
    let words = short.split_whitespace();
    let line = words.collect::<Vec<_>>().join(" ");
    line.replace(char::is_control, "")
}

#[cfg(test)]
mod tests {
    use super::super::items::BAT;
    use super::super::packet::{CHANNEL_FROM_HOST, ModeState};
    use super::super::transport::{MemoryLink, MemoryLobby, signed};
    use super::super::wire::Blob;
    use super::*;

    const HOST: PlayerId = 1;
    const ME: PlayerId = 2;
    const ANN: PlayerId = 3;

    fn line(text: &str) -> Option<String> {
        own_line(text, &[])
    }

    /// The others would see the last item in the hand of somebody who comes back to life.
    #[test]
    fn whoever_dies_tells_that_the_hands_are_empty() {
        let lobby = MemoryLobby::recorded();
        let mut host = lobby.join(HOST, "Host");
        let mut link = lobby.join(ME, "Me");
        let mut client = Client::new(0.0, &link, false);
        let mut now = 0.0;
        let mut hear = |client: &mut Client, link: &mut MemoryLink, packets: &[HostPacket]| {
            for packet in packets {
                host.send(ME, CHANNEL_FROM_HOST, packet.delivery(), &packet.encode());
            }
            // Longer than anything here has to wait.
            now += 1.5;
            let incoming = link.receive();
            client.update(now, link, &incoming, None)
        };
        hear(
            &mut client,
            &mut link,
            &[HostPacket::LoadMap { map: 14, mode: 4 }],
        );
        client.map_loaded();
        hear(&mut client, &mut link, &[]);
        hear(&mut client, &mut link, &[HostPacket::EnterGame]);
        assert!(client.scene_started(&mut link));
        let spawn = HostPacket::SpawnPlayer {
            player: ME,
            position: Vec3::ZERO,
            number: 1,
            streamer_mode: false,
            inventory: Blob(Vec::new()),
        };
        let bat = HostPacket::ForceGiveItem {
            item: BAT,
            object: 7,
        };
        let playing = HostPacket::GameModeTimer {
            seconds: 60.0,
            state: ModeState::Playing.into(),
        };
        hear(&mut client, &mut link, &[spawn, bat, playing]);
        assert_eq!(client.hands().held().map(|held| held.object), Some(7));
        lobby.take_sent();
        let blow = HostPacket::DamagePlayer {
            attacker: ME,
            target: ME,
            damage: 1000,
            direction: Vec3::X,
            item: -2,
        };
        hear(&mut client, &mut link, &[blow]);
        assert_eq!(client.hands().held(), None);
        let sent = lobby.take_sent().into_iter().filter(|sent| sent.from == ME);
        let sent = sent.filter_map(|sent| ClientPacket::decode(&sent.bytes).ok());
        let about_death: Vec<ClientPacket> = sent
            .filter(|packet| {
                matches!(
                    packet,
                    ClientPacket::PlayerDied { .. } | ClientPacket::ActiveItem { .. }
                )
            })
            .collect();
        assert!(
            matches!(
                about_death[..],
                [
                    ClientPacket::PlayerDied { .. },
                    ClientPacket::ActiveItem { item: -1 }
                ]
            ),
            "{about_death:?}"
        );
    }

    /// The others see somebody who changes in the lobby in the new clothes.
    #[test]
    fn the_host_hears_of_other_clothes_once() {
        let lobby = MemoryLobby::recorded();
        let mut host = lobby.join(HOST, "Host");
        let mut link = lobby.join(ME, "Me");
        let mut client = Client::new(0.0, &link, false);
        let map = HostPacket::LoadMap { map: 14, mode: 4 };
        host.send(ME, CHANNEL_FROM_HOST, map.delivery(), &map.encode());
        let mut tell = |now| {
            let incoming = link.receive();
            client.update(now, &mut link, &incoming, None);
            let sent = lobby.take_sent().into_iter().filter(|sent| sent.from == ME);
            let packets = sent.filter_map(|sent| ClientPacket::decode(&sent.bytes).ok());
            let lists = packets.filter_map(|packet| match packet {
                ClientPacket::SerializedInventory { inventory } => Some(inventory.0),
                _ => None,
            });
            lists.collect::<Vec<_>>()
        };
        tell(0.1);
        for hat in [205, 216] {
            lobby.dress(ME, &[(hat, "")]);
            assert_eq!(tell(0.2), [signed(ME, &[(hat, "")])]);
            assert!(tell(0.3).is_empty());
        }
    }

    /// What a player who has just come in notices of packets about items.
    struct Listener {
        host: MemoryLink,
        link: MemoryLink,
        client: Client,
    }

    impl Listener {
        fn new() -> Self {
            let lobby = MemoryLobby::new();
            let host = lobby.join(HOST, "Host");
            let link = lobby.join(ME, "Me");
            lobby.join(ANN, "Ann");
            let client = Client::new(0.0, &link, false);
            Self { host, link, client }
        }

        fn hear(&mut self, packet: &HostPacket) -> Vec<News> {
            let bytes = packet.encode();
            let delivery = packet.delivery();
            self.host.send(ME, CHANNEL_FROM_HOST, delivery, &bytes);
            let incoming = self.link.receive();
            let news = self.client.update(0.0, &mut self.link, &incoming, None);
            let news = news.into_iter();
            news.filter(|item| matches!(item, News::Round(_))).collect()
        }

        /// The host sends this list as what was in the crate of a player.
        fn open(&mut self, player: PlayerId, list: Vec<u8>) -> Vec<News> {
            let drop = Blob(list);
            self.hear(&HostPacket::SerializedDrop { player, drop })
        }
    }

    #[test]
    fn everybody_hears_what_was_in_a_crate() {
        let mut me = Listener::new();
        let opened = signed(ANN, &[(1000, ""), (200, "color:red;shiny:0.6")]);
        // Nobody can read it before there is a chat.
        assert_eq!(me.open(ANN, opened.clone()), []);
        let (winner, prize) = (ANN, 1);
        assert_eq!(me.hear(&HostPacket::ShowWinner { winner, prize }).len(), 1);
        // The first item is the crate itself.
        let hat = Effect::Unboxed {
            player: ANN,
            loot: Loot::read(200, "color:red;shiny:0.6"),
        };
        assert_eq!(me.open(ANN, opened.clone()), [News::Round(hat)]);

        // Nobody else can have opened it.
        assert_eq!(me.open(HOST, opened), []);
        assert_eq!(me.open(9, signed(9, &[(1000, ""), (200, "")])), []);
        for nonsense in [vec![], vec![1, 2, 3], vec![b'3'; LONGEST_LIST + 1]] {
            assert_eq!(me.open(ANN, nonsense), []);
        }
        let flood = signed(ANN, &[(200, ""); 500]);
        assert_eq!(me.open(ANN, flood).len(), MOST_UNBOXED);
    }

    #[test]
    fn everybody_hears_at_any_time_what_steam_has_given_somebody() {
        let mut me = Listener::new();
        let mut give = |player| {
            let pairs = [("rarity", "Common"), ("brand", "yike")];
            let pairs = pairs.map(|(name, value)| (name.to_owned(), value.to_owned()));
            me.hear(&HostPacket::PlayerReceivedDrop {
                player,
                item_definition: 1000,
                attributes: pairs.into(),
            })
        };
        // This player waits for the first map.
        let crab_box = Effect::GotDrop {
            player: ANN,
            loot: Loot::read(1000, "brand:yike"),
        };
        assert_eq!(give(ANN), [News::Round(crab_box)]);
        assert_eq!(give(ME).len(), 1);
        assert_eq!(give(9), [], "nobody has this number");
    }

    #[test]
    fn steam_knows_best_how_many_may_come() {
        let lobby = MemoryLobby::new();
        let mut host = lobby.join(HOST, "Host");
        let mut link = lobby.join(ME, "Me");
        let mut client = Client::new(0.0, &link, false);
        let mut limit = |told: Option<i32>| {
            if let Some(max_players) = told {
                let packet = HostPacket::LobbySettings {
                    proximity_chat: 1,
                    max_players,
                };
                host.send(ME, CHANNEL_FROM_HOST, packet.delivery(), &packet.encode());
            }
            let incoming = link.receive();
            client.update(0.0, &mut link, &incoming, None);
            client.rules().max_players
        };
        assert_eq!(limit(None), 40);
        assert_eq!(limit(Some(12)), 12);
        // An original host says it only once, and that can get lost.
        lobby.limit_members(15);
        assert_eq!(limit(None), 15);
        assert_eq!(limit(Some(-3)), 15);
    }

    #[test]
    fn chat_lines_are_cleaned_like_the_original() {
        assert_eq!(line("  hi   there\n"), Some("hi there".into()));
        assert_eq!(line(" \t "), None);
        assert_eq!(line("aaaa"), Some("aaaa".into()));
        assert_eq!(line("nooooo"), None);
        let long = "ab".repeat(100);
        assert_eq!(line(&long).map(|line| line.len()), Some(80));
        // The spaces count before they are taken out.
        let spaced = "a  ".repeat(100);
        assert_eq!(line(&spaced).map(|line| line.len()), Some(2 * 27 - 1));
        // Every crab is two characters for .NET, and two bytes on the wire.
        let crabs = "\u{1f980}!".repeat(40);
        let sent = line(&crabs).expect("a normal line");
        assert_eq!(sent.encode_utf16().count(), 80);
    }

    #[test]
    fn the_names_of_a_changed_host_are_cut() {
        let link = MemoryLobby::new().join(ME, "Me");
        let mut client = Client::new(0.0, &link, false);
        let mut name_of = |name: String| {
            let text = "hi".to_owned();
            let packet = HostPacket::ChatMessage {
                sender: HOST,
                name,
                text,
            };
            match &client.hear(packet)[..] {
                [Effect::Said { name, .. }] => name.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(name_of("Ann".into()), "Ann");
        assert_eq!(name_of("Ann\nBob: hello".into()), "Ann Bob: hello");
        assert_eq!(name_of("\n".repeat(5000)), "");
        assert_eq!(name_of("ab".repeat(5000)), "ab".repeat(16));
    }

    #[test]
    fn unwanted_words_are_replaced_wherever_they_are() {
        let unwanted = ["pest".to_owned(), "a.b".to_owned()];
        let line = |text| own_line(text, &unwanted);
        assert_eq!(
            line("tempestuous a.b axb"),
            Some("temmuckuous muck axb".into())
        );
        // The words go before anybody looks for repetitions.
        let hidden = own_line("oooooh", &["oooo".to_owned()]);
        assert_eq!(hidden, Some("muckoh".into()));
    }

    #[test]
    fn lines_of_others_are_cleaned_but_keep_their_words() {
        assert_eq!(shown_line("a  b\nc"), Some("a b c".into()));
        assert_eq!(shown_line("noooooo"), None);
        let flood = shown_line(&"xy".repeat(5000)).expect("it is cut");
        assert_eq!(flood.len(), LONGEST_MESSAGE);
    }
}
