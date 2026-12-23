use super::{
    curve::{Key, value_at},
    particles::Rehearsal,
};
use crate::{
    light::{LitMaterial, lit},
    sound::{
        PcmClip, decode_pcm_chunk,
        placed::{Reach, Spot, Tone, Track, Voice},
    },
};
use avian3d::prelude::Position;
use bevy::{
    asset::RenderAssetUsages,
    audio::{GlobalVolume, Volume},
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::PrimitiveTopology,
    prelude::*,
};
use fps_controller::{controller::*, online::Online, shake::perlin_noise};
use std::{io, path::PathBuf, process::Command};

#[derive(Resource)]
struct Imported {
    clips: [PcmClip; 9],
    vertices: Vec<[f32; 3]>,
}

fn decode(mut bytes: &[u8]) -> io::Result<Imported> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid movement cache");
    bytes = bytes.strip_prefix(b"FX01").ok_or_else(invalid)?;
    let mut clips = Vec::new();
    for _ in 0..9 {
        clips.push(decode_pcm_chunk(&mut bytes, "Invalid movement cache")?);
    }
    if bytes.is_empty() || bytes.len() % 36 != 0 {
        return Err(invalid());
    }
    let vertices = bytes
        .chunks_exact(12)
        .map(|v| std::array::from_fn(|i| f32::from_le_bytes(v[i * 4..][..4].try_into().unwrap())))
        .collect();
    Ok(Imported {
        clips: clips.try_into().map_err(|_| invalid())?,
        vertices,
    })
}

pub fn game_data() -> PathBuf {
    let root = std::env::var_os("CRAB_GAME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\Crab Game")
        });
    root.join("Crab Game_Data")
}

pub fn install(app: &mut App) -> io::Result<()> {
    if std::env::args_os().any(|s| s == "--controller-only") {
        return Ok(());
    }
    let data = game_data();
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cache = project.join("target/movement.fx");
    let script = project.join("importers/import_fx.py");
    let mut latest = script.metadata()?.modified()?;
    for name in [
        "sharedassets0.assets",
        "sharedassets0.resource",
        "sharedassets2.assets",
        "sharedassets2.resource",
    ] {
        let path = data.join(name);
        let meta=path.metadata().map_err(|e|io::Error::new(e.kind(),format!("{} ({e}). Set CRAB_GAME_DIR to your Steam game folder or use --controller-only.",path.display())))?;
        latest = latest.max(meta.modified()?);
    }
    if !cache
        .metadata()
        .and_then(|m| m.modified())
        .is_ok_and(|t| t >= latest)
    {
        let status = Command::new("uv")
            .args(["run", "--no-project", "--with", "UnityPy==1.25.4", "python"])
            .arg(script)
            .arg(data)
            .arg(&cache)
            .status()
            .map_err(|e| {
                io::Error::new(e.kind(), format!("Cannot run uv for movement import: {e}"))
            })?;
        if !status.success() {
            return Err(io::Error::other("Movement import failed"));
        }
    }
    let imported = decode(&std::fs::read(cache)?)?;
    app.insert_resource(imported)
        .add_systems(Startup, prepare)
        .add_systems(Update, rehearse)
        .add_systems(
            PostUpdate,
            (
                update_smoke,
                play,
                // Online any damage by the world sounds like that (`lobby::effects`).
                fall.run_if(not(resource_exists::<Online>)),
            )
                .chain()
                .after(MovementEvents)
                .before(TransformSystems::Propagate),
        );
    Ok(())
}

#[derive(Resource)]
pub struct Bank {
    clips: [Handle<PcmClip>; 9],
    mesh: Handle<Mesh>,
    material: Handle<LitMaterial>,
}

impl Bank {
    /// The clips of a step on everything but grass.
    pub fn steps(&self) -> &[Handle<PcmClip>] {
        &self.clips[..4]
    }

    /// The clip of a hard landing.
    pub fn fall(&self) -> &Handle<PcmClip> {
        &self.clips[8]
    }

    /// The smoke of a step.
    pub fn puff(&self, commands: &mut Commands, at: Vec3) {
        burst(commands, self, at);
    }
}

fn prepare(
    mut commands: Commands,
    src: Res<Imported>,
    mut audio: ResMut<Assets<PcmClip>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LitMaterial>>,
) {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, src.vertices.clone());
    mesh.compute_flat_normals();
    commands.insert_resource(Bank {
        clips: src.clips.clone().map(|clip| audio.add(clip)),
        mesh: meshes.add(mesh),
        // "Smoke" of the prefab "PlayerStep".
        material: materials.add(lit(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.5,
            ..default()
        })),
    });
    commands.remove_resource::<Imported>();
}

/// The smoke of the first step would come late, because the renderer does not know it yet.
fn rehearse(mut commands: Commands, bank: Res<Bank>, cameras: Query<(), Added<FpsCamera>>) {
    if !cameras.is_empty() {
        commands.spawn((
            Rehearsal::default(),
            Mesh3d(bank.mesh.clone()),
            MeshMaterial3d(bank.material.clone()),
            NotShadowCaster,
            Transform::from_scale(Vec3::splat(1e-6)),
        ));
    }
}

#[derive(Component)]
pub struct Grass;
#[derive(Component)]
struct Sliding(Entity);
#[derive(Component)]
struct Smoke {
    age: f32,
    life: f32,
    size: f32,
    velocity: Vec3,
    seed: f32,
    origin: Vec3,
}

fn range(a: f32, b: f32) -> f32 {
    a + (b - a) * fastrand::f32()
}
fn burst(commands: &mut Commands, bank: &Bank, at: Vec3) {
    for _ in 0..4 {
        let angle = range(0., std::f32::consts::TAU);
        let radial = Vec3::new(angle.cos(), 0., angle.sin()) * fastrand::f32().sqrt();
        let origin = at + radial * 0.2;
        let size = range(0.015, 0.13);
        let velocity =
            (Vec3::Y + radial * 65.1_f32.to_radians().tan()).normalize() * range(5., 12.);
        commands.spawn((
            Mesh3d(bank.mesh.clone()),
            MeshMaterial3d(bank.material.clone()),
            (NotShadowCaster, NotShadowReceiver),
            Transform::from_translation(origin)
                .with_rotation(Quat::from_rotation_y(angle))
                .with_scale(Vec3::splat(size * size_at(0.))),
            Smoke {
                age: 0.,
                life: range(0.1, 1.),
                size,
                velocity,
                seed: range(0., 256.),
                origin,
            },
        ));
    }
}

/// How loud the source of a step, a swing or a throw is over the distance.
pub const STEP_CURVE: [Key; 5] = [
    (0.1, 1.0, -10.004),
    (0.2, 0.5, -2.501),
    (0.4, 0.25, -0.625),
    (0.8, 0.125, -0.156),
    (1.0, 0.0, -0.1),
];

/// The source of the prefab `PlayerStep`, which every step leaves behind where the foot was.
pub const STEP: Tone = Tone {
    volume: 0.5,
    pitch: 1.0,
    reach: Reach::Curve {
        far: 50.0,
        keys: &STEP_CURVE,
    },
    blend: 1.0,
    doppler: 1.0,
};
/// The lowest and the highest pitch of a step.
pub const STEP_PITCHES: [f32; 2] = [0.8, 1.1];

/// The sources of the player itself have no place.
fn once(commands: &mut Commands, clip: &Handle<PcmClip>, volume: f32, speed: f32) {
    commands.spawn((
        AudioPlayer(clip.clone()),
        PlaybackSettings::DESPAWN
            .with_volume(Volume::Linear(volume))
            .with_speed(speed),
    ));
}

type Loop<'a> = (Entity, &'a Sliding, Option<&'a mut AudioSink>);

fn play(
    mut commands: Commands,
    bank: Res<Bank>,
    mut steps: MessageReader<Footstep>,
    mut jumps: MessageReader<Jumped>,
    mut slides: MessageReader<SlideStarted>,
    players: Query<(Entity, &Position, &FpsController)>,
    grass: Query<(), With<Grass>>,
    (mut loops, master): (Query<Loop>, Option<Res<GlobalVolume>>),
    (clips, mut tracks): (Res<Assets<PcmClip>>, ResMut<Assets<Track>>),
) {
    let master = master.map_or(Volume::Linear(1.0), |master| master.volume);
    for step in steps.read() {
        burst(&mut commands, &bank, step.position);
        let on_grass = players
            .get(step.entity)
            .ok()
            .and_then(|(_, _, c)| c.ground_entity)
            .is_some_and(|ground| grass.contains(ground));
        let clip = &bank.clips[fastrand::usize(if on_grass { 4..6 } else { 0..4 })];
        if let Some(clip) = clips.get(clip) {
            let [low, high] = STEP_PITCHES;
            let tone = Tone {
                pitch: range(low, high),
                ..STEP
            };
            let (voice, track) = Voice::new(clip, false, tone, Spot::At(step.position));
            let track = AudioPlayer(tracks.add(track));
            commands.spawn((voice, track, PlaybackSettings::DESPAWN));
        }
    }
    for jump in jumps.read() {
        if let Ok((_, pos, _)) = players.get(jump.entity) {
            burst(&mut commands, &bank, pos.0);
        }
    }
    for _ in slides.read() {
        once(&mut commands, &bank.clips[6], 0.7, 1.);
    }
    for (id, owner, sink) in &mut loops {
        let volume = players
            .get(owner.0)
            .ok()
            .filter(|(_, _, c)| !c.dead)
            .map_or(0., |(_, _, c)| c.slide_volume);
        if volume <= 0. {
            commands.entity(id).despawn();
        } else if let Some(mut sink) = sink {
            // The master volume is only applied when a sound begins.
            sink.set_volume(Volume::Linear(volume) * master);
        }
    }
    for (entity, _, c) in &players {
        if !c.dead && c.slide_volume > 0. && !loops.iter().any(|(_, owner, _)| owner.0 == entity) {
            commands.spawn((
                Sliding(entity),
                AudioPlayer(bank.clips[7].clone()),
                PlaybackSettings::LOOP.with_volume(Volume::Linear(c.slide_volume)),
            ));
        }
    }
}

fn fall(mut commands: Commands, bank: Res<Bank>, mut lands: MessageReader<Landed>) {
    for _ in lands.read().filter(|land| land.damage.is_some()) {
        once(&mut commands, bank.fall(), 0.65, range(0.9, 1.1));
    }
}

// PlayerStep's size-over-lifetime module.
pub const STEP_SIZES: [Key; 4] = [
    (0., 0.012195587, 0.),
    (0.08258593, 1., 1.6155894),
    (0.21794909, 0.98170733, -2.903211),
    (1., 0., 0.),
];

fn size_at(t: f32) -> f32 {
    value_at(&STEP_SIZES, t)
}

fn update_smoke(
    mut commands: Commands,
    time: Res<Time>,
    mut particles: Query<(Entity, &mut Smoke, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (id, mut p, mut tr) in &mut particles {
        p.age += dt;
        let t = p.age / p.life;
        if t >= 1. {
            commands.entity(id).despawn();
            continue;
        }
        let speed = p.velocity.length();
        let next = 0.028 + (speed - 0.028) * 0.7_f32.powf(dt * 60.);
        let dir = p.velocity.normalize_or_zero();
        p.origin += dir * (0.028 * dt + (speed - next) / (-60. * 0.7_f32.ln()));
        p.velocity = dir * next;
        let noise = |k| perlin_noise(p.seed + k, p.age * 0.5) - perlin_noise(p.seed + k, 0.);
        tr.translation = p.origin + Vec3::new(noise(0.), noise(9.), noise(17.)) * (1. - t);
        tr.scale = Vec3::splat(p.size * size_at(t));
        tr.rotate_y(dt * 1.7453 * (1. - 1.925 * t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_partial_cache() {
        for data in [&b""[..], b"FX01", b"FX01garbage123456"] {
            assert!(decode(data).is_err());
        }
    }

    #[test]
    #[ignore = "requires locally imported Steam files"]
    fn movement_playback() {
        let src = decode(&std::fs::read("target/movement.fx").unwrap()).unwrap();
        assert_eq!(src.vertices.len(), 60);
        for c in &src.clips {
            assert!(c.decoder().any(|x| x.abs() > 0.001));
        }
        let mut app = App::new();
        app.init_resource::<Assets<PcmClip>>()
            .init_resource::<Assets<Track>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<LitMaterial>>()
            .insert_resource(src)
            .insert_resource(Time::<()>::default())
            .add_message::<Footstep>()
            .add_message::<Landed>()
            .add_message::<Jumped>()
            .add_message::<SlideStarted>()
            .add_systems(Startup, prepare)
            .add_systems(Update, (update_smoke, play, fall).chain());
        let w = app.world_mut();
        let floor = w.spawn(Grass).id();
        let mut player = FpsController::default();
        player.slide_volume = 0.3;
        player.ground_entity = Some(floor);
        let entity = w.spawn((Position(Vec3::Y), player)).id();
        w.write_message(Footstep {
            entity,
            position: Vec3::ZERO,
        });
        w.write_message(Jumped { entity });
        w.write_message(Landed {
            entity,
            fall_speed: -45.,
            damage: Some(32),
        });
        w.write_message(SlideStarted { entity });
        app.update();
        let w = app.world_mut();
        assert_eq!(w.query::<&Smoke>().iter(w).count(), 8);
        let sounds = w
            .query::<&AudioPlayer<PcmClip>>()
            .iter(w)
            .map(|s| s.0.clone())
            .collect::<Vec<_>>();
        assert_eq!(sounds.len(), 3);
        let clips = &w.resource::<Bank>().clips;
        assert!(clips[6..].iter().all(|s| sounds.contains(s)));
        // The step is heard from where the foot was, and it is one on grass.
        let on_grass: Vec<Vec<f32>> = {
            let known = w.resource::<Assets<PcmClip>>();
            let clip = |clip| known.get(clip).unwrap().0.clone().collect();
            clips[4..6].iter().map(clip).collect()
        };
        let mut steps = w.query::<(&Voice, &AudioPlayer<Track>)>();
        let (step, track) = steps.single(w).unwrap();
        assert_eq!(step.spot, Spot::At(Vec3::ZERO));
        let track = w.resource::<Assets<Track>>().get(&track.0).unwrap();
        assert!(on_grass.contains(&track.samples()));
        app.update();
        let w = app.world_mut();
        assert_eq!(w.query::<&Sliding>().iter(w).count(), 1);
        w.get_mut::<FpsController>(entity).unwrap().slide_volume = 0.;
        w.resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs(1));
        app.update();
        let w = app.world_mut();
        assert_eq!(w.query::<&Smoke>().iter(w).count(), 0);
        assert_eq!(w.query::<&Sliding>().iter(w).count(), 0);
    }
}

/// Short in-engine preview with the burst in front of the starting camera.
pub fn preview(
    mut frame: Local<u32>,
    mut player: Single<(Entity, &mut FpsController)>,
    mut steps: MessageWriter<Footstep>,
    mut slides: MessageWriter<SlideStarted>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    let entity = player.0;
    match *frame {
        30 | 60 => {
            steps.write(Footstep {
                entity,
                position: Vec3::new(0., 2., 5.),
            });
        }
        90 => {
            slides.write(SlideStarted { entity });
        }
        180 => {
            exit.write(AppExit::Success);
        }
        _ => {}
    }
    if (90..130).contains(&*frame) {
        player.1.slide_volume = 0.35;
    }
}
