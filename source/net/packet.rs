//! Every packet of Crab Game 1.362 (`ClientSend`, `ServerSend`, `ClientHandle`,
//! `ServerHandle`). Pure data: no Steam, no Bevy world, no game rules.
//!
//! There are two number ranges that overlap, told apart by the Steam message channel:
//!
//! * channel [`CHANNEL_FROM_HOST`]: [`HostPacket`], sent by the lobby owner;
//! * channel [`CHANNEL_TO_HOST`]: [`ClientPacket`], sent to the lobby owner, and
//!   [`PeerPacket`], sent directly from player to player.
//!
//! Positions, directions and angles keep Unity's values here; `net::convert` turns them
//! into Bevy's axes at the edge of the game world.
//!
//! [`ClientPacket`] only has what an unmodified game sends. Numbers 1, 3, 7, 12, 15, 17, 18
//! and 23 exist in the game's code, but nothing sends them and hosts that check for modified
//! clients flag them, so there is no way to build one.

use super::wire::{Blob, DecodeError, Field, Reader, Writer};
use bevy::math::{Quat, Vec3};

/// `SteamPacketManager.NetworkChannel.ToClient`.
pub const CHANNEL_FROM_HOST: u32 = 0;
/// `SteamPacketManager.NetworkChannel.ToServer`, also used between players.
pub const CHANNEL_TO_HOST: u32 = 1;

/// A player's 64-bit Steam id as it appears in packets.
pub type PlayerId = u64;

/// How the log names a player: by the end of the number, because the whole one leads to a
/// Steam account.
pub fn short(player: PlayerId) -> String {
    format!("..{:04}", player % 10_000)
}

/// Whether Steam repeats a lost message (`k_nSteamNetworkingSend_Reliable`) or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Reliable,
    Unreliable,
}

macro_rules! packets {
    (
        $(#[$meta:meta])*
        $name:ident {
            $(
                $(#[$packet_meta:meta])*
                $id:literal $delivery:ident $packet:ident
                    $({ $($(#[$field_meta:meta])* $field:ident: $ty:ty),* $(,)? })?
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq)]
        pub enum $name {
            $($(#[$packet_meta])* $packet $({ $($(#[$field_meta])* $field: $ty),* })?),*
        }

        impl $name {
            /// Number and name of every packet in this direction.
            pub const ALL: &'static [(i32, &'static str)] =
                &[$(($id, stringify!($packet))),*];

            /// The packet number on the wire.
            pub fn id(&self) -> i32 {
                match self { $(Self::$packet { .. } => $id),* }
            }

            pub fn name(&self) -> &'static str {
                match self { $(Self::$packet { .. } => stringify!($packet)),* }
            }

            /// How the original game sends this packet.
            pub fn delivery(&self) -> Delivery {
                match self { $(Self::$packet { .. } => Delivery::$delivery),* }
            }

            /// The complete Steam message.
            pub fn encode(&self) -> Vec<u8> {
                let mut out = Writer::packet(self.id());
                match self {
                    $(Self::$packet $({ $($field),* })? => {
                        $($($field.write(&mut out);)*)?
                    }),*
                }
                out.finish()
            }

            /// Reads a complete Steam message. Bytes after the last field are ignored, as
            /// the game does.
            pub fn decode(message: &[u8]) -> Result<Self, DecodeError> {
                let (id, mut input) = Reader::open(message)?;
                Self::decode_fields(id, &mut input)
            }

            #[allow(unused_variables)]
            fn decode_fields(id: i32, input: &mut Reader) -> Result<Self, DecodeError> {
                Ok(match id {
                    $($id => Self::$packet $({ $($field: Field::read(input)?),* })?,)*
                    _ => return Err(DecodeError::UnknownPacket(id)),
                })
            }
        }
    };
}

packets! {
    /// Sent straight to another player on [`CHANNEL_TO_HOST`].
    PeerPacket {
        /// Opens the Steam session; the receiver does nothing with it.
        0 Reliable HandShake,
        /// Position of the player's root transform.
        13 Unreliable PlayerPosition { position: Vec3 },
        /// Camera angles in Unity degrees: yaw `0..360`, pitch `-90..90`, down is positive.
        14 Unreliable PlayerRotation { yaw: f32, pitch: f32 },
    }
}

packets! {
    /// Sent to the lobby owner on [`CHANNEL_TO_HOST`].
    ClientPacket {
        2 Reliable ChatMessage { text: String },
        /// The host returns the text unchanged; the game puts the local time in it.
        4 Unreliable Ping { stamp: String },
        /// This player's round trip time, which the host shows to everybody.
        5 Reliable ClientPing { milliseconds: i32 },
        /// Asks for the current map, repeated while the player still sees the main menu.
        6 Reliable RequestLoadMap,
        8 Reliable StartedLoading,
        /// The map is loaded; repeated every second until the host lets the player in.
        9 Reliable RequestEnterGame,
        /// Asks for everybody who is already in the round.
        10 Reliable RequestAllPlayers,
        11 Reliable RequestToSpawn { streamer_mode: bool },
        16 Unreliable PlayerAnimation { animation: i32, active: bool },
        19 Reliable TryInteract { object: i32 },
        20 Reliable TryDropItem { item: i32, object: i32, ammo: i32 },
        /// Item in the player's hands, `-1` for none.
        21 Reliable ActiveItem { item: i32 },
        22 Reliable UseItem { item: i32, direction: Vec3 },
        24 Reliable DamagePlayer {
            target: PlayerId,
            damage: i32,
            direction: Vec3,
            item: i32,
            object: i32,
        },
        /// The player's own death.
        25 Reliable PlayerDied { killer: PlayerId, direction: Vec3 },
        26 Reliable PlayerReload { seconds: f32 },
        27 Reliable PunchPlayer { target: PlayerId, direction: Vec3 },
        28 Reliable RequestFreezeTime,
        29 Reliable VoiceEnabled { enabled: bool },
        30 Reliable SpectatingWho { target: PlayerId },
        31 Reliable GameModeLoaded,
        32 Reliable PressButton { button: i32 },
        /// Steam's signed list of equipped cosmetics.
        33 Reliable SerializedInventory { inventory: Blob },
        34 Reliable SerializedDrop { drop: Blob },
        35 Reliable ReceivedDrop { item_definition: i32, attributes: Vec<(String, String)> },
        36 Reliable DamageCrab { item: i32, object: i32 },
    }
}

packets! {
    /// Sent by the lobby owner on [`CHANNEL_FROM_HOST`].
    HostPacket {
        1 Reliable Welcome,
        2 Unreliable ChatMessage { sender: PlayerId, name: String, text: String },
        3 Reliable PingPong,
        4 Reliable PlayerColor { player: PlayerId, color: i32 },
        5 Reliable LobbyMapUpdate { map: u64 },
        6 Reliable LobbySettings { proximity_chat: i32, max_players: i32 },
        7 Reliable LobbyStart { assets: Vec<u64> },
        /// The host closed the lobby or removed this player; see `LeaveReason`.
        8 Reliable LobbyClosed { reason: i32 },
        9 Reliable LoadMap { map: i32, mode: i32 },
        10 Reliable LoadingState { state: i32 },
        /// Answer to [`ClientPacket::RequestEnterGame`].
        11 Reliable EnterGame,
        12 Reliable RequestCosmetics,
        13 Reliable SerializedInventory { player: PlayerId, inventory: Blob },
        14 Reliable SerializedDrop { player: PlayerId, drop: Blob },
        15 Reliable GameStart,
        16 Reliable SendToLobby,
        17 Reliable SpawnPlayer {
            player: PlayerId,
            position: Vec3,
            /// Position in the host's player list, starting at 1.
            number: i32,
            streamer_mode: bool,
            inventory: Blob,
        },
        18 Reliable SpawnSpectator { player: PlayerId },
        19 Reliable AllReadyPlayers { ready: Vec<(PlayerId, bool)> },
        20 Reliable GameStartedCooldown { seconds: f32 },
        21 Reliable FreezePlayers { frozen: bool },
        22 Unreliable PlayerPosition { player: PlayerId, position: Vec3 },
        23 Unreliable PlayerRotation { player: PlayerId, yaw: f32, pitch: f32 },
        24 Reliable VoiceData { player: PlayerId, voice: Blob },
        25 Unreliable PlayerAnimation { player: PlayerId, animation: i32, active: bool },
        26 Unreliable PhysicsObject {
            object: i32,
            position: Vec3,
            velocity: Vec3,
            angular_velocity: Vec3,
            rotation: Quat,
        },
        27 Unreliable SyncObject { object: i32, exists: bool },
        28 Reliable Interact { player: PlayerId, object: i32 },
        29 Reliable DropItem { player: PlayerId, item: i32, object: i32, ammo: i32 },
        30 Reliable ForceGiveItem { item: i32, object: i32 },
        31 Reliable ForceRemoveItem { object: i32 },
        32 Reliable DropMoney { player: PlayerId, amount: i32, object: i32 },
        33 Reliable PlayerActiveItem { player: PlayerId, item: i32 },
        34 Reliable UseItem { player: PlayerId, item: i32, direction: Vec3, object: i32 },
        35 Reliable MoneyUpdate { money: i32 },
        /// Every client applies this only to its own player.
        36 Reliable DamagePlayer {
            attacker: PlayerId,
            target: PlayerId,
            damage: i32,
            direction: Vec3,
            item: i32,
        },
        37 Reliable PlayerDied { player: PlayerId, killer: PlayerId, direction: Vec3 },
        38 Reliable RespawnPlayer { player: PlayerId, position: Vec3 },
        39 Reliable PlayerReload { player: PlayerId, seconds: f32 },
        40 Reliable PunchPlayer { puncher: PlayerId, target: PlayerId, direction: Vec3 },
        41 Unreliable Ping { stamp: String },
        42 Reliable PlayerReady { player: PlayerId, ready: bool },
        43 Reliable GameModeTimer { seconds: f32, state: i32 },
        44 Reliable GameOver { winner: PlayerId, prize: u64 },
        45 Unreliable PlayerPings { pings: Vec<(PlayerId, i32)> },
        46 Reliable SyncClock { seconds: f32 },
        47 Reliable RedLight { red: bool, seconds: f32 },
        48 Reliable GlassPieces { pieces: Vec<i32> },
        49 Reliable TagPlayer { tagger: PlayerId, tagged: PlayerId },
        50 Reliable MakeSeeker { player: PlayerId, seeker: bool },
        51 Reliable SetBomber { from: PlayerId, to: PlayerId },
        52 Reliable ToggleLights { on: bool },
        53 Reliable StrobeLights,
        54 Reliable ShowWinner { winner: PlayerId, prize: u64 },
        55 Reliable GameModeAlert { alert: i32 },
        56 Reliable SpectatingWho { spectator: PlayerId, target: PlayerId },
        57 Reliable GameModeState { state: i32 },
        58 Reliable Pieces { count: i32 },
        59 Reliable PieceFall { piece: i32 },
        60 Reliable KingScores { scores: Vec<(PlayerId, i32)> },
        61 Reliable TileTeams { teams: Vec<(PlayerId, i32)> },
        62 Reliable TileUpdates { tiles: Vec<(i32, i32)> },
        63 Reliable GiveHat { to: PlayerId, from: PlayerId },
        64 Reliable HatScores { scores: Vec<(PlayerId, i32)> },
        65 Reliable SpawnBoulder { spawner: i32 },
        66 Reliable ButtonState { state: i32 },
        67 Reliable ButtonPressed { player: PlayerId, button: i32 },
        68 Reliable ButtonNextPlayer { player: PlayerId, next: PlayerId },
        69 Reliable StandoffUpdate { first: i32, second: i32, player: PlayerId, opponent: PlayerId },
        70 Reliable StandoffToggle { on: bool },
        /// Death From Above: a falling layer with `holes` gaps chosen from `seed`.
        71 Reliable FallingBlocks { holes: i32, speed: f32, seed: i32 },
        /// Block Drop: the same with one block.
        72 Reliable BlockCrush { speed: f32, seed: i32 },
        73 Reliable PlayerReceivedDrop {
            player: PlayerId,
            item_definition: i32,
            attributes: Vec<(String, String)>,
        },
        /// Crab Fight attack: `0` is the ball, `1` the spike.
        74 Reliable CrabAttack { position: Vec3, attack: i32 },
        75 Reliable CrabDifficulty { difficulty: i32 },
        76 Reliable CrabHealth { health: f32 },
        77 Reliable CrabTarget { player: PlayerId },
        78 Reliable CrabAnimation { animation: i32 },
    }
}

/// What can arrive on [`CHANNEL_TO_HOST`].
#[derive(Debug, Clone, PartialEq)]
pub enum InboundToHost {
    Peer(PeerPacket),
    Client(ClientPacket),
}

impl InboundToHost {
    /// Reads a message from [`CHANNEL_TO_HOST`]: player-to-player packets first, because a
    /// client accepts only those from anybody but the host.
    pub fn decode(message: &[u8]) -> Result<Self, DecodeError> {
        let (id, input) = Reader::open(message)?;
        match PeerPacket::decode_fields(id, &mut input.clone()) {
            Err(DecodeError::UnknownPacket(_)) => {
                ClientPacket::decode_fields(id, &mut input.clone()).map(Self::Client)
            }
            peer => peer.map(Self::Peer),
        }
    }
}

macro_rules! codes {
    ($(#[$meta:meta])* $name:ident { $($value:literal $code:ident),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $($code),*,
            /// A number this version of the game does not define.
            Other(i32),
        }

        impl From<i32> for $name {
            fn from(value: i32) -> Self {
                match value {
                    $($value => Self::$code,)*
                    other => Self::Other(other),
                }
            }
        }

        impl From<$name> for i32 {
            fn from(value: $name) -> Self {
                match value {
                    $($name::$code => $value,)*
                    $name::Other(other) => other,
                }
            }
        }
    };
}

codes! {
    /// `LobbyManager.LeaveCode` in [`HostPacket::LobbyClosed`].
    LeaveReason { 0 ServerClosed, 1 Kicked, 2 Banned, 3 LostConnection }
}

codes! {
    /// `LoadingScreen.LoadingScreenState` in [`HostPacket::LoadingState`].
    LoadingState { 0 Loading, 1 WaitingForHost, 2 WaitingForPlayers, 3 Joining }
}

codes! {
    /// `GameMode.ModeState` in [`HostPacket::GameModeTimer`].
    ModeState { 0 Freeze, 1 Playing, 2 Ended, 3 GameOver }
}

codes! {
    /// `OnlinePlayerMovement.PlayerAnimation` in the two animation packets.
    PlayerAnimation { 0 Crouch, 1 Melee }
}
