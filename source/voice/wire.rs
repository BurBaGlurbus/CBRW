//! Byte layout of the voice chat's messages (the library Dissonance in Crab Game 1.362).
//!
//! Each of them is one message of Steam, on the channels [`TO_SERVER`] and [`TO_CLIENTS`].
//! It begins with `8B C7` and its type. Unlike in the rest of the game, numbers are big
//! endian, and a text is UTF-8 behind a `u16` that holds its length plus one:
//!
//! | type | name | what follows | writer / reader |
//! |---|---|---|---|
//! | 1 | ClientState | session, name, number, [`Packing`], rooms | `0x110BBA0` / `0xC727E0` |
//! | 2 | VoiceData | session, number, speech, count, [`Channel`]s, sound | `0x110F0C0` / `0xC73BC0` |
//! | 4 | HandshakeRequest | [`Packing`], name | `0x110D8E0` / `0xC72E80` |
//! | 5 | HandshakeResponse | session, number, [`Member`]s, rooms | `0x152FFB0` / `0xC72E40` |
//! | 6 | ErrorWrongSession | session | `0x110E820` / `0xC73CE0` |
//! | 7, 8 | ServerRelay | session, numbers, a whole message | `0x152FB50` / `0xC72930` |
//! | 10 | RemoveClient | session, number | `0x110D540` / `0xC70200` |
//! | 11 | HandshakeP2P | session, number | `0x110CE20` / `0xC70200` |
//!
//! The library can also send texts (3) and speak to rooms (9), which the game never does.
//!
//! A message that ends too early makes the original stop its whole voice chat and start it
//! again (`0xAA6D10`, `0xC06250`), so nothing incomplete may be sent or passed on.

use std::fmt;

/// Steam's channel to the voice server, which is the host.
pub const TO_SERVER: u32 = 144_984_105;
/// Steam's channel to everybody who takes part, from the server and from each other.
pub const TO_CLIENTS: u32 = 144_984_106;

/// The original writes and reads in buffers of this size (`0xC079A0`, `0xB05E70`).
pub const LARGEST_MESSAGE: usize = 1024;

const MAGIC: [u8; 2] = [0x8B, 0xC7];

/// Set in the byte that counts the speeches: the count has seven bits (`0xF28D40`).
const SEVEN_BITS: u8 = 0x80;

/// Why a message is of no use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flaw {
    /// It ends before the field that was being read.
    TooShort,
    TooLong,
    /// It does not belong to the voice chat.
    Foreign,
    /// The library knows this type or not, but the game never sends it.
    Unused(u8),
    /// A text is missing that everybody has to have.
    Nameless,
}

impl fmt::Display for Flaw {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(out, "it ends too early"),
            Self::TooLong => write!(out, "it is longer than {LARGEST_MESSAGE} bytes"),
            Self::Foreign => write!(out, "it does not begin like a voice message"),
            Self::Unused(kind) => write!(out, "the game has no use for type {kind}"),
            Self::Nameless => write!(out, "it names nobody"),
        }
    }
}

/// How somebody packs their sound. Everybody announces it together with their name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packing {
    /// 0 stands for bare samples and 1 for Opus.
    pub codec: u8,
    /// Samples in one message.
    pub frame: u32,
    /// Samples in one second.
    pub rate: u32,
}

impl Packing {
    /// The game's own: Opus, in pieces of 40 ms (`0xF1A1B0`, asset `VoiceSettings`).
    pub const OPUS: Self = Self {
        codec: 1,
        frame: 1920,
        rate: 48_000,
    };

    /// How long the sound of one message lasts.
    pub fn seconds(self) -> f64 {
        f64::from(self.frame) / f64::from(self.rate)
    }
}

/// Somebody who takes part in the voice chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Their Steam id in decimal digits (`0x11EE560`).
    pub name: String,
    /// The number that the server has given them.
    pub number: u16,
    pub packing: Packing,
}

/// For whom a piece of speech is, and how it shall sound there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Channel {
    /// The number of a member, or that of a room.
    pub to: u16,
    pub is_room: bool,
    /// The voice comes from the place of the speaker.
    pub is_placed: bool,
    /// Nothing follows on this channel.
    pub is_last: bool,
    /// 0 is usual, and 1 to 3 are low, medium and high.
    pub priority: u8,
    /// How often the channel has been opened, modulo 4.
    pub opening: u8,
    /// 0 to 2.
    pub volume: f32,
}

impl Channel {
    /// `0xDBF1A0`.
    fn bits(&self) -> u16 {
        let volume = (self.volume.clamp(0.0, 2.0) * 0.5 * 255.0).round_ties_even() as u16;
        u16::from(self.is_room)
            | u16::from(self.is_placed) << 1
            | u16::from(self.is_last) << 2
            | u16::from(self.priority & 3) << 3
            | u16::from(self.opening & 3) << 5
            | volume << 8
    }

    fn new(bits: u16, to: u16) -> Self {
        let two_bits = |shift: u16| (bits >> shift & 3) as u8;
        Self {
            to,
            is_room: bits & 1 != 0,
            is_placed: bits & 2 != 0,
            is_last: bits & 4 != 0,
            priority: two_bits(3),
            opening: two_bits(5),
            volume: f32::from(bits >> 8) / 255.0 * 2.0,
        }
    }
}

/// A piece of somebody's speech.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece<'a> {
    /// The number of the speaker.
    pub from: u16,
    /// Counts the speeches of the speaker, modulo 128.
    pub speech: u8,
    /// Counts the pieces of the speaker, over all speeches.
    pub count: u16,
    /// Everybody for whom the speaker speaks now. All of them get the same bytes.
    pub channels: Vec<Channel>,
    /// One frame of the speaker's codec.
    pub sound: &'a [u8],
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message<'a> {
    /// Somebody takes part. Everybody tells the server of themselves, and it tells the others.
    State {
        session: u32,
        member: Member,
    },
    Speech {
        session: u32,
        piece: Piece<'a>,
    },
    /// Asks the server to take part.
    Hello {
        name: String,
        packing: Packing,
    },
    /// The server's answer: the number of the one who asked, and the members that they do not
    /// have to be told of one by one. The original names nobody here.
    Welcome {
        session: u32,
        number: u16,
        members: Vec<Member>,
    },
    /// The server's answer to messages of another session. It names the right one.
    WrongSession {
        session: u32,
    },
    /// Asks the server to pass a message on, to members who cannot be reached directly.
    Relay {
        session: u32,
        to: Vec<u16>,
        message: &'a [u8],
    },
    /// Somebody has left.
    Gone {
        session: u32,
        number: u16,
    },
    /// The sender can be reached directly, and this is their number.
    Direct {
        session: u32,
        number: u16,
    },
}

impl<'a> Message<'a> {
    pub fn read(message: &'a [u8]) -> Result<Self, Flaw> {
        if message.len() > LARGEST_MESSAGE {
            return Err(Flaw::TooLong);
        }
        let mut fields = Fields(message);
        if fields.array()? != MAGIC {
            return Err(Flaw::Foreign);
        }
        let [kind] = fields.array()?;
        Ok(match kind {
            1 => Self::State {
                session: fields.long()?,
                member: Member {
                    name: fields.text()?,
                    number: fields.short()?,
                    packing: fields.packing()?,
                },
            },
            2 => Self::Speech {
                session: fields.long()?,
                piece: fields.piece()?,
            },
            4 => Self::Hello {
                packing: fields.packing()?,
                name: fields.text()?,
            },
            5 => Self::Welcome {
                session: fields.long()?,
                number: fields.short()?,
                members: fields.members()?,
            },
            6 => Self::WrongSession {
                session: fields.long()?,
            },
            7 | 8 => Self::Relay {
                session: fields.long()?,
                to: fields.receivers()?,
                message: fields.block()?,
            },
            10 => Self::Gone {
                session: fields.long()?,
                number: fields.short()?,
            },
            11 => Self::Direct {
                session: fields.long()?,
                number: fields.short()?,
            },
            _ => return Err(Flaw::Unused(kind)),
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend(MAGIC);
        match self {
            Self::State { session, member } => {
                out.push(1);
                put_long(&mut out, *session);
                put_text(&mut out, &member.name);
                put_short(&mut out, member.number);
                put_packing(&mut out, member.packing);
                // Rooms.
                put_short(&mut out, 0);
            }
            Self::Speech { session, piece } => {
                out.push(2);
                put_long(&mut out, *session);
                put_short(&mut out, piece.from);
                out.push(SEVEN_BITS | piece.speech);
                put_short(&mut out, piece.count);
                put_short(&mut out, piece.channels.len() as u16);
                for channel in &piece.channels {
                    put_short(&mut out, channel.bits());
                    put_short(&mut out, channel.to);
                }
                put_block(&mut out, piece.sound);
            }
            Self::Hello { name, packing } => {
                out.push(4);
                put_packing(&mut out, *packing);
                put_text(&mut out, name);
            }
            Self::Welcome {
                session,
                number,
                members,
            } => {
                out.push(5);
                put_long(&mut out, *session);
                put_short(&mut out, *number);
                put_short(&mut out, members.len() as u16);
                for member in members {
                    put_text(&mut out, &member.name);
                    put_short(&mut out, member.number);
                    put_packing(&mut out, member.packing);
                }
                // The names of the rooms, and who is in them.
                put_short(&mut out, 0);
                put_short(&mut out, 0);
            }
            Self::WrongSession { session } => {
                out.push(6);
                put_long(&mut out, *session);
            }
            Self::Relay {
                session,
                to,
                message,
            } => {
                // The library has a type for reliable messages, too, but only for texts.
                out.push(8);
                put_long(&mut out, *session);
                // One byte holds their number.
                let to = &to[..to.len().min(u8::MAX.into())];
                out.push(to.len() as u8);
                for &number in to {
                    put_short(&mut out, number);
                }
                put_block(&mut out, message);
            }
            Self::Gone { session, number } => {
                out.push(10);
                put_long(&mut out, *session);
                put_short(&mut out, *number);
            }
            Self::Direct { session, number } => {
                out.push(11);
                put_long(&mut out, *session);
                put_short(&mut out, *number);
            }
        }
        out
    }
}

fn put_short(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_be_bytes());
}

fn put_long(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_be_bytes());
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    put_short(out, text.len() as u16 + 1);
    out.extend(text.as_bytes());
}

fn put_block(out: &mut Vec<u8>, bytes: &[u8]) {
    put_short(out, bytes.len() as u16);
    out.extend(bytes);
}

fn put_packing(out: &mut Vec<u8>, packing: Packing) {
    out.push(packing.codec);
    put_long(out, packing.frame);
    put_long(out, packing.rate);
}

/// What is left to read of a message.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Flaw> {
        let (taken, left) = self.0.split_first_chunk().ok_or(Flaw::TooShort)?;
        self.0 = left;
        Ok(*taken)
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], Flaw> {
        let (taken, left) = self.0.split_at_checked(count).ok_or(Flaw::TooShort)?;
        self.0 = left;
        Ok(taken)
    }

    fn short(&mut self) -> Result<u16, Flaw> {
        self.array().map(u16::from_be_bytes)
    }

    fn long(&mut self) -> Result<u32, Flaw> {
        self.array().map(u32::from_be_bytes)
    }

    fn text(&mut self) -> Result<String, Flaw> {
        let length = self.short()?.checked_sub(1).ok_or(Flaw::Nameless)?;
        let bytes = self.take(length.into())?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn block(&mut self) -> Result<&'a [u8], Flaw> {
        let length = self.short()?;
        self.take(length.into())
    }

    fn packing(&mut self) -> Result<Packing, Flaw> {
        let [codec] = self.array()?;
        Ok(Packing {
            codec,
            frame: self.long()?,
            rate: self.long()?,
        })
    }

    fn members(&mut self) -> Result<Vec<Member>, Flaw> {
        let number = self.short()?;
        let member = |_| {
            Ok(Member {
                name: self.text()?,
                number: self.short()?,
                packing: self.packing()?,
            })
        };
        (0..number).map(member).collect()
    }

    fn receivers(&mut self) -> Result<Vec<u16>, Flaw> {
        let [number] = self.array()?;
        (0..number).map(|_| self.short()).collect()
    }

    fn piece(&mut self) -> Result<Piece<'a>, Flaw> {
        let from = self.short()?;
        let [speech] = self.array()?;
        let count = self.short()?;
        let number = self.short()?;
        let channel = |_| {
            let bits = self.short()?;
            Ok(Channel::new(bits, self.short()?))
        };
        Ok(Piece {
            from,
            speech: speech & !SEVEN_BITS,
            count,
            channels: (0..number).map(channel).collect::<Result<_, _>>()?,
            sound: self.block()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All bytes of these tests come from the original's writers, whose machine code was
    /// followed step by step, and its readers have given the values back.
    const SESSION: u32 = 0x1234_5678;

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        let byte = |pair: &[u8; 2]| {
            let pair = str::from_utf8(pair).unwrap();
            u8::from_str_radix(pair, 16).unwrap()
        };
        digits.as_chunks().0.iter().map(byte).collect()
    }

    fn member(number: u16) -> Member {
        Member {
            name: format!("7656119800000000{}", number + 1),
            number,
            packing: Packing::OPUS,
        }
    }

    fn channel(to: u16, volume: f32) -> Channel {
        Channel {
            to,
            is_room: false,
            is_placed: true,
            is_last: false,
            priority: 0,
            opening: 0,
            volume,
        }
    }

    /// What becomes of a volume on its way.
    fn carried(volume: f32) -> f32 {
        Channel::new(channel(0, volume).bits(), 0).volume
    }

    const FIRST_PIECE: &str = "8BC702 12345678 0001 80 0000 0001 8002 0000 \
                               000A A0A1A2A3A4A5A6A7A8A9";
    const SECOND_PIECE: &str = "8BC702 12345678 0001 82 012C 0002 2026 0000 4042 0002 \
                                0004 A0A1A2A3";

    #[test]
    fn messages_have_the_bytes_of_the_original() {
        let session = SESSION;
        let (first, second) = (hex(FIRST_PIECE), hex(SECOND_PIECE));
        let sound = hex("A0A1A2A3A4A5A6A7A8A9");
        let hello = Message::Hello {
            name: member(1).name,
            packing: Packing::OPUS,
        };
        let first_piece = Piece {
            from: 1,
            speech: 0,
            count: 0,
            channels: vec![channel(0, carried(1.0))],
            sound: &sound,
        };
        let closing = Channel {
            is_last: true,
            opening: 1,
            ..channel(0, carried(0.25))
        };
        let staying = Channel {
            opening: 2,
            ..channel(2, carried(0.5))
        };
        let second_piece = Piece {
            from: 1,
            speech: 2,
            count: 300,
            channels: vec![closing, staying],
            sound: &sound[..4],
        };
        let to_a_room = Channel {
            is_room: true,
            is_placed: false,
            priority: 3,
            opening: 3,
            ..channel(29976, 2.0)
        };
        let last_piece = Piece {
            from: 1,
            speech: 127,
            count: u16::MAX,
            channels: vec![to_a_room],
            sound: &[],
        };
        let cases = [
            (
                hello,
                "8BC704 01 00000780 0000BB80 0012 3736353631313938303030303030303032",
            ),
            (
                Message::Welcome {
                    session,
                    number: 1,
                    members: Vec::new(),
                },
                "8BC705 12345678 0001 0000 0000 0000",
            ),
            (
                Message::State {
                    session,
                    member: member(0),
                },
                "8BC701 12345678 0012 3736353631313938303030303030303031 0000 \
                 01 00000780 0000BB80 0000",
            ),
            (
                Message::State {
                    session,
                    member: member(1),
                },
                "8BC701 12345678 0012 3736353631313938303030303030303032 0001 \
                 01 00000780 0000BB80 0000",
            ),
            (
                Message::Direct { session, number: 1 },
                "8BC70B 12345678 0001",
            ),
            (
                Message::Speech {
                    session,
                    piece: first_piece,
                },
                FIRST_PIECE,
            ),
            (
                Message::Speech {
                    session,
                    piece: second_piece,
                },
                SECOND_PIECE,
            ),
            (
                Message::Speech {
                    session,
                    piece: last_piece,
                },
                "8BC702 12345678 0001 FF FFFF 0001 FF79 7518 0000",
            ),
            (
                Message::Relay {
                    session,
                    to: vec![0],
                    message: &first,
                },
                "8BC708 12345678 01 0000 001E 8BC702 12345678 0001 80 0000 0001 8002 0000 \
                 000A A0A1A2A3A4A5A6A7A8A9",
            ),
            (
                Message::Relay {
                    session,
                    to: vec![0, 2],
                    message: &second,
                },
                "8BC708 12345678 02 0000 0002 001C 8BC702 12345678 0001 82 012C 0002 2026 0000 \
                 4042 0002 0004 A0A1A2A3",
            ),
            (Message::WrongSession { session }, "8BC706 12345678"),
            (Message::Gone { session, number: 1 }, "8BC70A 12345678 0001"),
        ];
        for (message, bytes) in cases {
            let mut bytes = hex(bytes);
            assert_eq!(message.bytes(), bytes, "{message:?}");
            assert_eq!(Message::read(&bytes), Ok(message.clone()));

            // What comes after the last field does not matter.
            bytes.push(7);
            assert_eq!(Message::read(&bytes), Ok(message));
            bytes.pop();
            // That of a welcome are the rooms, for which the game has no use.
            if bytes[2] == 5 {
                continue;
            }
            // The state ends with the number of the rooms.
            let end = bytes.len() - if bytes[2] == 1 { 2 } else { 0 };
            for length in 0..end {
                assert_eq!(Message::read(&bytes[..length]), Err(Flaw::TooShort));
            }
        }
    }

    #[test]
    fn a_welcome_can_name_members_and_rooms() {
        let bytes = hex("8BC705 12345678 0002 0002 \
             0012 3736353631313938303030303030303031 0000 01 00000780 0000BB80 \
             0012 3736353631313938303030303030303032 0001 01 00000780 0000BB80 \
             0002 0007 476C6F62616C 0009 526564205465616D \
             0002 7518 02 0000 0001 92DA 01 0001");
        let welcome = Message::Welcome {
            session: SESSION,
            number: 2,
            members: vec![member(0), member(1)],
        };
        assert_eq!(Message::read(&bytes), Ok(welcome));
    }

    #[test]
    fn what_the_game_never_sends_is_of_no_use() {
        for (bytes, flaw) in [
            // A text to a member, and somebody who enters a room.
            (
                "8BC703 12345678 01 0001 0000 0005 48C3A921",
                Flaw::Unused(3),
            ),
            ("8BC709 12345678 01 0001 0007 476C6F62616C", Flaw::Unused(9)),
            ("8BC700", Flaw::Unused(0)),
            ("C78B01 12345678", Flaw::Foreign),
            ("0000", Flaw::Foreign),
            (
                "8BC701 12345678 0000 0001 01 00000780 0000BB80 0000",
                Flaw::Nameless,
            ),
            ("8BC704 01 00000780 0000BB80 0000", Flaw::Nameless),
        ] {
            assert_eq!(Message::read(&hex(bytes)), Err(flaw), "{bytes}");
        }
        assert_eq!(Message::read(&[0; LARGEST_MESSAGE + 1]), Err(Flaw::TooLong));
    }

    #[test]
    fn volumes_are_rounded_as_in_the_original() {
        for (volume, byte, back) in [
            (0.0, 0x00, 0.0),
            (0.1, 0x0D, 0.10196),
            (0.25, 0x20, 0.25098),
            (0.5, 0x40, 0.50196),
            (0.75, 0x60, 0.75294),
            (1.0, 0x80, 1.00392),
            (1.5, 0xBF, 1.49804),
            (2.0, 0xFF, 2.0),
            (3.5, 0xFF, 2.0),
            (-1.0, 0x00, 0.0),
        ] {
            assert_eq!(channel(0, volume).bits() >> 8, byte, "{volume}");
            assert!((carried(volume) - back).abs() < 1e-5, "{volume}");
        }
    }
}
