//! The sound sources of the original (`AudioSource` and `RandomSfx`): which clips they play,
//! how loud, how high, and how far away they are heard.

use crate::{
    effect::{
        curve::Key,
        movement::{STEP as OWN_STEP, STEP_CURVE as ITEM_CURVE, STEP_PITCHES},
    },
    lobby::art::Art,
    sound::{
        PcmClip,
        filters::Filter,
        placed::{Reach, Spot, Tone, Track, Voice, hush},
        reverb::Acoustics,
    },
};
use bevy::{ecs::system::SystemParam, prelude::*};

/// One source of the original.
#[derive(Debug, Clone, Copy)]
pub struct Sound {
    /// One of them plays, at random.
    clips: &'static [&'static str],
    volume: f32,
    /// The pitch is a random one between these two.
    pitch: [f32; 2],
    reach: Reach,
    blend: f32,
    doppler: f32,
    loops: bool,
    /// It ends together with the thing that it comes from.
    is_bound: bool,
    hall: Option<Hall>,
}

impl Sound {
    /// It has no place and sounds the same everywhere.
    pub const fn flat(clips: &'static [&'static str], volume: f32) -> Self {
        Self {
            clips,
            volume,
            pitch: [1.0; 2],
            reach: Reach::Everywhere,
            blend: 1.0,
            doppler: 1.0,
            loops: false,
            is_bound: false,
            hall: None,
        }
    }

    const fn placed(clips: &'static [&'static str], volume: f32, reach: Reach) -> Self {
        Self {
            reach,
            ..Self::flat(clips, volume)
        }
    }

    const fn pitched(self, low: f32, high: f32) -> Self {
        Self {
            pitch: [low, high],
            ..self
        }
    }

    const fn doppler(self, doppler: f32) -> Self {
        Self { doppler, ..self }
    }

    pub const fn looping(self) -> Self {
        Self {
            loops: true,
            ..self
        }
    }

    const fn bound(self) -> Self {
        Self {
            is_bound: true,
            ..self
        }
    }

    pub const fn in_hall(self, hall: Hall) -> Self {
        Self {
            hall: Some(hall),
            ..self
        }
    }

    /// The same source with other clips.
    pub const fn with(self, clips: &'static [&'static str]) -> Self {
        Self { clips, ..self }
    }

    /// The same source, so many times as loud.
    pub const fn louder(self, share: f32) -> Self {
        Self {
            volume: share * self.volume,
            ..self
        }
    }

    /// The same source with a fixed pitch.
    pub const fn at_pitch(self, pitch: f32) -> Self {
        self.pitched(pitch, pitch)
    }
}

/// The sources with an `AudioReverbFilter`. All that one of them plays goes through the same
/// reverberation, and each sound cuts off the one before.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hall {
    /// Start and end of a round.
    Round,
    Clock,
    Riser,
    Siren,
    Lights,
    /// A lamp of the win screen.
    Lamp(usize),
    SlabLowers,
    SlabFalls,
    SlabLands,
    StageGood,
    StageBad,
    StageNext,
    StageClock,
    StatueSpeaks,
    StatueTurns,
    StatueScans,
}

impl Hall {
    /// All but the statue's hum, which comes with its map, are presets of Unity.
    const fn acoustics(self) -> Acoustics {
        match self {
            Self::Round | Self::Siren => Acoustics::CAVE,
            Self::Clock | Self::Riser => Acoustics::ARENA,
            Self::SlabLowers | Self::SlabFalls | Self::SlabLands => Acoustics::ARENA,
            Self::Lights | Self::Lamp(_) => Acoustics::HANGAR,
            Self::StageGood | Self::StageBad | Self::StageNext | Self::StageClock => {
                Acoustics::ROOM
            }
            Self::StatueSpeaks | Self::StatueTurns | Self::StatueScans => Acoustics::MOUNTAINS,
        }
    }
}

/// The filters of these sources, from the first sound on. They keep what was heard in them until
/// the scene ends.
#[derive(Resource, Default)]
pub struct Halls(Vec<(Hall, Filter)>);

impl Halls {
    fn filter(&mut self, hall: Hall) -> Filter {
        let known = self.0.iter().find(|(known, _)| *known == hall);
        if let Some((_, filter)) = known {
            return filter.clone();
        }
        let filter = Filter::reverb(hall.acoustics());
        self.0.push((hall, filter.clone()));
        filter
    }
}

/// As loud as `near / distance`, as Unity's logarithmic sources are.
const fn falling(near: f32) -> Reach {
    Reach::Falling { near }
}

const fn curve(far: f32, keys: &'static [Key]) -> Reach {
    Reach::Curve { far, keys }
}

/// The curves of the sources that have one of their own (`rolloffCustomCurve`).
const PICKUP_CURVE: [Key; 4] = [
    (0.1333, 1.0, -7.503),
    (0.2667, 0.5, -1.876),
    (0.5333, 0.1714, -0.469),
    (1.0, 0.0, -0.133),
];
const SNOW_CURVE: [Key; 3] = [
    (0.0, 0.9994, -0.673),
    (0.2896, 0.303, -0.67),
    (1.0, 0.0, -0.02),
];
const HIT_CURVE: [Key; 5] = [
    (0.075, 1.0, -13.339),
    (0.15, 0.5, -3.335),
    (0.3, 0.25, -0.834),
    (0.6, 0.125, -0.208),
    (1.0, 0.0, -0.075),
];
const SHOT_CURVE: [Key; 6] = [
    (0.05, 1.0, -20.008),
    (0.1, 0.5, -5.002),
    (0.2, 0.25, -1.251),
    (0.4, 0.125, -0.313),
    (0.8, 0.0625, -0.078),
    (1.0, 0.0, -0.05),
];
const SPLASH_CURVE: [Key; 6] = [
    (0.05, 1.0, -20.008),
    (0.1, 0.5, -5.002),
    (0.2, 0.25, -1.25),
    (0.4, 0.125, -0.313),
    (0.7978, 0.0363, -0.078),
    (1.0, 0.0, -0.05),
];

// Rounds (`GameAudio`, `RewardUI`, `ScoreVisuals`)
pub const TICK: Sound = Sound::flat(&["Clock"], 0.25)
    .pitched(0.98, 1.02)
    .in_hall(Hall::Clock);
pub const RISER: Sound = Sound::flat(&["Riser0", "Riser1"], 0.12)
    .pitched(0.98, 1.02)
    .in_hall(Hall::Riser);
pub const ROUND_START: Sound = Sound::flat(&["RoundStart"], 0.75).in_hall(Hall::Round);
pub const ROUND_END: Sound = ROUND_START.with(&["RoundEnd"]);
pub const REWARD: Sound = Sound::flat(&["Reward"], 1.0);
pub const HAT: Sound = Sound::flat(&["Score"], 0.55).looping();
pub const HILL: Sound = Sound::flat(&["Score"], 0.65).looping();
pub const LIGHTS: Sound = Sound::flat(&["Lights"], 0.75).in_hall(Hall::Lights);
pub const TAG: Sound = Sound::placed(&["Tag"], 0.6, falling(5.0)).pitched(0.8, 1.2);

// Players
/// The same source as that of the own steps, whose clips it has.
pub const STEP: Sound =
    Sound::placed(&[], OWN_STEP.volume, OWN_STEP.reach).pitched(STEP_PITCHES[0], STEP_PITCHES[1]);
/// Its clip is that of a hard landing offline.
pub const HURT: Sound = Sound::flat(&[], 0.65).pitched(0.9, 1.1);
const PUNCH: Sound = Sound::flat(&["Punch1", "Punch2"], 0.5).pitched(0.9, 1.15);
pub const HIT_MARKER: Sound = Sound::flat(&["Hitmarker"], 0.8);
pub const SNOWBALL_MARKER: Sound = Sound::flat(&["Hitmarker"], 0.9);
pub const EXPLOSION: Sound =
    Sound::placed(&["ExplodePlayer"], 1.0, curve(150.0, &HIT_CURVE)).pitched(0.9, 1.1);

// Items
const EQUIP: Sound = Sound::flat(&[], 0.75);
const SWING: Sound = Sound::placed(&[], 0.8, curve(40.0, &ITEM_CURVE))
    .pitched(0.8, 1.2)
    .doppler(1.5);
const SHOT: Sound = Sound::placed(&[], 1.0, curve(100.0, &SHOT_CURVE)).pitched(0.85, 1.15);
const HIT_THING: Sound = Sound::placed(&[], 0.7, curve(60.0, &HIT_CURVE)).pitched(0.8, 1.2);
pub const EMPTY: Sound = EQUIP.with(&["Empty_Shot"]);
pub const PICKUP: Sound =
    Sound::placed(&["Armor2"], 0.6, curve(30.0, &PICKUP_CURVE)).pitched(1.0, 1.2);
pub const FUSE: Sound = Sound::placed(&["BombFuse"], 0.35, falling(4.0))
    .doppler(1.5)
    .looping();
pub const HIT_PLAYER: Sound =
    Sound::placed(&["PlayerHit_Bullet"], 0.8, curve(80.0, &HIT_CURVE)).pitched(0.8, 1.2);
pub const SNOWBALL_FLIES: Sound = SWING.with(&["Swing"]).bound();
pub const SNOWBALL_BURSTS: Sound = Sound::placed(&["SnowballHit"], 1.0, curve(70.0, &SNOW_CURVE));

// Things of the maps
/// `LobbyReadyInteract.readySfx` and `unreadySfx`.
const READY: Sound = Sound::placed(&["Ready"], 0.4, falling(5.0)).at_pitch(1.1);
const UNREADY: Sound = READY.at_pitch(0.7);
const BREAKS: Sound = Sound::placed(&["IceBreak"], 0.75, falling(5.0));
pub const GLASS_BREAKS: Sound = BREAKS.with(&["GlassBreak"]).pitched(0.8, 1.2);
/// Stones of ice and rock, and platforms.
pub const STONE_BREAKS: Sound = BREAKS.pitched(0.85, 1.15);
pub const PLATFORM_CRACKS: Sound = BREAKS.with(&["Rock_Breaking"]).pitched(0.98, 1.02);
pub const TILE: Sound = Sound::flat(&["onTile"], 0.5).pitched(1.0, 1.1);
pub const BURN: Sound = Sound::flat(&["FireDamage"], 0.5).pitched(0.8, 1.2);
pub const WATER_SPLASHES: Sound =
    Sound::placed(&["Water Splash"], 0.4, curve(100.0, &SPLASH_CURVE)).pitched(0.8, 1.2);
pub const LAVA_SPLASHES: Sound =
    Sound::placed(&["Water Splash"], 0.6, falling(5.0)).pitched(0.8, 1.2);
/// It is over before the lava falls again (`MoveLava.siren` does not loop).
pub const SIREN: Sound = Sound::flat(&["siren"], 0.5).in_hall(Hall::Siren);
pub const BOULDER: Sound = Sound::placed(&["RockSlide"], 1.0, falling(4.0))
    .at_pitch(0.5)
    .doppler(2.0)
    .looping();
pub const SLAB_LOWERS: Sound = Sound::placed(&["Move 1"], 1.0, falling(30.0))
    .doppler(1.5)
    .in_hall(Hall::SlabLowers);
pub const SLAB_FALLS: Sound = SLAB_LOWERS.with(&["Move Fast"]).in_hall(Hall::SlabFalls);
pub const SLAB_LANDS: Sound = Sound {
    blend: 0.2,
    ..Sound::placed(&["HitGroundHard"], 0.7, falling(30.0)).in_hall(Hall::SlabLands)
};
pub const BLOCK_GROWS: Sound = Sound::placed(&["Move 1"], 1.0, falling(15.0)).doppler(2.0);
pub const BLOCK_FALLS: Sound = BLOCK_GROWS.with(&["Move Fast"]);
pub const BLOCK_LANDS: Sound = BLOCK_GROWS.with(&["HitGroundHard"]);
pub const STAGE_GOOD: Sound = Sound::flat(&["GreenLight"], 0.5).in_hall(Hall::StageGood);
pub const STAGE_BAD: Sound = Sound::flat(&["RedLight"], 0.5).in_hall(Hall::StageBad);
pub const STAGE_NEXT: Sound = Sound::flat(&["NextPlayer"], 0.5).in_hall(Hall::StageNext);
pub const STAGE_CLOCK: Sound = Sound::flat(&["Timer_Fast_clock"], 0.25)
    .looping()
    .in_hall(Hall::StageClock);
pub const BUTTON_CLICKS: Sound = Sound::placed(&["ButtonClick"], 0.4, falling(5.0));
pub const BUTTON_MOVES: Sound = BUTTON_CLICKS.with(&["ButtonMove"]);
pub const STATUE_RED: Sound =
    Sound::placed(&["RedLight"], 0.5, falling(100.0)).in_hall(Hall::StatueSpeaks);
pub const STATUE_GREEN: Sound = STATUE_RED.with(&["GreenLight"]);
pub const STATUE_TURNS: Sound =
    Sound::placed(&["StatueTurn"], 0.9, falling(20.0)).in_hall(Hall::StatueTurns);
pub const STATUE_ALARM: Sound = STATUE_TURNS.with(&["StatueAlarm"]);
pub const STATUE_SCANS: Sound = Sound::placed(&["StatueScan"], 0.5, falling(20.0))
    .looping()
    .in_hall(Hall::StatueScans);

// The crab
pub const CRAB_HUMS: Sound = Sound::placed(&["CrabAmbience"], 1.0, falling(16.0)).looping();
pub const CRAB_JUMPS: Sound = Sound::placed(&["CrabJump"], 1.0, falling(30.0));
pub const CRAB_SLAMS: Sound = CRAB_JUMPS.with(&["SlamWindup"]);
pub const CRAB_RAINS: Sound = CRAB_JUMPS.with(&["CrabRain"]);
pub const CRAB_DIES: Sound = Sound::placed(&["CrabDeath"], 1.0, falling(20.0));
pub const CRAB_LANDS: Sound =
    Sound::placed(&["HitGroundHard"], 1.0, falling(50.0)).pitched(0.6, 0.7);
pub const SPIKES_START: Sound = CRAB_LANDS.with(&["CrabBallExplode"]);
pub const BALL_BURSTS: Sound = SPIKES_START.louder(0.75);
pub const SPIKES_RISE: Sound = Sound::placed(&["SpikesStart"], 1.0, falling(5.0));
pub const GROUND_RUMBLES: Sound = Sound::placed(&["SpikesRumbling"], 0.8, falling(20.0));
pub const BALL_FALLS: Sound = Sound::placed(&["BallSpawn"], 0.705, falling(30.0));
pub const BALL_BURNS: Sound = Sound::placed(&["Fireball_ambient"], 0.75, falling(12.0))
    .doppler(3.0)
    .looping();

// The win screen
pub const CHEERS: Sound = Sound::flat(&["Cheering"], 0.35).looping();
pub const DROP: Sound = Sound::flat(&["Pickup"], 0.75).pitched(0.9, 1.1);

/// The clips of an item (`SoundComponent`), by its number.
struct ItemClips {
    equip: &'static [&'static str],
    attack: &'static [&'static str],
    hit: &'static [&'static str],
}

const BLUNT: ItemClips = ItemClips {
    equip: &["equip_bat"],
    attack: &["Swing"],
    hit: &["Bat_hit0", "Bat_hit1", "Bat_hit2"],
};
const BLADE_HITS: &[&str] = &["Katana_hitObject", "Katana_hitObject1"];

const fn gun(equip: &'static [&'static str], attack: &'static [&'static str]) -> ItemClips {
    ItemClips {
        equip,
        attack,
        hit: &["BulletHit_object"],
    }
}

const fn blade(hit: &'static [&'static str]) -> ItemClips {
    ItemClips {
        equip: &["Katana_Equip"],
        attack: &["Katana_use", "Katana_use1"],
        hit,
    }
}

const ITEM_CLIPS: [ItemClips; 11] = [
    gun(&["AR_equip"], &["AR_Shot"]),
    gun(&["Pistol_Equip"], &["Pistol_Shoot"]),
    gun(&["Pistol_Equip"], &["Revolver_shot"]),
    gun(&["Shotgun_Equip"], &["Shotgun_Shoot"]),
    BLUNT,
    ItemClips {
        equip: &["Metal_swing"],
        attack: &["Swing"],
        hit: BLADE_HITS,
    },
    blade(BLADE_HITS),
    blade(&["Katana_hitObject1"]),
    ItemClips {
        equip: &["Metal_swing"],
        attack: &["Metal_swing"],
        hit: BLADE_HITS,
    },
    BLUNT,
    BLUNT,
];

fn clips(item: i32) -> Option<&'static ItemClips> {
    ITEM_CLIPS.get(usize::try_from(item).ok()?)
}

/// An item comes into the own hand.
pub fn equip(item: i32) -> Option<Sound> {
    Some(EQUIP.with(clips(item)?.equip))
}

/// A swing or a shot.
pub fn attack(item: i32, is_gun: bool) -> Option<Sound> {
    let source = if is_gun { SHOT } else { SWING };
    Some(source.with(clips(item)?.attack))
}

/// An item meets something that is not a player.
pub fn hit(item: i32) -> Option<Sound> {
    Some(HIT_THING.with(clips(item)?.hit))
}

/// A sound or an effect of the place in which the player is. It ends with that.
#[derive(Component)]
pub struct OfScene;

/// Sources of which there is only one, so that whatever they play cuts off the last sound.
/// All but the first four go on until something ends.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lasting {
    Fist,
    /// `PlayerInventory.itemAudio`: an item comes into the hand, or its last bullet has gone.
    Hand,
    Ready,
    Unready,
    Riser,
    Hat,
    Hill,
    Siren,
    StageClock,
    Scan,
    Crab,
}

impl Lasting {
    fn sound(self) -> Sound {
        match self {
            Self::Fist => PUNCH,
            Self::Hand => EQUIP,
            Self::Ready => READY,
            Self::Unready => UNREADY,
            Self::Riser => RISER,
            Self::Hat => HAT,
            Self::Hill => HILL,
            Self::Siren => SIREN,
            Self::StageClock => STAGE_CLOCK,
            Self::Scan => STATUE_SCANS,
            Self::Crab => CRAB_HUMS,
        }
    }
}

/// Plays the sources.
#[derive(SystemParam)]
pub struct Speaker<'w, 's> {
    commands: Commands<'w, 's>,
    art: Res<'w, Art>,
    clips: Res<'w, Assets<PcmClip>>,
    tracks: ResMut<'w, Assets<Track>>,
    lasting: Query<'w, 's, (Entity, &'static Lasting)>,
    halls: ResMut<'w, Halls>,
    in_halls: Query<'w, 's, (Entity, &'static Hall)>,
}

impl Speaker<'_, '_> {
    /// Plays a sound that has no place of its own.
    pub fn play(&mut self, sound: Sound) -> Option<EntityCommands<'_>> {
        self.play_at(sound, Vec3::ZERO)
    }

    pub fn play_at(&mut self, sound: Sound, place: Vec3) -> Option<EntityCommands<'_>> {
        self.play_from(sound, Spot::At(place))
    }

    /// Plays a sound that goes with something.
    pub fn play_with(&mut self, sound: Sound, thing: Entity) -> Option<EntityCommands<'_>> {
        self.play_from(sound, Spot::With(thing, Vec3::ZERO))
    }

    /// `PunchPlayers.sfx` sounds with this player's punches and with everything that pushes
    /// this player (`PlayerMovement.PushPlayer` `0x17C07F0`).
    pub fn punch(&mut self) {
        self.begin(Lasting::Fist, Spot::At(Vec3::ZERO));
    }

    /// What this player has in the hand makes a sound, and the one before ends.
    pub fn handle(&mut self, sound: Sound) {
        self.begin_with(Lasting::Hand, sound, Spot::At(Vec3::ZERO));
    }

    /// Begins a lasting sound anew.
    pub fn begin(&mut self, which: Lasting, spot: Spot) {
        self.begin_with(which, which.sound(), spot);
    }

    fn begin_with(&mut self, which: Lasting, sound: Sound, spot: Spot) {
        self.end(which);
        if let Some(mut voice) = self.play_from(sound, spot) {
            voice.insert(which);
        }
    }

    pub fn end(&mut self, which: Lasting) {
        for (voice, _) in self
            .lasting
            .iter()
            .filter(|(_, lasting)| **lasting == which)
        {
            self.commands.entity(voice).try_remove::<Lasting>();
            hush(&mut self.commands, voice);
        }
    }

    /// A lasting sound without a place is heard now, or not.
    pub fn keep(&mut self, which: Lasting, is_heard: bool) {
        let plays = self.lasting.iter().any(|(_, lasting)| *lasting == which);
        match (plays, is_heard) {
            (false, true) => self.begin(which, Spot::At(Vec3::ZERO)),
            (true, false) => self.end(which),
            _ => {}
        }
    }

    pub fn play_from(&mut self, sound: Sound, spot: Spot) -> Option<EntityCommands<'_>> {
        let name = fastrand::choice(sound.clips)?;
        debug!("{name} from {spot:?}");
        let clip = self.art.sound(name)?.clone();
        self.play_clip(&clip, sound, spot)
    }

    /// Plays a clip that is not among the ones for online play.
    pub fn play_clip(
        &mut self,
        clip: &Handle<PcmClip>,
        sound: Sound,
        spot: Spot,
    ) -> Option<EntityCommands<'_>> {
        let clip = self.clips.get(clip)?;
        let [low, high] = sound.pitch;
        let tone = Tone {
            volume: sound.volume,
            pitch: low + (high - low) * fastrand::f32(),
            reach: sound.reach,
            blend: sound.blend,
            doppler: sound.doppler,
        };
        let (mut voice, track) = Voice::new(clip, sound.loops, tone, spot);
        voice.is_bound |= sound.is_bound;
        let filter = sound.hall.map(|hall| self.halls.filter(hall));
        let track = AudioPlayer(self.tracks.add(track.through(filter)));
        // Nobody but the game itself ends what loops.
        let settings = if sound.loops {
            PlaybackSettings::ONCE
        } else {
            PlaybackSettings::DESPAWN
        };
        let last = self
            .in_halls
            .iter()
            .filter(|(_, hall)| Some(**hall) == sound.hall);
        for (voice, _) in last {
            hush(&mut self.commands, voice);
        }
        let mut voice = self.commands.spawn((voice, track, settings, OfScene));
        if let Some(hall) = sound.hall {
            voice.insert(hall);
        }
        Some(voice)
    }

    pub fn stop(&mut self, voice: Entity) {
        hush(&mut self.commands, voice);
    }
}

pub(super) fn fall_silent(
    mut commands: Commands,
    mut halls: ResMut<Halls>,
    things: Query<(Entity, Has<Voice>), With<OfScene>>,
) {
    for (thing, is_voice) in &things {
        if is_voice {
            hush(&mut commands, thing);
        } else {
            // Some are part of others.
            commands.entity(thing).try_despawn();
        }
    }
    *halls = Halls::default();
}

#[cfg(test)]
mod tests {
    use super::*;
    use fps_controller::net::items::{ITEMS, Slot};

    #[test]
    fn every_weapon_has_its_sounds() {
        for (number, item) in ITEMS.iter().enumerate() {
            let is_weapon = item.slot != Slot::Other && number < 11;
            let sounds = [equip, hit].map(|sound| sound(number as i32));
            for sound in sounds.into_iter().chain([attack(number as i32, false)]) {
                assert_eq!(sound.is_some(), is_weapon, "{}", item.name);
                assert!(sound.is_none_or(|sound| !sound.clips.is_empty()));
            }
        }
        assert!(equip(-1).is_none());
    }
}
