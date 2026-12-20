use avian3d::prelude::Position;
use bevy::{
    asset::RenderAssetUsages,
    audio::{AddAudioSource, Volume},
    mesh::PrimitiveTopology,
    prelude::*,
};
use fps_controller::{controller::*, shake::perlin_noise};
use rodio::buffer::SamplesBuffer;
use std::{
    io::{self, Read},
    path::PathBuf,
    process::Command,
};

#[derive(Asset, TypePath, Clone)]
struct Clip(SamplesBuffer);
impl Decodable for Clip {
    type Decoder = SamplesBuffer;
    fn decoder(&self) -> SamplesBuffer {
        self.0.clone()
    }
}

#[derive(Resource)]
struct Imported {
    clips: [Clip; 9],
    vertices: Vec<[f32; 3]>,
}

fn decode(mut bytes: &[u8]) -> io::Result<Imported> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid movement cache");
    bytes = bytes.strip_prefix(b"FX01").ok_or_else(invalid)?;
    let mut clips = Vec::new();
    for _ in 0..9 {
        let mut header = [0; 10];
        bytes.read_exact(&mut header)?;
        let channels = u16::from_le_bytes(header[..2].try_into().unwrap());
        let rate = u32::from_le_bytes(header[2..6].try_into().unwrap());
        let len = u32::from_le_bytes(header[6..].try_into().unwrap()) as usize;
        if !(1..=2).contains(&channels)
            || !(8000..=192000).contains(&rate)
            || len == 0
            || len % (2 * channels as usize) != 0
        {
            return Err(invalid());
        }
        let (pcm, rest) = bytes.split_at_checked(len).ok_or_else(invalid)?;
        bytes = rest;
        let samples = pcm
            .chunks_exact(2)
            .map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.)
            .collect::<Vec<_>>();
        clips.push(Clip(SamplesBuffer::new(
            channels.try_into().unwrap(),
            rate.try_into().unwrap(),
            samples,
        )));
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
    let script = project.join("import_fx.py");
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
    app.add_audio_source::<Clip>()
        .insert_resource(imported)
        .add_systems(Startup, prepare)
        .add_systems(
            PostUpdate,
            (update_smoke, play)
                .chain()
                .after(MovementEvents)
                .before(TransformSystems::Propagate),
        );
    Ok(())
}

#[derive(Resource)]
struct Bank {
    clips: [Handle<Clip>; 9],
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

fn prepare(
    mut commands: Commands,
    src: Res<Imported>,
    mut audio: ResMut<Assets<Clip>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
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
        material: materials.add(Color::WHITE),
    });
    commands.remove_resource::<Imported>();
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

fn once(commands: &mut Commands, clip: &Handle<Clip>, volume: f32, speed: f32) {
    commands.spawn((
        AudioPlayer(clip.clone()),
        PlaybackSettings::DESPAWN
            .with_volume(Volume::Linear(volume))
            .with_speed(speed),
    ));
}

fn play(
    mut commands: Commands,
    bank: Res<Bank>,
    mut steps: MessageReader<Footstep>,
    mut jumps: MessageReader<Jumped>,
    mut lands: MessageReader<Landed>,
    mut slides: MessageReader<SlideStarted>,
    players: Query<(Entity, &Position, &FpsController)>,
    grass: Query<(), With<Grass>>,
    mut loops: Query<(Entity, &Sliding, Option<&mut AudioSink>)>,
) {
    for step in steps.read() {
        burst(&mut commands, &bank, step.position);
        let on_grass = players
            .get(step.entity)
            .ok()
            .and_then(|(_, _, c)| c.ground_entity)
            .is_some_and(|ground| grass.contains(ground));
        once(
            &mut commands,
            &bank.clips[fastrand::usize(if on_grass { 4..6 } else { 0..4 })],
            0.5,
            range(0.8, 1.1),
        );
    }
    for jump in jumps.read() {
        if let Ok((_, pos, _)) = players.get(jump.entity) {
            burst(&mut commands, &bank, pos.0);
        }
    }
    for land in lands.read() {
        if land.damage.is_some() {
            once(&mut commands, &bank.clips[8], 0.65, range(0.9, 1.1));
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
            sink.set_volume(Volume::Linear(volume));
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

// Cubic Hermite keys from PlayerStep's size-over-lifetime module.
fn size_at(t: f32) -> f32 {
    let keys = [
        (0., 0.012195587, 0.),
        (0.08258593, 1., 1.6155894),
        (0.21794909, 0.98170733, -2.903211),
        (1., 0., 0.),
    ];
    for pair in keys.windows(2) {
        let [(a, v, m), (b, w, n)] = [pair[0], pair[1]];
        if t <= b {
            let x = (t - a) / (b - a);
            return v
                + (w - v) * x * x * (3. - 2. * x)
                + (b - a) * x * (1. - x) * (m * (1. - x) - n * x);
        }
    }
    0.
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
        app.init_resource::<Assets<Clip>>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .insert_resource(src)
            .insert_resource(Time::<()>::default())
            .add_message::<Footstep>()
            .add_message::<Landed>()
            .add_message::<Jumped>()
            .add_message::<SlideStarted>()
            .add_systems(Startup, prepare)
            .add_systems(Update, (update_smoke, play).chain());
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
            .query::<&AudioPlayer<Clip>>()
            .iter(w)
            .map(|s| s.0.clone())
            .collect::<Vec<_>>();
        assert_eq!(sounds.len(), 4);
        let clips = &w.resource::<Bank>().clips;
        assert!(sounds.iter().any(|s| clips[4..6].contains(s)));
        assert!(clips[6..].iter().all(|s| sounds.contains(s)));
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
