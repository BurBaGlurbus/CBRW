//! The voice chat of a lobby, as this player hears and uses it.

use super::Online;
use crate::net::client::Client;
use crate::net::convert::vector;
use crate::net::packet::PlayerId;
use crate::net::transport::{Incoming, Link};
use crate::voice::microphone::Pieces;
use crate::voice::playback::Speaker;
use crate::voice::session::Talk;
use bevy::math::Vec3;
use std::collections::{BTreeMap, HashSet};

/// The others are so loud while this player speaks (`VoiceSettings._voiceDuckLevel`), and it
/// takes so many seconds until they are, and until it is over (`0xC24DB0`).
const DUCKED: f32 = 0.5;
const DUCK_SECONDS: f32 = 0.3;
const RETURN_SECONDS: f32 = 0.5;

pub struct VoiceChat {
    talk: Talk,
    speakers: BTreeMap<PlayerId, Speaker>,
    /// Whom this player does not want to hear in this lobby.
    muted: HashSet<PlayerId>,
    is_deaf: bool,
    /// How loud the others are.
    level: f32,
    now: f64,
}

impl VoiceChat {
    pub(super) fn new(link: &dyn Link) -> Self {
        Self {
            talk: Talk::new(link),
            speakers: BTreeMap::new(),
            muted: HashSet::new(),
            is_deaf: false,
            level: 1.0,
            now: 0.0,
        }
    }

    /// Runs once in every frame with everything that `link` has received.
    pub(super) fn update(
        &mut self,
        now: f64,
        link: &mut dyn Link,
        incoming: &[Incoming],
        client: &Client,
    ) {
        let seconds = (now - self.now) as f32;
        self.now = now;
        self.talk.update(now, link, incoming);
        if client.rules().proximity_chat {
            for heard in self.talk.heard() {
                let speaker = self.speakers.entry(heard.from);
                let speaker = speaker.or_insert_with(|| Speaker::new(heard.number));
                speaker.hear(now, heard);
            }
        }
        let talk = &self.talk;
        self.speakers.retain(|&player, _| talk.knows(player));
        self.level = if self.is_on_air() {
            (self.level - seconds * (1.0 - DUCKED) / DUCK_SECONDS).max(DUCKED)
        } else {
            (self.level + seconds * (1.0 - DUCKED) / RETURN_SECONDS).min(1.0)
        };
        for (&player, speaker) in &mut self.speakers {
            let is_dead = client.round().is_some_and(|round| round.is_silent(player));
            let is_silent = is_dead || self.is_deaf || self.muted.contains(&player);
            speaker.set_volume(if is_silent { 0.0 } else { self.level });
            speaker.update(now);
        }
    }

    pub(super) fn dismiss(&mut self, link: &dyn Link, player: PlayerId) {
        self.talk.dismiss(link, player);
    }

    /// Whether somebody takes part, so that they can be heard.
    pub fn knows(&self, player: PlayerId) -> bool {
        self.talk.knows(player)
    }

    /// Whether anybody else takes part.
    pub fn has_company(&self) -> bool {
        self.talk.has_company()
    }

    /// Everybody who has said something, and how it sounds.
    pub fn speakers(&self) -> impl Iterator<Item = (PlayerId, &Speaker)> {
        self.speakers
            .iter()
            .map(|(&player, speaker)| (player, speaker))
    }

    /// Whether somebody's voice sounds right now, even if this player has muted them.
    pub fn is_sounding(&self, player: PlayerId) -> bool {
        let speaker = self.speakers.get(&player);
        speaker.is_some_and(Speaker::is_sounding)
    }

    /// Whether somebody hears this player right now.
    pub fn is_on_air(&self) -> bool {
        self.talk.is_speaking()
    }

    pub fn is_muted(&self, player: PlayerId) -> bool {
        self.muted.contains(&player)
    }

    /// Only this player's own computer knows of it, until the lobby is over
    /// (`LobbyManager` `0xE0A450`).
    pub fn mute(&mut self, player: PlayerId, is_muted: bool) {
        if is_muted {
            self.muted.insert(player);
        } else {
            self.muted.remove(&player);
        }
    }

    /// Whoever wants to hear nobody is not heard either (`PlayerManager.UpdateVcSettings`
    /// `0xEE25C0`).
    pub fn set_deaf(&mut self, is_deaf: bool) {
        self.is_deaf = is_deaf;
    }
}

impl Online {
    pub fn voice(&self) -> &VoiceChat {
        &self.voice
    }

    pub fn voice_mut(&mut self) -> &mut VoiceChat {
        &mut self.voice
    }

    /// Where somebody's voice comes from, in Bevy's axes. Without a place it sounds the same
    /// everywhere.
    pub fn voice_place(&self, player: PlayerId) -> Option<Vec3> {
        self.round()?.voice_place(player).map(vector)
    }

    /// Has to be called in every frame. `pieces` is what the microphone has packed since the
    /// last one, and `eyes` is where this player looks from (in Bevy's axes), as long as they
    /// want to speak. Nobody speaks between two maps.
    pub fn speak(&mut self, eyes: Option<Vec3>, pieces: &Pieces) {
        let has_voice_chat = self.client.rules().proximity_chat;
        let can_speak = has_voice_chat && !self.voice.is_deaf && self.in_scene();
        let eyes = eyes.filter(|_| can_speak);
        let listeners = eyes.zip(self.client.round());
        let listeners = listeners.map(|(eyes, round)| round.listeners(vector(eyes)));
        let listeners = listeners.unwrap_or_default();
        let VoiceChat { talk, now, .. } = &mut self.voice;
        if pieces.is_new {
            talk.begin_anew();
            talk.address(*now, &listeners);
        }
        talk.skip(pieces.skipped);
        for sound in &pieces.sounds {
            talk.speak(&mut *self.link, sound);
        }
        talk.address(*now, &listeners);
    }
}
