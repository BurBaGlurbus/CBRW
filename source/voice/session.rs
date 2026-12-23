//! Who takes part in the voice chat, and the way of every piece of speech.
//!
//! The host runs the voice server and takes part like everybody else. A guest asks the server
//! for a number ([`Message::Hello`], [`Message::Welcome`]) and tells it of themselves
//! ([`Message::State`]), which it passes on to all. Speech goes straight to everybody who can
//! be reached, and through the server to the rest ([`Message::Relay`]).
//!
//! The original sends all of this unreliably and repeats only its first question, so a message
//! that gets lost there can be missing for long. Here only speech, that question and the answer
//! to a message of an old session are sent unreliably, and what an original has lost is learnt
//! from the players themselves.

use super::wire::{
    Channel, Flaw, LARGEST_MESSAGE, Member, Message, Packing, Piece, TO_CLIENTS, TO_SERVER,
};
use crate::net::budget::Budget;
use crate::net::clock::Repeat;
use crate::net::packet::{Delivery, PlayerId, short};
use crate::net::transport::{Connection, Incoming, Link};
use bevy::log::info;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

/// Seconds until a guest asks the server again (`0xAB52F0`).
const PATIENCE: f64 = 2.0;
/// Seconds until the server hears once more that this player takes part, and the others that
/// they can reach this player directly (`0x114A570`).
const REMINDER: f64 = 23.0;
/// Seconds between two looks for players who can be reached now.
const LOOK_AROUND: f64 = 0.5;
/// The server does not listen to another greeting of the same guest so soon.
const PAUSE: f64 = 1.0;
/// Whoever has been spoken to hears this player for so many seconds more, which leaves the end
/// of the last word (`VoiceBroadcastTrigger`, "Activation" fader).
const LINGER: f64 = 0.15;
/// The last piece comes at once. Without it the microphone has gone.
const LAST_PIECE: f64 = 0.5;
/// How loud all voices travel, compared with what the microphone heard (`0xEE08E0`).
const VOLUME: f32 = 2.0;
/// One message cannot name more. With [`LONGEST_PIECE`] it still fits into a relay.
const MOST_LISTENERS: usize = 64;
/// Bytes of sound in one message.
pub const LONGEST_PIECE: usize = 600;
const _: () = assert!(26 + 6 * MOST_LISTENERS + LONGEST_PIECE <= LARGEST_MESSAGE);
/// The log names so many useless messages, and so many other events. Others decide how often
/// those happen.
const MOST_FLAWS: usize = 20;
const MOST_REMARKS: usize = 500;

/// The place that the server has given this player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seat {
    session: u32,
    number: u16,
}

/// Somebody else who takes part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Partner {
    number: u16,
    packing: Packing,
}

/// A piece of speech for this player.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub from: PlayerId,
    /// The speaker's number in the voice chat.
    pub number: u16,
    pub packing: Packing,
    /// Counts the speeches of the speaker, modulo 128.
    pub speech: u8,
    /// Counts the pieces of the speaker.
    pub count: u16,
    /// 0 to 2.
    pub volume: f32,
    /// The speaker says no more to this player.
    pub is_last: bool,
    pub sound: Vec<u8>,
}

/// This player speaks to somebody.
#[derive(Debug, Clone, Copy)]
struct Line {
    to: PlayerId,
    /// When this player last wanted it.
    wanted: f64,
    /// A piece has gone out. Nobody hears a speech whose first piece is the last one.
    has_begun: bool,
    /// The next piece is the last one.
    is_closing: bool,
}

/// This player's part in the voice chat of a lobby.
pub struct Talk {
    me: PlayerId,
    host: PlayerId,
    /// This player is the host.
    server: Option<Server>,
    seat: Option<Seat>,
    /// The server may have given up the number of this player, so they ask for one again. The
    /// old one is used until the answer comes.
    needs_seat: bool,
    /// The connection to the host was open in the last frame.
    is_connected: bool,
    partners: BTreeMap<PlayerId, Partner>,
    /// What the server has said of others before its welcome arrived.
    early: Vec<(u32, Member)>,
    /// Everybody in the lobby, and how often they have left it before.
    members: BTreeMap<PlayerId, u32>,
    /// Whom the host has sent away, and how often they had left the lobby before.
    dismissed: BTreeMap<PlayerId, u32>,
    /// Who has been told that they can reach this player directly.
    greeted: HashSet<PlayerId>,
    hello: Repeat,
    reminder: Repeat,
    look: Repeat,
    lines: Vec<Line>,
    /// Counts the speeches to each listener, modulo 128. The original has one number for all,
    /// so somebody who has missed 64 speeches or more takes the next ones for old and hears
    /// nothing for a while (`0xE429F0`).
    speeches: HashMap<PlayerId, u8>,
    /// Counts the own pieces.
    count: u16,
    heard: Vec<Heard>,
    flaws: HashSet<(PlayerId, Flaw)>,
    remarks: usize,
}

impl Talk {
    /// Starts in a lobby that this player has just entered or created.
    pub fn new(link: &dyn Link) -> Self {
        let (me, host) = (link.me(), link.owner());
        Self {
            me,
            host,
            server: (me == host).then(Server::new),
            seat: None,
            needs_seat: true,
            is_connected: false,
            partners: BTreeMap::new(),
            early: Vec::new(),
            members: BTreeMap::new(),
            dismissed: BTreeMap::new(),
            greeted: HashSet::new(),
            hello: Repeat::at_once(PATIENCE),
            reminder: Repeat::at_once(REMINDER),
            look: Repeat::at_once(LOOK_AROUND),
            lines: Vec::new(),
            speeches: HashMap::new(),
            count: 0,
            heard: Vec::new(),
            flaws: HashSet::new(),
            remarks: 0,
        }
    }

    /// Whether somebody takes part. An original without voice chat, or one whose voice chat
    /// has ended with an error, does not.
    pub fn knows(&self, player: PlayerId) -> bool {
        self.partners.contains_key(&player)
    }

    /// Whether anybody else takes part.
    pub fn has_company(&self) -> bool {
        !self.partners.is_empty()
    }

    /// Runs once in every frame with everything that `link` has received.
    pub fn update(&mut self, now: f64, link: &mut dyn Link, incoming: &[Incoming]) {
        self.heard.clear();
        self.follow_members(link);
        self.watch_connection(link);
        for message in incoming {
            let Incoming {
                from,
                channel,
                ref bytes,
            } = *message;
            if !self.members.contains_key(&from) {
                continue;
            }
            match channel {
                TO_CLIENTS => self.hear(link, from, bytes),
                TO_SERVER => {
                    let answer = self
                        .server
                        .as_mut()
                        .map(|server| server.hear(now, link, from, bytes));
                    if let Some(Err(flaw)) = answer {
                        self.wonder(from, flaw);
                    }
                }
                _ => {}
            }
        }
        if self.needs_seat {
            if self.hello.is_due(now) {
                let hello = Message::Hello {
                    name: self.me.to_string(),
                    packing: Packing::OPUS,
                };
                link.send(self.host, TO_SERVER, Delivery::Unreliable, &hello.bytes());
            }
        } else if let Some(seat) = self.seat {
            if self.reminder.is_due(now) {
                self.introduce(link, seat);
            }
            if self.look.is_due(now) {
                self.greet(link, seat);
            }
        }
    }

    /// An original host gives up the number of a guest in the same moment in which it closes the
    /// connection to them (`0x1156F20`). It still believes a guest who goes on to use the number
    /// (`0xFA58B0`), and then the next one who comes gets the same.
    fn watch_connection(&mut self, link: &dyn Link) {
        if self.server.is_some() {
            return;
        }
        let is_connected = link.connection(self.host) == Connection::Open;
        self.needs_seat |= self.is_connected && !is_connected;
        self.is_connected = is_connected;
    }

    fn follow_members(&mut self, link: &mut dyn Link) {
        let is_server = self.server.is_some();
        let departures = |player| match player {
            // This host is here without a break.
            me if me == self.me && is_server => 0,
            other => link.departures(other),
        };
        let members = link.members().into_iter();
        let mut present: BTreeMap<PlayerId, u32> =
            members.map(|player| (player, departures(player))).collect();
        self.dismissed
            .retain(|player, departures| present.get(player) == Some(departures));
        present.retain(|player, _| !self.dismissed.contains_key(player));
        if present == self.members {
            return;
        }
        let before = std::mem::replace(&mut self.members, present);
        for (player, departures) in before {
            if self.members.get(&player) != Some(&departures) {
                self.forget(player);
                self.needs_seat |= player == self.me;
                if let Some(server) = &mut self.server {
                    server.remove(link, player);
                }
            }
        }
    }

    /// The host, who is this player, has sent somebody away.
    pub fn dismiss(&mut self, link: &dyn Link, player: PlayerId) {
        self.dismissed.insert(player, link.departures(player));
    }

    fn forget(&mut self, player: PlayerId) {
        self.partners.remove(&player);
        self.greeted.remove(&player);
        self.speeches.remove(&player);
        // The original sends them no last piece either (`0xABBF40`).
        self.lines.retain(|line| line.to != player);
    }

    /// Everything that members receive from the server and from each other. An original
    /// believes everybody; the server's words only count here if they come from the host.
    fn hear(&mut self, link: &dyn Link, from: PlayerId, bytes: &[u8]) {
        let is_server = from == self.host;
        let sits_in = |session: u32| self.seat.is_some_and(|seat| seat.session == session);
        match Message::read(bytes) {
            // The server has begun a new session, and has just been asked because the connection
            // to the host was broken for a moment.
            Ok(Message::Welcome { session, .. })
                if is_server
                    && self.seat.is_some()
                    && !sits_in(session)
                    && self.reaches_anybody(link) =>
            {
                self.needs_seat = false;
            }
            Ok(Message::Welcome {
                session,
                number,
                members,
            }) if is_server => self.sit_down(Seat { session, number }, members),
            Ok(Message::State { session, member }) if is_server => {
                if sits_in(session) {
                    self.meet(member);
                } else if self.seat.is_none() && self.early.len() < self.members.len() {
                    self.early.push((session, member));
                }
            }
            Ok(Message::Gone { session, number }) if is_server && sits_in(session) => {
                let mut partners = self.partners.iter();
                let gone = partners.find(|(_, partner)| partner.number == number);
                if let Some((&player, _)) = gone {
                    self.forget(player);
                }
            }
            // The server has started anew. An original does not mind (`0xC07120`): everybody
            // stays in the old session and goes on talking directly, and whoever went to the new
            // one would be alone there.
            Ok(Message::WrongSession { session })
                if is_server && !self.needs_seat && !sits_in(session) =>
            {
                if !self.reaches_anybody(link) {
                    self.remark(format_args!("the host has begun a new session"));
                    self.needs_seat = true;
                }
            }
            Ok(Message::Direct { session, number }) if sits_in(session) => {
                self.believe(from, number);
            }
            Ok(Message::Speech { session, piece }) if sits_in(session) => {
                if !is_server {
                    self.believe(from, piece.from);
                }
                self.listen(from, &piece);
            }
            Ok(_) => {}
            Err(flaw) => self.wonder(from, flaw),
        }
    }

    /// Whether this player can talk to somebody without the server.
    fn reaches_anybody(&self, link: &dyn Link) -> bool {
        let mut partners = self.partners.keys();
        partners.any(|&player| link.connection(player) == Connection::Open)
    }

    fn wonder(&mut self, from: PlayerId, flaw: Flaw) {
        if self.flaws.len() < MOST_FLAWS && self.flaws.insert((from, flaw)) {
            info!("Ignored a voice message of player {}: {flaw}", short(from));
        }
    }

    fn remark(&mut self, event: fmt::Arguments) {
        if self.remarks < MOST_REMARKS {
            self.remarks += 1;
            info!("Voice chat: {event}");
        }
    }

    /// The server has given this player a number (`0xD86C50`).
    fn sit_down(&mut self, seat: Seat, members: Vec<Member>) {
        if self.seat != Some(seat) {
            let number = seat.number;
            self.remark(format_args!(
                "the host has given this player the number {number}"
            ));
        }
        (self.seat, self.needs_seat) = (Some(seat), false);
        // The states of all others follow.
        self.partners.clear();
        self.greeted.clear();
        let early = std::mem::take(&mut self.early);
        let early = early.into_iter().filter(|&(of, _)| of == seat.session);
        for member in members.into_iter().chain(early.map(|(_, member)| member)) {
            self.meet(member);
        }
        // The server waits to hear of this player.
        self.reminder = Repeat::at_once(REMINDER);
    }

    /// Tells the server of this player. The others hear of it, too, and are greeted next.
    fn introduce(&mut self, link: &mut dyn Link, seat: Seat) {
        let state = Message::State {
            session: seat.session,
            member: Member {
                name: self.me.to_string(),
                number: seat.number,
                packing: Packing::OPUS,
            },
        };
        link.send(self.host, TO_SERVER, Delivery::Reliable, &state.bytes());
        self.greeted.clear();
    }

    /// Tells everybody who can be reached that they can answer directly. Without this an
    /// original sends everything through the server (`0x114B850`).
    fn greet(&mut self, link: &mut dyn Link, seat: Seat) {
        let direct = Message::Direct {
            session: seat.session,
            number: seat.number,
        };
        let direct = direct.bytes();
        for &player in self.members.keys().filter(|&&player| player != self.me) {
            if link.connection(player) != Connection::Open {
                self.greeted.remove(&player);
            } else if self.greeted.insert(player) {
                link.send(player, TO_CLIENTS, Delivery::Reliable, &direct);
            }
        }
    }

    /// The server says who somebody is.
    fn meet(&mut self, member: Member) {
        let Ok(player) = member.name.parse::<PlayerId>() else {
            return;
        };
        if player == self.me {
            return;
        }
        let partner = Partner {
            number: member.number,
            packing: member.packing,
        };
        self.partners
            .retain(|&other, of| other == player || of.number != partner.number);
        if self.partners.insert(player, partner) != Some(partner) {
            self.remark(format_args!("player {} takes part", short(player)));
            // What they have been told before may have come too early for them.
            self.greeted.remove(&player);
        }
    }

    /// A player says which number they have. The server has said it before, but an original one
    /// says it only once, and the message can get lost. That also counts for somebody whom the
    /// server has just sent away: an original one does so before it welcomes them again.
    fn believe(&mut self, player: PlayerId, number: u16) {
        let is_taken = self
            .partners
            .values()
            .any(|partner| partner.number == number)
            || self.seat.is_some_and(|seat| seat.number == number);
        if !is_taken && player != self.me {
            self.meet(Member {
                name: player.to_string(),
                number,
                packing: Packing::OPUS,
            });
        }
    }

    /// Takes a piece of speech if it is meant for this player (`0xA86620`).
    fn listen(&mut self, from: PlayerId, piece: &Piece) {
        let Some(seat) = self.seat else { return };
        let mut partners = self.partners.iter();
        let Some((&speaker, partner)) = partners.find(|(_, partner)| partner.number == piece.from)
        else {
            return;
        };
        // Only the server passes on what others say.
        if speaker != from && from != self.host {
            return;
        }
        let channels = piece.channels.iter();
        let own = channels.filter(|channel| !channel.is_room && channel.to == seat.number);
        let volume = own.clone().map(|channel| channel.volume).reduce(f32::max);
        let Some(volume) = volume else { return };
        self.heard.push(Heard {
            from: speaker,
            number: partner.number,
            packing: partner.packing,
            speech: piece.speech,
            count: piece.count,
            volume,
            is_last: own.clone().all(|channel| channel.is_last),
            sound: piece.sound.to_vec(),
        });
    }

    /// Everything that the last [`update`](Self::update) has brought for this player.
    pub fn heard(&self) -> &[Heard] {
        &self.heard
    }

    /// Says in every frame to whom this player wants to speak now: nobody while the player is
    /// silent. Those who do not take part are left out.
    pub fn address(&mut self, now: f64, listeners: &[PlayerId]) {
        for &to in listeners {
            if let Some(line) = self.lines.iter_mut().find(|line| line.to == to) {
                (line.wanted, line.is_closing) = (now, false);
            } else if self.partners.contains_key(&to) && self.lines.len() < MOST_LISTENERS {
                self.lines.push(Line {
                    to,
                    wanted: now,
                    has_begun: false,
                    is_closing: false,
                });
            }
        }
        for line in &mut self.lines {
            line.is_closing |= line.has_begun && now - line.wanted >= LINGER;
        }
        self.hang_up(|line| now - line.wanted >= LINGER + LAST_PIECE);
    }

    /// The next speech to these listeners has another number.
    fn hang_up(&mut self, is_over: impl Fn(&Line) -> bool) {
        for line in self.lines.extract_if(.., |line| is_over(line)) {
            let speech = self.speeches.entry(line.to).or_default();
            *speech = (*speech + 1) % 128;
        }
    }

    /// The microphone has been opened again, and nobody has counted how long that took. In the
    /// same speech an original would take all that follows for late and throw it away.
    pub fn begin_anew(&mut self) {
        self.hang_up(|line| line.has_begun);
    }

    /// So many pieces will never come. The listeners take the numbers for the time.
    pub fn skip(&mut self, pieces: u16) {
        self.count = self.count.wrapping_add(pieces);
    }

    /// Whether somebody waits for the next piece of sound.
    pub fn is_speaking(&self) -> bool {
        !self.lines.is_empty()
    }

    /// Sends a piece of speech to everybody whom this player speaks to (`0xAC6370`). There has
    /// to be one for every 40 ms, because the listeners take its number for the time.
    pub fn speak(&mut self, link: &mut dyn Link, sound: &[u8]) {
        let Some(seat) = self.seat else { return };
        let mut groups: BTreeMap<u8, Vec<Line>> = BTreeMap::new();
        for line in &self.lines {
            let speech = self.speeches.get(&line.to).copied().unwrap_or(0);
            groups.entry(speech).or_default().push(*line);
        }
        for (speech, lines) in groups {
            self.send(link, seat, speech, &lines, sound);
        }
        self.count = self.count.wrapping_add(1);
        self.hang_up(|line| line.is_closing);
        for line in &mut self.lines {
            line.has_begun = true;
        }
    }

    /// One message for all listeners who have heard the same number of speeches.
    fn send(&self, link: &mut dyn Link, seat: Seat, speech: u8, lines: &[Line], sound: &[u8]) {
        let mut channels = Vec::new();
        let mut far = Vec::new();
        let mut near = Vec::new();
        for line in lines {
            let Some(&Partner { number, .. }) = self.partners.get(&line.to) else {
                continue;
            };
            channels.push(Channel {
                to: number,
                is_room: false,
                is_placed: true,
                is_last: line.is_closing,
                priority: 0,
                opening: 0,
                volume: if line.is_closing { 0.0 } else { VOLUME },
            });
            if link.connection(line.to) == Connection::Open {
                near.push(line.to);
            } else {
                far.push(number);
            }
        }
        if channels.is_empty() || sound.len() > LONGEST_PIECE {
            return;
        }
        let session = seat.session;
        let piece = Piece {
            from: seat.number,
            speech,
            count: self.count,
            channels,
            sound,
        };
        let speech = Message::Speech { session, piece }.bytes();
        for player in near {
            link.send(player, TO_CLIENTS, Delivery::Unreliable, &speech);
        }
        if !far.is_empty() {
            let relay = Message::Relay {
                session,
                to: far,
                message: &speech,
            };
            let relay = relay.bytes();
            link.send(self.host, TO_SERVER, Delivery::Unreliable, &relay);
        }
    }
}

/// The host's part.
struct Server {
    /// Names this voice chat in all messages, so that nobody mixes it up with an older one.
    session: u32,
    /// In the order of their coming.
    guests: Vec<Guest>,
    next_number: u16,
    budgets: HashMap<PlayerId, Budget>,
}

struct Guest {
    player: PlayerId,
    number: u16,
    /// When they have greeted.
    since: f64,
    packing: Packing,
}

impl Server {
    fn new() -> Self {
        Self {
            // `0xAA7890`.
            session: fastrand::u32(1..0x7FFF_FFFF),
            guests: Vec::new(),
            next_number: 0,
            budgets: HashMap::new(),
        }
    }

    /// Everything that members send to the server.
    fn hear(
        &mut self,
        now: f64,
        link: &mut dyn Link,
        from: PlayerId,
        bytes: &[u8],
    ) -> Result<(), Flaw> {
        let budget = self.budgets.entry(from).or_default();
        if !budget.pay(now, bytes.len()) {
            return Ok(());
        }
        let message = Message::read(bytes)?;
        if let Message::State { session, .. } | Message::Relay { session, .. } = message
            && session != self.session
        {
            let session = self.session;
            let right = Message::WrongSession { session };
            link.send(from, TO_CLIENTS, Delivery::Unreliable, &right.bytes());
            return Ok(());
        }
        match message {
            Message::Hello { name, packing } => self.welcome(now, link, from, &name, packing),
            Message::State { member, .. } => match self.number(from) {
                // They have been away for a moment, and may not know that they were.
                None => self.welcome(now, link, from, &member.name, member.packing),
                Some(number) if number == member.number && member.name == from.to_string() => {
                    let session = self.session;
                    let state = Message::State { session, member }.bytes();
                    for guest in &self.guests {
                        link.send(guest.player, TO_CLIENTS, Delivery::Reliable, &state);
                    }
                }
                Some(_) => {}
            },
            Message::Relay { to, message, .. } => self.pass_on(link, from, &to, message),
            _ => {}
        }
        Ok(())
    }

    fn number(&self, player: PlayerId) -> Option<u16> {
        let mut guests = self.guests.iter();
        Some(guests.find(|guest| guest.player == player)?.number)
    }

    /// `0xFA5940`.
    fn welcome(
        &mut self,
        now: f64,
        link: &mut dyn Link,
        player: PlayerId,
        name: &str,
        packing: Packing,
    ) {
        let mut guests = self.guests.iter();
        let is_too_soon = guests.any(|guest| guest.player == player && now - guest.since < PAUSE);
        // Whoever calls themselves somebody else would take over their voice.
        if is_too_soon || name != player.to_string() {
            return;
        }
        self.remove(link, player);
        let is_free = |number: &u16| self.guests.iter().all(|guest| guest.number != *number);
        let mut numbers = (0..=u16::MAX).map(|step| self.next_number.wrapping_add(step));
        let Some(number) = numbers.find(is_free) else {
            return;
        };
        self.next_number = number.wrapping_add(1);
        self.guests.push(Guest {
            player,
            number,
            since: now,
            packing,
        });
        let session = self.session;
        let welcome = Message::Welcome {
            session,
            number,
            members: Vec::new(),
        };
        let states = self.guests.iter().map(|guest| Message::State {
            session,
            member: Member {
                name: guest.player.to_string(),
                number: guest.number,
                packing: guest.packing,
            },
        });
        for message in std::iter::once(welcome).chain(states) {
            link.send(player, TO_CLIENTS, Delivery::Reliable, &message.bytes());
        }
    }

    fn remove(&mut self, link: &mut dyn Link, player: PlayerId) {
        let Some(number) = self.number(player) else {
            return;
        };
        self.guests.retain(|guest| guest.player != player);
        let session = self.session;
        let gone = Message::Gone { session, number }.bytes();
        for guest in &self.guests {
            link.send(guest.player, TO_CLIENTS, Delivery::Reliable, &gone);
        }
    }

    /// Unlike the original (`0xFA3EA0`), this looks into the message. An incomplete one would
    /// end the voice chat of an original for a while.
    fn pass_on(&self, link: &mut dyn Link, from: PlayerId, to: &[u16], message: &[u8]) {
        let Ok(Message::Speech { session, piece }) = Message::read(message) else {
            return;
        };
        if session != self.session || self.number(from) != Some(piece.from) {
            return;
        }
        for guest in &self.guests {
            if guest.player != from && to.contains(&guest.number) {
                link.send(guest.player, TO_CLIENTS, Delivery::Unreliable, message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::transport::{MemoryLink, MemoryLobby, Sent};

    const FRAME: f64 = 1.0 / 60.0;
    const HOST: PlayerId = 76_561_198_000_000_001;
    const ANN: PlayerId = 76_561_198_000_000_002;
    const BOB: PlayerId = 76_561_198_000_000_003;
    const CARL: PlayerId = 76_561_198_000_000_004;

    struct Seated {
        link: MemoryLink,
        talk: Talk,
        heard: Vec<Heard>,
    }

    /// A lobby whose members only use the voice chat.
    struct Party {
        lobby: MemoryLobby,
        now: f64,
        seats: BTreeMap<PlayerId, Seated>,
    }

    impl Party {
        fn new(players: &[PlayerId]) -> Self {
            let mut party = Self {
                lobby: MemoryLobby::recorded(),
                now: 100.0,
                seats: BTreeMap::new(),
            };
            for &player in players {
                party.come(player);
                party.run(0.2);
            }
            party.run(1.0);
            party.lobby.take_sent();
            party
        }

        fn come(&mut self, player: PlayerId) {
            let link = self.lobby.join(player, "Somebody");
            let talk = Talk::new(&link);
            let heard = Vec::new();
            self.seats.insert(player, Seated { link, talk, heard });
        }

        fn leave(&mut self, player: PlayerId) {
            self.lobby.leave(player);
            self.seats.remove(&player);
        }

        fn step(&mut self) {
            self.now += FRAME;
            for Seated { link, talk, heard } in self.seats.values_mut() {
                let incoming = link.receive();
                talk.update(self.now, link, &incoming);
                heard.extend_from_slice(talk.heard());
            }
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds / FRAME).round() as usize {
                self.step();
            }
        }

        fn say(&mut self, player: PlayerId, to: &[PlayerId], sound: &[u8]) {
            let now = self.now;
            let Seated { link, talk, .. } = self.seats.get_mut(&player).unwrap();
            talk.address(now, to);
            talk.speak(link, sound);
        }

        fn talk(&self, player: PlayerId) -> &Talk {
            &self.seats[&player].talk
        }

        fn take_heard(&mut self, player: PlayerId) -> Vec<Heard> {
            std::mem::take(&mut self.seats.get_mut(&player).unwrap().heard)
        }

        /// The number that everybody has, if all agree.
        fn number(&self, player: PlayerId) -> u16 {
            let number = self.talk(player).seat.unwrap().number;
            for (&other, seated) in &self.seats {
                if other != player {
                    assert_eq!(seated.talk.partners[&player].number, number);
                }
            }
            number
        }

        fn session(&self) -> u32 {
            self.talk(HOST).seat.unwrap().session
        }

        /// Lets somebody send bytes that this program would not send.
        fn forge(&mut self, from: PlayerId, to: PlayerId, channel: u32, message: &Message) {
            let bytes = message.bytes();
            let message = Incoming {
                from,
                channel,
                bytes,
            };
            self.lobby.inject(to, message);
        }
    }

    /// Type of a message.
    fn kind(sent: &Sent) -> u8 {
        sent.bytes[2]
    }

    #[test]
    fn everybody_gets_to_know_everybody() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        let numbers: Vec<u16> = [HOST, ANN, BOB].map(|player| party.number(player)).into();
        assert_eq!(numbers, [0, 1, 2]);

        // Carl does what the original does, in the same order.
        party.come(CARL);
        party.run(1.0);
        assert_eq!(party.number(CARL), 3);
        let sent = party.lobby.take_sent();
        let sent_by = |player, to| -> Vec<u8> {
            let messages = sent.iter();
            let messages = messages.filter(|sent| (sent.from, sent.to) == (player, to));
            messages.map(kind).collect()
        };
        assert_eq!(sent_by(CARL, HOST), [4, 1, 11]);
        assert_eq!(sent_by(CARL, ANN), [11]);
        // A welcome, the states of all four and then the one that Carl has sent. The greetings
        // of the others can come at any time.
        let mut answers = sent_by(HOST, CARL);
        answers.retain(|&kind| kind != 11);
        assert_eq!(answers, [5, 1, 1, 1, 1, 1]);
        assert!(sent_by(ANN, CARL).contains(&11));
    }

    #[test]
    fn speech_reaches_those_it_is_meant_for() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        for sound in 0..3 {
            party.say(ANN, &[HOST], &[sound; 30]);
            party.run(0.04);
        }
        let heard = party.take_heard(HOST);
        assert_eq!(heard.len(), 3);
        for (number, piece) in heard.iter().enumerate() {
            assert_eq!(piece.from, ANN);
            assert_eq!(usize::from(piece.count), number);
            assert_eq!(piece.sound, [number as u8; 30]);
            assert_eq!((piece.speech, piece.volume, piece.is_last), (0, 2.0, false));
        }
        assert_eq!(party.take_heard(BOB), []);

        // Ann turns to Bob, and the host hears that she says no more to them.
        for _ in 0..5 {
            party.run(0.04);
            party.say(ANN, &[BOB], &[7]);
        }
        party.step();
        let to_the_host = party.take_heard(HOST);
        assert!(to_the_host.last().unwrap().is_last);
        assert!(to_the_host.iter().rev().skip(1).all(|piece| !piece.is_last));
        assert_eq!(to_the_host.last().unwrap().volume, 0.0);
        let to_bob = party.take_heard(BOB);
        assert_eq!(to_bob.len(), 5);
        assert!(
            to_bob
                .iter()
                .all(|piece| !piece.is_last && piece.speech == 0)
        );
    }

    #[test]
    fn speeches_are_counted_for_each_listener() {
        let mut party = Party::new(&[HOST, ANN, BOB, CARL]);
        party.lobby.block(ANN, HOST, false);
        party.lobby.block(ANN, CARL, true);
        // The host has heard Ann's first speech and hears nothing of the next 70.
        let mut speeches = 0;
        for number in 0..71 {
            let to: &[PlayerId] = if number == 0 {
                &[HOST, BOB, CARL]
            } else {
                &[BOB, CARL]
            };
            party.say(ANN, to, &[1]);
            party.run(0.2);
            party.say(ANN, &[], &[2]);
            party.run(0.1);
            speeches += 1;
        }
        party.say(ANN, &[HOST, BOB, CARL], &[3]);
        party.run(0.1);
        let last = |heard: Vec<Heard>| heard.last().map(|piece| (piece.speech, piece.count));
        assert_eq!(last(party.take_heard(HOST)), Some((1, 142)));
        assert_eq!(last(party.take_heard(BOB)), Some((speeches, 142)));
        assert_eq!(last(party.take_heard(CARL)), Some((speeches, 142)));
        // The two who have heard the same share a message, as in the original.
        party.lobby.take_sent();
        party.say(ANN, &[HOST, BOB, CARL], &[4]);
        party.run(0.1);
        let sent = party.lobby.take_sent();
        assert_eq!(sent.iter().filter(|sent| kind(sent) == 8).count(), 1);
    }

    /// The example of a key that is held for 0.2 s and, 0.8 s later, for 0.1 s. The original
    /// numbers its messages like this.
    #[test]
    fn speeches_and_pieces_are_counted_as_in_the_original() {
        let mut party = Party::new(&[HOST, ANN]);
        let start = party.now;
        let mut sound_since = None;
        while party.now < start + 2.0 {
            let since = party.now - start;
            let is_held = since < 0.2 || (1.0..1.1).contains(&since);
            let now = party.now;
            let Seated { link, talk, .. } = party.seats.get_mut(&ANN).unwrap();
            talk.address(now, if is_held { &[HOST] } else { &[] });
            // The microphone only fills a piece while somebody waits for it.
            if talk.is_speaking() {
                let begin = *sound_since.get_or_insert(now);
                if now - begin >= 0.04 {
                    talk.speak(link, &[1]);
                    sound_since = Some(begin + 0.04);
                }
            }
            if !talk.is_speaking() {
                sound_since = None;
            }
            party.step();
        }
        let heard = party.take_heard(HOST);
        let speech = |number| {
            let pieces = heard.iter().filter(move |piece| piece.speech == number);
            pieces.map(|piece| piece.count).collect::<Vec<_>>()
        };
        let (first, second) = (speech(0), speech(1));
        assert!((8..=10).contains(&first.len()), "{first:?}");
        assert!((5..=7).contains(&second.len()), "{second:?}");
        let counts: Vec<u16> = first.iter().chain(&second).copied().collect();
        assert_eq!(counts, (0..heard.len() as u16).collect::<Vec<_>>());
        let last: Vec<u16> = heard
            .iter()
            .filter(|piece| piece.is_last)
            .map(|piece| piece.count)
            .collect();
        assert_eq!(last, [*first.last().unwrap(), *second.last().unwrap()]);
    }

    #[test]
    fn a_microphone_that_is_opened_again_begins_a_new_speech() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        party.say(ANN, &[HOST], &[1]);
        // Bob waits for the first word, which has not been recorded yet.
        let now = party.now;
        let talk = &mut party.seats.get_mut(&ANN).unwrap().talk;
        talk.address(now, &[HOST, BOB]);
        talk.begin_anew();
        assert!(talk.is_speaking());
        party.say(ANN, &[HOST, BOB], &[2]);
        party.run(0.1);
        let mut heard = |player| -> Vec<(u8, u16)> {
            let heard = party.take_heard(player);
            let pieces = heard.iter().map(|piece| (piece.speech, piece.count));
            pieces.collect()
        };
        assert_eq!(heard(HOST), [(0, 0), (1, 1)]);
        assert_eq!(heard(BOB), [(0, 1)]);
    }

    #[test]
    fn the_server_helps_when_two_players_cannot_reach_each_other() {
        let mut party = Party::new(&[HOST, ANN, BOB, CARL]);
        party.lobby.block(ANN, BOB, true);
        party.say(ANN, &[HOST, BOB, CARL], &[1, 2, 3]);
        party.run(0.1);
        for player in [HOST, BOB, CARL] {
            let heard = party.take_heard(player);
            assert_eq!(heard.len(), 1, "{player}");
            assert_eq!((heard[0].from, &heard[0].sound[..]), (ANN, &[1, 2, 3][..]));
        }
        let sent = party.lobby.take_sent();
        let relays: Vec<_> = sent.iter().filter(|sent| kind(sent) == 8).collect();
        assert_eq!(relays.len(), 1);
        assert_eq!((relays[0].from, relays[0].to), (ANN, HOST));
    }

    #[test]
    fn a_player_is_known_even_if_the_server_forgets_to_name_them() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        let number = party.number(BOB);
        for lost in [ANN, BOB] {
            let talk = &mut party.seats.get_mut(&lost).unwrap().talk;
            talk.partners.retain(|&player, _| player == HOST);
        }
        party.say(HOST, &[ANN], &[1]);
        assert!(!party.talk(ANN).knows(BOB));
        // The reminder of Bob names the number, and so would everything Bob says.
        party.run(24.0);
        assert_eq!(party.number(BOB), number);
        party.say(BOB, &[ANN], &[5]);
        party.run(0.1);
        let heard = party.take_heard(ANN);
        assert_eq!(heard.iter().filter(|piece| piece.from == BOB).count(), 1);
    }

    #[test]
    fn whoever_leaves_is_forgotten_and_gets_a_new_number_later() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        party.say(ANN, &[BOB], &[1]);
        party.leave(BOB);
        party.run(0.1);
        assert!(!party.talk(HOST).knows(BOB));
        assert!(!party.talk(ANN).knows(BOB));
        assert!(!party.talk(ANN).is_speaking());
        party.come(BOB);
        party.run(1.0);
        assert_eq!(party.number(BOB), 3);
        assert_eq!(party.number(ANN), 1);

        // Nobody notices when Ann is only gone between two frames, but her old place is void.
        party.leave(ANN);
        party.come(ANN);
        party.run(1.0);
        assert_eq!(party.number(ANN), 4);
    }

    #[test]
    fn a_dismissed_player_is_not_heard_any_more() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        let Seated { link, talk, .. } = party.seats.get_mut(&HOST).unwrap();
        talk.dismiss(link, BOB);
        party.run(0.1);
        assert!(!party.talk(HOST).knows(BOB));
        for _ in 0..30 {
            party.say(BOB, &[HOST], &[1]);
            party.run(1.0);
        }
        assert_eq!(party.take_heard(HOST), []);
        assert!(!party.talk(HOST).knows(BOB));

        // Once they have really left, they can come again.
        party.leave(BOB);
        party.come(BOB);
        party.run(1.0);
        party.number(BOB);
    }

    /// This happens to an original host when somebody sends it an incomplete message.
    #[test]
    fn nobody_goes_into_a_new_session_alone() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        let session = party.session();
        party.seats.get_mut(&HOST).unwrap().talk.server = Some(Server::new());
        party.run(26.0);
        for player in [HOST, ANN, BOB] {
            assert_eq!(party.talk(player).seat.unwrap().session, session);
        }
        let hears = |party: &mut Party, text: &str| {
            party.say(ANN, &[HOST, BOB], &[1]);
            party.run(0.1);
            assert_eq!(party.take_heard(HOST).len(), 1, "{text}");
            assert_eq!(party.take_heard(BOB).len(), 1, "{text}");
        };
        hears(&mut party, "the server is new");

        // Somebody who was cut off for a moment asks for a number and gets one.
        party.lobby.block(ANN, HOST, true);
        party.run(0.5);
        assert!(party.talk(ANN).needs_seat);
        party.lobby.block(ANN, HOST, false);
        party.run(26.0);
        assert!(!party.talk(ANN).needs_seat);
        assert_eq!(party.talk(ANN).seat.unwrap().session, session);
        hears(&mut party, "Ann was away");

        // Whoever has nobody to talk to has nothing to lose.
        let ann = &mut party.seats.get_mut(&ANN).unwrap().talk;
        ann.partners.clear();
        ann.reminder = Repeat::at_once(REMINDER);
        party.run(0.5);
        assert_ne!(party.talk(ANN).seat.unwrap().session, session);
    }

    #[test]
    fn whoever_was_cut_off_from_the_host_does_not_use_the_old_number_again() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        party.lobby.block(ANN, HOST, true);
        party.run(30.0);
        // The two guests still hear each other.
        party.say(ANN, &[BOB], &[1]);
        party.run(0.1);
        assert_eq!(party.take_heard(BOB).len(), 1);
        party.lobby.take_sent();
        party.lobby.block(ANN, HOST, false);
        party.run(3.0);
        let sent = party.lobby.take_sent();
        let to_server = sent.iter().find(|sent| (sent.from, sent.to) == (ANN, HOST));
        assert_eq!(to_server.map(kind), Some(4));
        assert_eq!(party.number(ANN), 3);
    }

    #[test]
    fn a_guest_whom_the_server_has_forgotten_gets_another_number() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        let server = party.seats.get_mut(&HOST).unwrap().talk.server.as_mut();
        server.unwrap().guests.retain(|guest| guest.player != BOB);
        party.run(26.0);
        assert_eq!(party.number(BOB), 3);
    }

    #[test]
    fn nobody_can_fill_the_log() {
        let mut party = Party::new(&[HOST, ANN]);
        let session = party.session();
        for number in 100..10_100 {
            let direct = Message::Direct { session, number };
            party.forge(HOST, ANN, TO_CLIENTS, &direct);
        }
        party.run(0.1);
        assert_eq!(party.talk(ANN).remarks, MOST_REMARKS);
        assert_eq!(party.talk(ANN).partners.len(), 1);
    }

    #[test]
    fn nobody_can_speak_for_others() {
        let mut party = Party::new(&[HOST, ANN, BOB]);
        let session = party.session();
        let (ann, bob) = (party.number(ANN), party.number(BOB));
        let piece = |from, to| Piece {
            from,
            speech: 0,
            count: 0,
            channels: vec![Channel {
                to,
                is_room: false,
                is_placed: true,
                is_last: false,
                priority: 0,
                opening: 0,
                volume: 2.0,
            }],
            sound: &[1],
        };
        let speech = Message::Speech {
            session,
            piece: piece(ann, 0),
        };
        party.forge(BOB, HOST, TO_CLIENTS, &speech);
        // Through the server.
        let to_bob = Message::Speech {
            session,
            piece: piece(0, bob),
        };
        let relay = Message::Relay {
            session,
            to: vec![bob],
            message: &to_bob.bytes(),
        };
        party.forge(ANN, HOST, TO_SERVER, &relay);
        // And without speech in it, or with too little of it.
        let speech = to_bob.bytes();
        for message in [&speech[..speech.len() - 1], &speech[..2], &[], &[0x8B]] {
            let to = vec![bob];
            let relay = Message::Relay {
                session,
                to,
                message,
            };
            party.forge(HOST, HOST, TO_SERVER, &relay);
        }
        // Words of the server from somebody else.
        party.forge(ANN, BOB, TO_CLIENTS, &Message::Gone { session, number: 0 });
        let welcome = Message::Welcome {
            session: 7,
            number: 9,
            members: Vec::new(),
        };
        party.forge(ANN, BOB, TO_CLIENTS, &welcome);
        let other = Message::WrongSession { session: 7 };
        party.forge(ANN, BOB, TO_CLIENTS, &other);
        // Somebody who is not in the lobby.
        let hello = Message::Hello {
            name: CARL.to_string(),
            packing: Packing::OPUS,
        };
        party.forge(CARL, HOST, TO_SERVER, &hello);
        // A greeting under another name.
        party.forge(ANN, HOST, TO_SERVER, &hello);
        party.lobby.take_sent();
        party.run(0.5);
        for player in [HOST, ANN, BOB] {
            assert_eq!(party.take_heard(player), [], "{player}");
        }
        assert_eq!((party.number(ANN), party.number(BOB)), (ann, bob));
        assert!(party.talk(BOB).knows(HOST));
        assert_eq!(party.lobby.take_sent(), []);
    }

    #[test]
    fn damaged_messages_change_nothing() {
        let mut party = Party::new(&[HOST, ANN]);
        let mut random = fastrand::Rng::with_seed(3);
        for _ in 0..3000 {
            let length = random.usize(..60);
            let mut bytes: Vec<u8> = (0..length).map(|_| random.u8(..)).collect();
            for (byte, value) in bytes.iter_mut().zip([0x8B, 0xC7, random.u8(..13)]) {
                *byte = value;
            }
            let to = if random.bool() { HOST } else { ANN };
            let channel = if random.bool() { TO_SERVER } else { TO_CLIENTS };
            let from = HOST + ANN - to;
            // The host's own words are believed.
            if from == HOST {
                continue;
            }
            party.lobby.inject(
                to,
                Incoming {
                    from,
                    channel,
                    bytes,
                },
            );
            party.step();
        }
        party.run(30.0);
        party.number(ANN);
        party.say(ANN, &[HOST], &[1]);
        party.run(0.1);
        assert_eq!(party.take_heard(HOST).len(), 1);
    }

    #[test]
    fn a_full_lobby_fits_into_one_message() {
        let players: Vec<PlayerId> = (0..70).map(|number| HOST + number).collect();
        let mut party = Party::new(&players);
        let others = &players[1..];
        for &player in others {
            party.lobby.block(HOST + 1, player, true);
        }
        party.say(HOST + 1, &players, &[9; LONGEST_PIECE]);
        party.run(0.1);
        let sent = party.lobby.take_sent();
        assert!(sent.iter().all(|sent| sent.bytes.len() <= LARGEST_MESSAGE));
        let hears = |player: &&PlayerId| party.seats[*player].heard.len() == 1;
        assert_eq!(players.iter().filter(hears).count(), MOST_LISTENERS);
    }
}
