//! What a Crab Game host publishes about its lobby and the rules for joining one
//! (`ServerList`, `SerevrUIPrefab.SetUI` `0x147BB70`, `SteamManager.LobbyEnter` `0x1154970`).

use super::outfit::Choice;
use super::packet::PlayerId;
use super::tables::{MAPS, MODES};
use super::text::{replace_word, without_addresses};
use super::transport::Link;
use super::wardrobe::Stack;

/// Crab Game on Steam.
pub const APP_ID: u32 = 1_782_210;

/// `Application.version` of the game this protocol was read from. Packets have no version of
/// their own, so players on different versions must not meet.
pub const GAME_VERSION: &str = "1.362";

/// Most players a Steam lobby may hold in the original's settings.
pub const MAX_PLAYERS: u32 = 40;

/// Names of the Steam lobby settings.
pub mod key {
    pub const NAME: &str = "LobbyName";
    pub const VERSION: &str = "Version";
    /// `Lobby` before a game, `Playing` during one.
    pub const STATE: &str = "LobbyState";
    pub const PLAYERS: &str = "PlayersIn";
    /// `True` or `False`.
    pub const VOICE_CHAT: &str = "Voice Chat";
    /// One `0` or `1` for each map number.
    pub const MAPS: &str = "Maps";
    /// One `0` or `1` for each mode number.
    pub const MODES: &str = "Modes";
    /// Always [`MARK_VALUE`](super::MARK_VALUE); the list can ask for it to skip fakes.
    pub const MARK: &str = "LobbyKeyId";
    /// Despite its name: `True` when the host runs a modified game, `False` when it does not.
    pub const MODIFIED_HOST: &str = "AllMaps";
    /// Set by the community's FloatingPlayerPatch: the host passes everybody's movement on.
    pub const MOVEMENT_RELAY: &str = "lammas123.FloatingPlayerPatch";
}

pub const MARK_VALUE: &str = "LobbyValId";
pub const STATE_LOBBY: &str = "Lobby";
pub const STATE_PLAYING: &str = "Playing";

/// One row of the server browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LobbyInfo {
    pub id: u64,
    pub name: String,
    pub version: String,
    pub players: u32,
    pub max_players: u32,
    pub state: LobbyState,
    /// The original only crosses the microphone out if the lobby says "False" (`0x147BB70`).
    pub voice_chat: bool,
    pub host: HostKind,
    /// The host has switched a map or a mode off, perhaps one that a mod has added.
    pub reduced: bool,
    /// Which maps and modes the host may choose, by their numbers in `net::tables`. Empty
    /// if the host has not said it for every one of them.
    pub maps: Vec<bool>,
    pub modes: Vec<bool>,
}

/// What a host says about its lobby.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LobbyState {
    /// Everybody is in the dorm.
    Waiting,
    /// A game is running; new players watch until the next one.
    Playing,
    /// Nothing that a real host would write.
    Strange,
}

/// Which game the host says it runs.
///
/// The original keeps modified and unmodified games apart: a modified one lists only
/// lobbies of modified hosts and leaves the others with "Bad Host". This client is not the
/// original game, so it follows the rule for modified games.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKind {
    Modified,
    Unmodified,
    /// The setting is missing.
    Unknown,
}

/// Strangers write the version, too. So much of it is shown.
const LONGEST_VERSION: usize = 16;

/// Why a lobby should not be joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The host runs another version of the game.
    WrongVersion { host: String },
    /// The host runs the unmodified game and has not said that other clients are welcome.
    UnmodifiedHost,
}

/// Without the setting it has one, as in the original (`0x1595F60`).
pub fn has_voice_chat(setting: impl Fn(&str) -> Option<String>) -> bool {
    let setting = setting(key::VOICE_CHAT);
    setting.is_none_or(|on| !on.trim().eq_ignore_ascii_case("false"))
}

impl LobbyInfo {
    /// Reads a lobby through `setting`, which returns a lobby setting or `None`.
    pub fn read(
        id: u64,
        players: u32,
        max_players: u32,
        setting: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let (maps, modes) = (setting(key::MAPS), setting(key::MODES));
        let switched_off = |text: &Option<String>| text.iter().any(|text| text.contains('0'));
        Self {
            id,
            name: display_name(&setting(key::NAME).unwrap_or_default()),
            version: setting(key::VERSION).unwrap_or_default(),
            players,
            max_players,
            state: match setting(key::STATE).as_deref() {
                Some(STATE_LOBBY) => LobbyState::Waiting,
                Some(STATE_PLAYING) => LobbyState::Playing,
                _ => LobbyState::Strange,
            },
            voice_chat: has_voice_chat(&setting),
            host: match setting(key::MODIFIED_HOST).as_deref() {
                Some("True") => HostKind::Modified,
                Some("False") => HostKind::Unmodified,
                _ => HostKind::Unknown,
            },
            reduced: switched_off(&maps) || switched_off(&modes),
            maps: read_choice(maps, &[true; MAPS.len()]),
            modes: read_choice(modes, &MODES.map(|mode| !mode.kind.is_free_play())),
        }
    }

    /// The checks of `SteamManager.LobbyEnter`, in the same order. A missing version is
    /// accepted because Steam may deliver the settings later than the lobby.
    pub fn refusal(&self) -> Option<Refusal> {
        if !self.version.is_empty() && self.version != GAME_VERSION {
            let host = self.shown_version();
            return Some(Refusal::WrongVersion { host });
        }
        (self.host == HostKind::Unmodified).then_some(Refusal::UnmodifiedHost)
    }

    /// The version as it may be written on the screen.
    pub fn shown_version(&self) -> String {
        let version = plain_text(&self.version);
        version.chars().take(LONGEST_VERSION).collect()
    }
}

/// Reads one `0` or `1` for each map or mode. The setting leaves out the numbers that are not
/// `listed`, and they count as on. Mods write their own modes behind all others.
fn read_choice(text: Option<String>, listed: &[bool]) -> Vec<bool> {
    let text = text.unwrap_or_default();
    if text.len() < listed.iter().filter(|listed| **listed).count() {
        return Vec::new();
    }
    let mut digits = text.bytes();
    let is_on = |listed: &bool| !listed || digits.next() == Some(b'1');
    listed.iter().map(is_on).collect()
}

/// The switches above the server list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Search {
    /// Only lobbies near this player; otherwise the whole world.
    pub nearby: bool,
    /// Only lobbies with at least four players.
    pub busy: bool,
    /// Only lobbies that have not started a game.
    pub not_started: bool,
    /// Also lobbies of hosts with the unmodified game.
    pub unmodified_hosts: bool,
}

/// Players a lobby needs to pass [`Search::busy`].
pub const BUSY_PLAYERS: u32 = 4;

/// Free places a lobby needs to be listed.
pub const FREE_PLACES: u8 = 2;

impl Search {
    /// The settings a listed lobby must have, word for word.
    pub fn required_settings(&self) -> Vec<(&'static str, &'static str)> {
        let mut settings = vec![(key::VERSION, GAME_VERSION)];
        if self.busy {
            settings.push((key::MARK, MARK_VALUE));
        }
        if !self.unmodified_hosts {
            settings.push((key::MODIFIED_HOST, "True"));
        }
        if self.not_started {
            settings.push((key::STATE, STATE_LOBBY));
        }
        settings
    }

    /// Orders the answers like the original, fullest first, and drops what the settings
    /// alone cannot exclude.
    pub fn arrange(&self, mut lobbies: Vec<LobbyInfo>) -> Vec<LobbyInfo> {
        lobbies.retain(|lobby| {
            (!self.busy || lobby.players >= BUSY_PLAYERS)
                && (self.unmodified_hosts || lobby.host == HostKind::Modified)
        });
        // Among lobbies with as many players the last answer comes first.
        lobbies.reverse();
        lobbies.sort_by_key(|lobby| std::cmp::Reverse(lobby.players));
        lobbies
    }
}

/// Who can find a lobby that this player opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Visibility {
    Public,
    Friends,
    /// Only invited players and those who know the lobby's number.
    #[default]
    Private,
}

/// What [`Lobbies::poll`] reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LobbyEvent {
    /// The answer to [`Lobbies::search`]; `None` when the service could not be reached.
    Found(Option<Vec<LobbyInfo>>),
    /// This player is in the lobby now, also after creating one.
    Entered(LobbyInfo),
    /// The lobby could not be created or entered; the text is for the player.
    NotEntered(String),
    /// The player accepted an invite or pressed "Join Game" in Steam's friend list.
    Invited { lobby: u64 },
    /// The answer to [`Lobbies::ask_belongings`], which also comes once after the start of the
    /// service. `None`: the service does not say it.
    Belongings(Option<Vec<Stack>>),
}

/// Where lobbies are found, opened and entered: Steam, or a stand-in for trying things out.
pub trait Lobbies: Link {
    /// Must run once in every frame.
    fn poll(&mut self) -> Vec<LobbyEvent>;

    /// Asks for open lobbies; the answer is a [`LobbyEvent::Found`].
    fn search(&mut self, search: &Search);

    /// Enters a lobby; the answer is [`LobbyEvent::Entered`] or [`LobbyEvent::NotEntered`].
    fn join(&mut self, lobby: u64);

    /// Opens a lobby with this player as the host. The answer is the same as for
    /// [`join`](Self::join).
    fn create(
        &mut self,
        visibility: Visibility,
        max_players: u32,
        settings: Vec<(&'static str, String)>,
    );

    /// Leaves the lobby and ends every connection.
    fn leave(&mut self);

    /// The lobby this player is in.
    fn lobby_id(&self) -> Option<u64>;

    /// Friends who are online, with their names.
    fn friends(&self) -> Vec<(PlayerId, String)>;

    /// Whether Steam knows a relation of any kind between this player and another one, for
    /// example a group that both are in (`HasFriend` with `k_EFriendFlagAll`).
    fn knows(&self, player: PlayerId) -> bool;

    /// Invites a friend to the current lobby.
    fn invite(&mut self, friend: PlayerId) -> bool;

    /// Asks what belongs to this player; the answer is a [`LobbyEvent::Belongings`].
    fn ask_belongings(&mut self);

    /// This player wears these items from now on, in every lobby.
    fn wear(&mut self, choice: Choice);
}

/// The settings a host writes when it opens a lobby (`LobbyManager` `0xD14460`,
/// `StartLobby` `0xD123D0`). This client always says that it is not the original game.
///
/// `maps` and `modes` say for each number whether the host may choose it.
pub fn host_settings(
    name: &str,
    voice_chat: bool,
    maps: &[bool; MAPS.len()],
    modes: &[bool; MODES.len()],
) -> Vec<(&'static str, String)> {
    let digit = |on: &bool| if *on { '1' } else { '0' };
    // The list has no place for the lobby and practice (`skipAsString`).
    let selectable = modes
        .iter()
        .zip(&MODES)
        .filter(|(_, mode)| !mode.kind.is_free_play())
        .map(|(on, _)| digit(on));
    vec![
        (key::VERSION, GAME_VERSION.to_owned()),
        (key::NAME, name.to_owned()),
        (key::STATE, STATE_LOBBY.to_owned()),
        (key::PLAYERS, "1".to_owned()),
        (
            key::VOICE_CHAT,
            if voice_chat { "True" } else { "False" }.to_owned(),
        ),
        (key::MARK, MARK_VALUE.to_owned()),
        (key::MAPS, maps.iter().map(digit).collect()),
        (key::MODES, selectable.collect()),
        (key::MODIFIED_HOST, "True".to_owned()),
    ]
}

/// Lobby names are written by strangers: no addresses and no "discord", as in the original
/// (`LobbyListing.SetUI` `0x147BB70`), and also no rich text and only one line.
fn display_name(name: &str) -> String {
    let name = without_addresses(&plain_text(name));
    let name = replace_word(&name, "discord", "");
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.is_empty() {
        "Crab Game".to_owned()
    } else {
        words.join(" ").chars().take(48).collect()
    }
}

/// Removes `TextMeshPro` tags such as `<color=red>` from text that another player wrote and
/// turns line breaks and other control characters into spaces.
pub fn plain_text(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        plain.push_str(&rest[..start]);
        let tag = &rest[start + 1..];
        let is_tag = tag.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '#');
        match tag.find('>') {
            Some(end) if is_tag => rest = &tag[end + 1..],
            _ => {
                plain.push('<');
                rest = tag;
            }
        }
    }
    plain.push_str(rest);
    plain.replace(char::is_control, " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lobby(settings: &[(&str, &str)]) -> LobbyInfo {
        let settings: HashMap<&str, &str> = settings.iter().copied().collect();
        LobbyInfo::read(1, 5, 40, |key| {
            settings.get(key).map(|value| (*value).to_owned())
        })
    }

    #[test]
    fn a_lobby_of_a_modified_host_can_be_joined() {
        let info = lobby(&[
            ("LobbyName", "Ann's lobby"),
            ("Version", "1.362"),
            ("LobbyState", "Playing"),
            ("Voice Chat", "True"),
            ("AllMaps", "True"),
        ]);
        assert_eq!(info.name, "Ann's lobby");
        assert!(info.state == LobbyState::Playing && info.voice_chat);
        assert!(info.maps.is_empty() && !info.reduced);
        assert_eq!(info.refusal(), None);
        assert!(!lobby(&[("Voice Chat", "False")]).voice_chat);
        assert!(lobby(&[]).voice_chat && lobby(&[("Voice Chat", "?")]).voice_chat);
    }

    #[test]
    fn the_version_is_checked_before_the_kind_of_host() {
        let old = lobby(&[("Version", "1.361"), ("AllMaps", "False")]);
        assert_eq!(
            old.refusal(),
            Some(Refusal::WrongVersion {
                host: "1.361".into()
            })
        );
        let huge = "\n".repeat(8192);
        let Some(Refusal::WrongVersion { host }) = lobby(&[("Version", &huge)]).refusal() else {
            panic!("another version");
        };
        assert_eq!(host, " ".repeat(LONGEST_VERSION));
        let unmodified = lobby(&[("Version", "1.362"), ("AllMaps", "False")]);
        assert_eq!(unmodified.refusal(), Some(Refusal::UnmodifiedHost));
        assert_eq!(lobby(&[]).refusal(), None);
    }

    #[test]
    fn unmodified_hosts_are_listed_only_on_request() {
        let modified = lobby(&[("AllMaps", "True")]);
        let unmodified = LobbyInfo {
            players: 9,
            ..lobby(&[("AllMaps", "False")])
        };
        let found = vec![modified.clone(), unmodified.clone()];
        let default = Search::default();
        assert!(default.required_settings().contains(&("AllMaps", "True")));
        assert_eq!(default.arrange(found.clone()), vec![modified.clone()]);
        let all = Search {
            unmodified_hosts: true,
            ..default
        };
        assert!(!all.required_settings().iter().any(|(k, _)| *k == "AllMaps"));
        assert_eq!(all.arrange(found), vec![unmodified, modified]);
    }

    #[test]
    fn names_lose_tags_links_and_line_breaks() {
        let name = |text| lobby(&[("LobbyName", text)]).name;
        assert_eq!(name("<color=red>Fun</color> lobby"), "Fun lobby");
        assert_eq!(name("join https://example.com now"), "join now");
        assert_eq!(name("MyDiscordServer 24/7"), "MyServer 24/7");
        assert_eq!(name("Fun:https://a.bc"), "Fun:");
        assert_eq!(name("a\nb <3"), "a b <3");
        assert_eq!(name(""), "Crab Game");
        assert_eq!(plain_text("1 < 2 > 1"), "1 < 2 > 1");
    }

    #[test]
    fn a_host_says_that_it_is_not_the_original_game() {
        let mut maps = [true; MAPS.len()];
        maps[1] = false;
        let mut modes = [true; MODES.len()];
        modes[1] = false;
        let settings = host_settings("Test", false, &maps, &modes);
        let value = |key: &str| {
            let found = settings.iter().find(|(name, _)| *name == key);
            found.map(|(_, value)| value.as_str())
        };
        assert_eq!(value("AllMaps"), Some("True"));
        let listed = value("Maps").expect("maps are listed");
        assert!(listed.len() == 62 && listed.starts_with("1011"), "{listed}");
        // 17 modes: neither the Waiting Room, number 0, nor Practice, number 13.
        assert_eq!(value("Modes"), Some("01111111111111111"));
        assert_eq!(value("Voice Chat"), Some("False"));

        let read = LobbyInfo::read(1, 1, 15, |key| value(key).map(str::to_owned));
        assert_eq!(read.maps, maps);
        assert_eq!(read.modes, modes);
        assert!(read.reduced);
    }

    #[test]
    fn modes_of_a_mod_are_not_read_but_noticed() {
        let all_on = "1".repeat(17);
        let added = |text: &str| lobby(&[("Modes", &format!("{all_on}{text}"))]);
        let info = added(":1Infection");
        assert!(!info.reduced && info.modes == [true; MODES.len()]);
        let info = added(":0Infection");
        assert!(info.reduced && info.modes == [true; MODES.len()]);
        assert!(lobby(&[("Modes", "1111")]).modes.is_empty());
    }
}
