//! Writes down every message of a lobby, so that a meeting with the original can be looked at
//! afterwards.
//!
//! A line has the seconds since the start, whether this player has sent the message or got it,
//! the other player, the channel, and what it says. The bytes follow only where this program
//! would have written others. Of voices and of the lists that Steam has signed only the length
//! is kept, and players have no more than the end of their number, as in the log.

use super::packet::{
    CHANNEL_FROM_HOST, CHANNEL_TO_HOST, HostPacket, InboundToHost, PlayerId, short,
};
use super::transport::Incoming;
use std::{
    io::{self, Write},
    time::Instant,
};

/// Six guests who talk all the time fill 8 kB in a second, so this is enough for many hours.
const LARGEST: usize = 1 << 30;

pub struct Journal<W> {
    out: W,
    start: Instant,
    written: usize,
}

impl<W: Write> Journal<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            start: Instant::now(),
            written: 0,
        }
    }

    pub fn sent(&mut self, to: PlayerId, channel: u32, message: &[u8]) -> io::Result<()> {
        let what = describe(channel, message);
        self.write(&format!("to   {} {what}", short(to)))
    }

    pub fn received(&mut self, message: &Incoming) -> io::Result<()> {
        let what = describe(message.channel, &message.bytes);
        self.write(&format!("from {} {what}", short(message.from)))
    }

    /// What the program says about itself. It may end right after that.
    pub fn remark(&mut self, text: &str) -> io::Result<()> {
        self.write(&text.trim_end().replace('\n', " "))?;
        self.flush()
    }

    /// The program may end without a warning, so this belongs behind every frame.
    pub fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        if self.written > LARGEST {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let line = format!("{:9.3} {text}\n", self.start.elapsed().as_secs_f64());
        self.written += line.len();
        self.out.write_all(line.as_bytes())
    }
}

fn describe(channel: u32, message: &[u8]) -> String {
    let read = match channel {
        CHANNEL_FROM_HOST => HostPacket::decode(message)
            .map(|packet| (packet.id(), format!("{packet:?}"), packet.encode())),
        CHANNEL_TO_HOST => InboundToHost::decode(message).map(|packet| match packet {
            InboundToHost::Peer(packet) => (packet.id(), format!("{packet:?}"), packet.encode()),
            InboundToHost::Client(packet) => (packet.id(), format!("{packet:?}"), packet.encode()),
        }),
        _ => {
            let kind = message.get(2).copied().unwrap_or_default();
            return format!("voice chat, type {kind}, {} bytes", message.len());
        }
    };
    let bytes = hex(message, start_of_contents(channel, message));
    match read {
        Ok((id, text, written)) if written == message => {
            format!("{channel}:{id} {}", without_numbers(&text))
        }
        Ok((id, text, _)) => {
            let text = without_numbers(&text);
            format!("{channel}:{id} {text}, written as {bytes}")
        }
        Err(error) => format!("{channel}: {error}, written as {bytes}"),
    }
}

/// Names players like the log does. All of their numbers have 17 digits.
fn without_numbers(text: &str) -> String {
    let parts = text.split_inclusive(|letter: char| !letter.is_ascii_digit());
    parts
        .map(|part| {
            let digits = part.trim_end_matches(|letter: char| !letter.is_ascii_digit());
            match digits.parse() {
                Ok(player) if digits.len() == 17 => short(player) + &part[digits.len()..],
                _ => part.into(),
            }
        })
        .collect()
}

/// Where a voice or a list that Steam has signed begins, by the number of the packet.
fn start_of_contents(channel: u32, message: &[u8]) -> usize {
    match (channel, message.get(4)) {
        (CHANNEL_TO_HOST, Some(15 | 33 | 34)) => 12,
        (CHANNEL_FROM_HOST, Some(13 | 14 | 24)) => 20,
        (CHANNEL_FROM_HOST, Some(17)) => 37,
        _ => message.len(),
    }
}

/// The bytes up to `end`, without those that tell a Steam account from others.
fn hex(message: &[u8], end: usize) -> String {
    const MOST: usize = 256;
    /// The upper half of every player's number.
    const PLAYER: [u8; 4] = 0x0110_0001_u32.to_le_bytes();
    let is_secret = |place: usize| {
        (place + 1..=place + 4).any(|half| message.get(half..half + 4) == Some(&PLAYER))
    };
    let shown = message.len().min(end).min(MOST);
    let mut text: Vec<String> = (0..shown)
        .map(|place| match is_secret(place) {
            true => "--".into(),
            false => format!("{:02X}", message[place]),
        })
        .collect();
    if shown < message.len() {
        text.push(format!("and {} more", message.len() - shown));
    }
    text.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{
        packet::{ClientPacket, PeerPacket},
        wire::Blob,
    };
    use bevy::math::Vec3;

    const HOST: PlayerId = 76_561_198_000_001_234;

    #[test]
    fn messages_can_be_read_and_nobody_can_be_found() {
        let mut journal = Journal::new(Vec::new());
        let mut hear = |channel, bytes: &[u8]| {
            let bytes = bytes.to_vec();
            let message = Incoming {
                from: HOST,
                channel,
                bytes,
            };
            journal.received(&message).unwrap();
        };
        hear(0, &HostPacket::LoadMap { map: 6, mode: 0 }.encode());
        let mut target = HostPacket::CrabTarget { player: HOST }.encode();
        hear(0, &target);
        // The original would ignore the byte at the end, too, but it is worth a look.
        target.push(7);
        hear(0, &target);
        hear(0, &[4, 0, 0, 0, 200, 0, 0, 0]);
        let mut list = HostPacket::SerializedInventory {
            player: HOST,
            inventory: Blob(vec![0xAB; 300]),
        }
        .encode();
        hear(0, &list);
        list.push(7);
        hear(0, &list);
        hear(144_984_106, &[0x8B, 0xC7, 2, 9, 9, 9]);
        journal.remark(" INFO this program: two\nlines\n").unwrap();
        let position = Vec3::new(0.1, 2.5, -30.0);
        let walk = PeerPacket::PlayerPosition { position }.encode();
        journal.sent(HOST, CHANNEL_TO_HOST, &walk).unwrap();
        let ask = ClientPacket::RequestLoadMap.encode();
        journal.sent(HOST, CHANNEL_TO_HOST, &ask).unwrap();

        let text = String::from_utf8(journal.out).unwrap();
        let lines: Vec<&str> = text.lines().map(|line| &line[10..]).collect();
        assert_eq!(
            lines,
            [
                "from ..1234 0:9 LoadMap { map: 6, mode: 0 }",
                "from ..1234 0:77 CrabTarget { player: ..1234 }",
                "from ..1234 0:77 CrabTarget { player: ..1234 }, written as \
                 0C 00 00 00 4D 00 00 00 -- -- -- -- 01 00 10 01 07",
                "from ..1234 0: unknown packet number 200, written as 04 00 00 00 C8 00 00 00",
                "from ..1234 0:13 SerializedInventory { player: ..1234, inventory: 300 bytes }",
                "from ..1234 0:13 SerializedInventory { player: ..1234, inventory: 300 bytes }, \
                 written as 3C 01 00 00 0D 00 00 00 -- -- -- -- 01 00 10 01 2C 01 00 00 \
                 and 301 more",
                "from ..1234 voice chat, type 2, 6 bytes",
                " INFO this program: two lines",
                "to   ..1234 1:13 PlayerPosition { position: Vec3(0.1, 2.5, -30.0) }",
                "to   ..1234 1:6 RequestLoadMap",
            ]
        );
    }

    #[test]
    fn long_messages_are_cut_and_other_numbers_stay() {
        let text = hex(&[1; 300], 300);
        assert!(text.ends_with("01 01 and 44 more"), "{text}");
        assert_eq!(hex(&[], 0), "");
        assert_eq!(
            without_numbers("a 123, 1234567890123456"),
            "a 123, 1234567890123456"
        );
        assert_eq!(without_numbers("[76561198000001234]"), "[..1234]");
        assert_eq!(without_numbers("76561198000001234"), "..1234");
    }
}
