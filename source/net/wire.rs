//! Byte layout of Crab Game's `Packet` class (1.362).
//!
//! A message is `i32 length | i32 packet number | fields`, everything little endian. The
//! length counts all bytes after itself (`Packet.WriteLength` `0x12A2980` inserts the
//! buffer size in front of the packet number). Fields have no tags and no padding:
//!
//! | field | bytes | writer / reader |
//! |---|---|---|
//! | `int` | 4 | `0x12A3980` / `0x12A1D40` |
//! | `float` | 4 | `0x12A3A10` / `0x12A34F0` |
//! | `ulong` (Steam id) | 8 | `0x12A3B30` / `0x12A2D40` |
//! | `bool` | 1 | `0x12A3C50` / `0x12A3330` |
//! | `string` | `int` length + ASCII | `0x12A3BC0` / `0x12A2B70` |
//! | `Vector3` | 3 `float` | `0x12A3770` / `0x12A2800` |
//! | `Quaternion` | 4 `float` (x, y, z, w) | `0x12A3890` / `0x12A31A0` |
//! | `byte[]` | `int` length + bytes | `0x12A37D0` / `0x12A1930` |
//!
//! Messages come from other players' machines, so reading never panics and never trusts a
//! count: every failure is a [`DecodeError`] and the caller drops the message.

use bevy::math::{Quat, Vec3};
use std::fmt;

/// Bytes in front of the fields: the length and the packet number.
pub const HEADER_BYTES: usize = 8;

/// Largest message Steam delivers (`k_cbMaxSteamNetworkingSocketsMessageSizeSend`).
pub const MAX_MESSAGE_BYTES: usize = 512 * 1024;

/// Why a received message was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// The message ends before the field that was being read.
    TooShort { needed: usize, left: usize },
    /// The length in the header does not match the received bytes.
    Length { declared: i32, received: usize },
    /// No packet with this number travels in this direction.
    UnknownPacket(i32),
    /// A list, string or byte array claims an impossible size.
    BadCount(i32),
    /// A coordinate, angle or time is NaN or infinite.
    BadNumber,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort { needed, left } => {
                write!(f, "message ended early: needed {needed} bytes, {left} left")
            }
            Self::Length { declared, received } => {
                write!(f, "header says {declared} bytes but {received} arrived")
            }
            Self::UnknownPacket(id) => write!(f, "unknown packet number {id}"),
            Self::BadCount(count) => write!(f, "impossible element count {count}"),
            Self::BadNumber => write!(f, "number is not finite"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Builds one outgoing message.
#[derive(Debug, Default)]
pub struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    /// Starts a message; the length is filled in by [`Writer::finish`].
    pub fn packet(id: i32) -> Self {
        let mut writer = Self {
            bytes: Vec::with_capacity(32),
        };
        writer.put(&[0; 4]);
        id.write(&mut writer);
        writer
    }

    pub fn put(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// The complete message, ready for `SendMessageToUser`.
    pub fn finish(mut self) -> Vec<u8> {
        let length = (self.bytes.len() - 4) as i32;
        self.bytes[..4].copy_from_slice(&length.to_le_bytes());
        self.bytes
    }
}

/// Reads the fields of one received message.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    left: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Checks the header and returns the packet number with a reader for its fields.
    pub fn open(message: &'a [u8]) -> Result<(i32, Self), DecodeError> {
        let mut reader = Self { left: message };
        let declared = i32::read(&mut reader)?;
        if usize::try_from(declared) != Ok(reader.left.len()) {
            return Err(DecodeError::Length {
                declared,
                received: reader.left.len(),
            });
        }
        let id = i32::read(&mut reader)?;
        Ok((id, reader))
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8], DecodeError> {
        let Some((taken, left)) = self.left.split_at_checked(count) else {
            return Err(DecodeError::TooShort {
                needed: count,
                left: self.left.len(),
            });
        };
        self.left = left;
        Ok(taken)
    }

    pub fn remaining(&self) -> usize {
        self.left.len()
    }

    /// Reads an element count and refuses counts that cannot fit in the rest of the message.
    fn count(&mut self, smallest_element: usize) -> Result<usize, DecodeError> {
        let declared = i32::read(self)?;
        let count = usize::try_from(declared).map_err(|_| DecodeError::BadCount(declared))?;
        if count
            .checked_mul(smallest_element)
            .is_none_or(|bytes| bytes > self.left.len())
        {
            return Err(DecodeError::BadCount(declared));
        }
        Ok(count)
    }
}

/// A value that can be written into and read from a packet.
pub trait Field: Sized {
    /// Fewest bytes one value takes, used to reject absurd list lengths early.
    const MIN_BYTES: usize;
    fn write(&self, out: &mut Writer);
    fn read(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl Field for i32 {
    const MIN_BYTES: usize = 4;
    fn write(&self, out: &mut Writer) {
        out.put(&self.to_le_bytes());
    }
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        let bytes = input.take(4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

impl Field for u64 {
    const MIN_BYTES: usize = 8;
    fn write(&self, out: &mut Writer) {
        out.put(&self.to_le_bytes());
    }
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(input.take(8)?);
        Ok(u64::from_le_bytes(bytes))
    }
}

impl Field for f32 {
    const MIN_BYTES: usize = 4;
    fn write(&self, out: &mut Writer) {
        out.put(&self.to_le_bytes());
    }
    /// Unity would carry NaN into its physics and break the scene, so it is refused here.
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        let bytes = input.take(4)?;
        let value = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if value.is_finite() {
            Ok(value)
        } else {
            Err(DecodeError::BadNumber)
        }
    }
}

impl Field for bool {
    const MIN_BYTES: usize = 1;
    fn write(&self, out: &mut Writer) {
        out.put(&[u8::from(*self)]);
    }
    /// `BitConverter.ToBoolean`: every value except zero is true.
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok(input.take(1)?[0] != 0)
    }
}

impl Field for Vec3 {
    const MIN_BYTES: usize = 12;
    fn write(&self, out: &mut Writer) {
        for value in self.to_array() {
            value.write(out);
        }
    }
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Vec3::new(
            f32::read(input)?,
            f32::read(input)?,
            f32::read(input)?,
        ))
    }
}

impl Field for Quat {
    const MIN_BYTES: usize = 16;
    fn write(&self, out: &mut Writer) {
        for value in self.to_array() {
            value.write(out);
        }
    }
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Quat::from_xyzw(
            f32::read(input)?,
            f32::read(input)?,
            f32::read(input)?,
            f32::read(input)?,
        ))
    }
}

/// `Encoding.ASCII` replaces every other character with `?`.
fn ascii(byte: u8) -> char {
    if byte.is_ascii() { byte as char } else { '?' }
}

impl Field for String {
    const MIN_BYTES: usize = 4;
    /// The game writes the UTF-16 length but ASCII bytes. Those disagree for characters
    /// outside the basic plane, so the length here is the number of bytes that follow.
    fn write(&self, out: &mut Writer) {
        let text: Vec<u8> = self
            .chars()
            .map(|c| u8::try_from(c).ok().filter(u8::is_ascii).unwrap_or(b'?'))
            .collect();
        (text.len() as i32).write(out);
        out.put(&text);
    }
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        let length = input.count(1)?;
        Ok(input.take(length)?.iter().copied().map(ascii).collect())
    }
}

/// `byte[]` with its length in front, used for serialized Steam inventories.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Blob(pub Vec<u8>);

impl Field for Blob {
    const MIN_BYTES: usize = 4;
    fn write(&self, out: &mut Writer) {
        (self.0.len() as i32).write(out);
        out.put(&self.0);
    }
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        let length = input.count(1)?;
        Ok(Self(input.take(length)?.to_vec()))
    }
}

/// `List<T>` with its count in front.
impl<T: Field> Field for Vec<T> {
    const MIN_BYTES: usize = 4;
    fn write(&self, out: &mut Writer) {
        (self.len() as i32).write(out);
        for item in self {
            item.write(out);
        }
    }
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        let count = input.count(T::MIN_BYTES)?;
        (0..count).map(|_| T::read(input)).collect()
    }
}

/// `ValueTuple<A, B>`, the element type of the score, ping and tile lists.
impl<A: Field, B: Field> Field for (A, B) {
    const MIN_BYTES: usize = A::MIN_BYTES + B::MIN_BYTES;
    fn write(&self, out: &mut Writer) {
        self.0.write(out);
        self.1.write(out);
    }
    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok((A::read(input)?, B::read(input)?))
    }
}
