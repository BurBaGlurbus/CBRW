//! `--light-preview` draws plates of many materials in a hidden window and compares them with
//! [`formula`](super::formula): only a graphics card can run a shader. It fails if a colour is
//! wrong by more than two of 255 steps.

use super::{
    Fog, HandMaterial, Lamp, LitMaterial, Mix, Shine, ambient, finish,
    formula::{Arriving, Ways, fades, shown, to_light, to_written},
    in_hand, lit, sun,
};
use bevy::{
    app::PluginGroupBuilder,
    asset::RenderAssetUsages,
    camera::visibility::NoFrustumCulling,
    core_pipeline::tonemapping::Tonemapping,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::VertexAttributeValues,
    prelude::*,
    render::{
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};
use std::f32::consts::FRAC_PI_6;

const TOLERANCE: f32 = 2.0 / 255.0;
/// Seconds between two pictures, and until the shaders have to be ready.
const PAUSE: f32 = 1.0;
const PATIENCE: f32 = 60.0;
const PICTURE: &str = "target/light.png";

const COLUMNS: usize = 8;
/// Metres to the plates and between their middles.
const DEPTH: f32 = 10.0;
const GAP: f32 = 1.3;
/// Half the width of a plate.
const HALF: f32 = 0.45;
/// The hand's own camera sees as much, so that a plate in the hand is where it seems to be.
const FIELD_OF_VIEW: f32 = 2.0 * FRAC_PI_6;

const AMBIENT_COLOR: Vec3 = Vec3::new(0.6, 0.5, 0.7);
const SUN_COLOR: Vec3 = Vec3::new(1.0, 0.957, 0.839);
const SUN_INTENSITY: f32 = 0.5;
const SHADOW: f32 = 0.635;
const TO_SUN: Vec3 = Vec3::new(0.35, 0.55, 1.0);
const FOG: Fog = Fog {
    color: Vec3::new(0.3, 0.6, 0.9),
    density: 0.03,
};
const LAMP: Lamp = Lamp {
    color: Vec3::new(0.5, 0.3, 0.1),
    range: 6.0,
    degrees: None,
};
const LAMP_PLACE: Vec3 = Vec3::new(-3.0, -1.0, -8.0);
/// This one only reaches the plates at the right, and looks straight ahead.
const SPOT: Lamp = Lamp {
    color: Vec3::new(0.1, 0.4, 0.2),
    range: 20.0,
    degrees: Some(70.0),
};
const SPOT_PLACE: Vec3 = Vec3::new(4.0, 0.0, -5.0);

/// A plate, and what it should look like.
#[derive(Clone)]
struct Plate {
    name: &'static str,
    material: LitMaterial,
    /// The same without textures, for the formula.
    plain: LitMaterial,
    /// Where it looks. All others look at the camera's height straight ahead.
    turn: Quat,
    /// How far its relief leans to the right and upwards.
    lean: Vec2,
    /// How many times farther away it is, and larger.
    away: f32,
    is_shaded: bool,
    /// The grey behind it, for what lets light through.
    behind: Option<f32>,
    is_in_hand: bool,
    /// The colour of its corners.
    corners: Option<Vec4>,
}

impl Plate {
    fn new(name: &'static str, material: LitMaterial) -> Self {
        Self {
            name,
            plain: material.clone(),
            material,
            turn: Quat::IDENTITY,
            lean: Vec2::ZERO,
            away: 1.0,
            is_shaded: false,
            behind: None,
            is_in_hand: false,
            corners: None,
        }
    }

    /// The colour in its middle. What is behind it shines through as [`finish`] lets it.
    fn expected(&self, place: Vec3) -> Vec3 {
        let normal = self.turn * Vec3::Z;
        let leaning = self.turn * self.lean.extend((1.0 - self.lean.length_squared()).sqrt());
        let from = |lamp: Lamp, at: Vec3| {
            let way = at - place;
            let facing = normal.dot(way.normalize()).max(0.0);
            let aside = way.angle_between(Vec3::Z).to_degrees();
            lamp.color * facing * fades(way.length(), lamp.range) * lamp.reaches(aside)
        };
        let arriving = Arriving {
            ambient: AMBIENT_COLOR,
            lamps: from(LAMP, LAMP_PLACE) + from(SPOT, SPOT_PLACE),
            sun: SUN_COLOR * SUN_INTENSITY * if self.is_shaded { 1.0 - SHADOW } else { 1.0 },
        };
        let ways = Ways {
            normal: leaning,
            to_sun: TO_SUN.normalize(),
            to_eye: -place.normalize(),
        };
        let mut plain = self.plain.clone();
        if let Some(corners) = self.corners {
            let own = plain.base.base_color.to_srgba().to_vec4();
            let [red, green, blue, alpha] = (own * corners).to_array();
            plain.base.base_color = Color::srgba(red, green, blue, alpha);
        }
        let light = finish(shown(&plain, &arriving, &ways, Some((FOG, -place.z))));
        let behind = to_light(Vec3::splat(self.behind.unwrap_or(0.0)));
        to_written(light.truncate() + behind * (1.0 - light.w)).min(Vec3::ONE)
    }
}

/// The plates with their middles.
#[derive(Resource)]
struct Plates(Vec<(Plate, Vec3)>);

fn surface(color: Vec3, gloss: f32, metallic: f32) -> LitMaterial {
    lit(StandardMaterial {
        base_color: Color::srgb_from_array(color.to_array()),
        perceptual_roughness: 1.0 - gloss,
        metallic,
        ..default()
    })
}

fn translucent(shade: f32, opacity: f32, gloss: f32, mix: Mix) -> LitMaterial {
    let mut material = surface(Vec3::splat(shade), gloss, 0.0);
    material.base.base_color.set_alpha(opacity);
    material.base.alpha_mode = AlphaMode::Premultiplied;
    material.base.cull_mode = None;
    material.extension.mix = mix;
    material
}

/// A texture that repeats, from the lowest line upwards.
fn texture(pixels: &[[u8; 4]], format: TextureFormat) -> Image {
    let size = Extent3d {
        width: pixels.len() as u32,
        height: 1,
        depth_or_array_layers: 1,
    };
    let channels = format.block_copy_size(None).unwrap_or(4) as usize;
    let pixels = pixels.iter().flat_map(|pixel| &pixel[..channels]);
    let pixels = pixels.copied().collect();
    let usage = RenderAssetUsages::default();
    let mut image = Image::new(size, TextureDimension::D2, pixels, format, usage);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

fn plates(images: &mut Assets<Image>) -> Vec<Plate> {
    let white = surface(Vec3::ONE, 0.0, 0.0);
    let grey = surface(Vec3::splat(0.5), 0.5, 0.0);
    let smooth = surface(Vec3::new(0.8, 0.2, 0.1), 0.9, 0.0);
    let gold = surface(Vec3::new(0.8, 0.6, 0.2), 0.6, 1.0);
    let to_half = (TO_SUN.normalize() + Vec3::Z).normalize();
    let to_the_spot = Quat::from_rotation_arc(Vec3::Z, to_half);
    let aside = Quat::from_euler(EulerRot::YXZ, -0.9, 0.5, 0.0);

    let mut plates = Vec::new();
    for (name, material) in [
        ("white", &white),
        ("grey", &grey),
        ("smooth", &smooth),
        ("gold", &gold),
    ] {
        let plain = Plate::new(name, material.clone());
        plates.push(plain.clone());
        plates.push(Plate {
            is_shaded: true,
            ..plain.clone()
        });
        plates.push(Plate {
            turn: to_the_spot,
            ..plain.clone()
        });
        plates.push(Plate {
            turn: aside,
            away: 4.0,
            ..plain
        });
    }

    let mut with = |name, change: &dyn Fn(&mut LitMaterial)| {
        let mut material = grey.clone();
        change(&mut material);
        plates.push(Plate {
            turn: to_the_spot,
            ..Plate::new(name, material)
        });
    };
    with("dull", &|material| material.extension.is_dull = true);
    with("glowing", &|material| {
        material.base.emissive = LinearRgba::rgb(0.1, 0.2, 0.3);
    });
    with("specular", &|material| {
        material.extension.specular = Some(Vec3::new(0.1, 0.2, 0.3));
    });
    with("half metal", &|material| material.base.metallic = 0.5);

    for (name, mix, behind) in [
        ("glass over black", Mix::Glass, 0.0),
        ("glass over white", Mix::Glass, 1.0),
        ("blend over black", Mix::Blend, 0.0),
        ("blend over white", Mix::Blend, 1.0),
    ] {
        plates.push(Plate {
            behind: Some(behind),
            ..Plate::new(name, translucent(0.4, 0.5, 0.8, mix))
        });
    }
    for (name, mix, behind) in [
        ("sprite over black", Mix::Blend, 0.0),
        ("sprite over white", Mix::Blend, 1.0),
        ("veil over white", Mix::Veil, 1.0),
        ("light over black", Mix::Add, 0.0),
    ] {
        let mut material = translucent(0.8, 0.5, 0.0, mix);
        material.base.unlit = true;
        plates.push(Plate {
            behind: Some(behind),
            corners: Some(Vec4::new(0.5, 0.5, 0.5, 0.8)),
            ..Plate::new(name, material)
        });
    }

    plates.push(Plate {
        is_in_hand: true,
        ..Plate::new("in the hand", grey.clone())
    });
    let mut add = |pixels: &[[u8; 4]], format| Some(images.add(texture(pixels, format)));
    let mut painted = Plate::new("painted", white.clone());
    painted.material.base.base_color_texture =
        add(&[[51, 102, 204, 255]], TextureFormat::Rgba8Unorm);
    painted.plain.base.base_color = Color::srgb_u8(51, 102, 204);
    plates.push(painted);

    let mut leaning = Plate::new("leaning", grey.clone());
    // 0.6 to the right and 0.2 downwards, and half of that because of its strength.
    leaning.material.base.normal_map_texture = add(&[[204, 102, 0, 0]], TextureFormat::Rg8Unorm);
    leaning.material.extension.relief = 0.5;
    leaning.lean = Vec2::new(0.3, -0.1);
    plates.push(leaning.clone());
    plates.push(Plate {
        turn: aside,
        ..leaning
    });

    let mut shining = Plate::new("shining", grey.clone());
    shining.material.base.metallic_roughness_texture =
        add(&[[153, 0, 0, 204]], TextureFormat::Rgba8Unorm);
    shining.material.base.perceptual_roughness = 0.25;
    shining.plain.base.metallic = 0.6;
    shining.plain.base.perceptual_roughness = 1.0 - 0.75 * 0.8;
    plates.push(shining);

    // Without a sun nobody could tell how much of the ambient light is missing.
    let mut hollow = Plate::new("hollow", white.clone());
    hollow.material.base.occlusion_texture = add(&[[51; 4]], TextureFormat::R8Unorm);
    hollow.material.extension.occlusion = 0.5;
    hollow.plain.base.base_color = Color::srgb(0.6, 0.6, 0.6);
    hollow.turn = Quat::from_rotation_y(-2.0);
    hollow.material.base.cull_mode = None;
    plates.push(hollow);

    // From aside, what is deep in the surface seems to be somewhere else.
    let mut deep = Plate::new("deep", white.clone());
    let ramp: Vec<_> = (0..=255_u8).map(|place| ramp_at(place.into())).collect();
    let ramp: Vec<_> = ramp.iter().map(|shade| [*shade as u8; 4]).collect();
    deep.material.base.base_color_texture = add(&ramp, TextureFormat::Rgba8Unorm);
    deep.material.base.depth_map = add(&[[255; 4]], TextureFormat::R8Unorm);
    deep.material.extension.height = 0.2;
    deep.turn = Quat::from_rotation_y(0.7);
    plates.push(deep);
    plates
}

fn build(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<LitMaterial>>,
    mut in_hands: ResMut<Assets<HandMaterial>>,
) {
    commands.spawn((
        Camera3d::default(),
        Tonemapping::Linear,
        Projection::from(PerspectiveProjection {
            fov: FIELD_OF_VIEW,
            ..default()
        }),
        Msaa::Off,
        DistanceFog::default(),
    ));
    commands.spawn((
        sun(SUN_COLOR, SUN_INTENSITY, SHADOW),
        Transform::default().looking_to(-TO_SUN, Vec3::Y),
    ));
    commands.insert_resource(ambient(AMBIENT_COLOR));
    commands.insert_resource(ClearColor(Color::BLACK));
    commands.spawn(FOG);
    commands.spawn((LAMP, Transform::from_translation(LAMP_PLACE)));
    commands.spawn((SPOT, Transform::from_translation(SPOT_PLACE)));

    // The corners of the four squares of a plate meet in its middle, so that nothing between them
    // is guessed there.
    let plate = Plane3d::new(Vec3::Z, Vec2::splat(HALF)).mesh();
    let mut plate = plate.subdivisions(1).build();
    if let Some(VertexAttributeValues::Float32x2(places)) =
        plate.attribute_mut(Mesh::ATTRIBUTE_UV_0)
    {
        // Unity's textures begin at the bottom, and so do those that are imported from it.
        places
            .iter_mut()
            .for_each(|place| place[1] = 1.0 - place[1]);
    }
    let plate = plate.with_generated_tangents().unwrap_or_else(|_| {
        // All of them have normals and places in a texture.
        unreachable!("a plate has no tangents")
    });
    let wall = meshes.add(Plane3d::new(Vec3::Z, Vec2::splat(HALF * 1.3)));
    let nothing = LitMaterial {
        base: StandardMaterial {
            unlit: true,
            base_color: Color::BLACK,
            alpha_mode: AlphaMode::Premultiplied,
            cull_mode: None,
            ..default()
        },
        extension: Shine {
            mix: Mix::Add,
            ..default()
        },
    };
    let nothing = materials.add(nothing);

    let mut placed = Vec::new();
    for (number, mut plate_of) in plates(&mut images).into_iter().enumerate() {
        let (column, row) = (number % COLUMNS, number / COLUMNS);
        let right = (column as f32 - (COLUMNS - 1) as f32 / 2.0) * GAP;
        let place = Vec3::new(right, (3.0 - row as f32) * GAP - 0.5 * GAP, -DEPTH) * plate_of.away;
        let transform = Transform::from_translation(place)
            .with_rotation(plate_of.turn)
            .with_scale(Vec3::splat(plate_of.away));
        if plate_of.name == "deep" {
            plate_of.plain.base.base_color = seen_in(&plate_of, place);
        }
        let mut mesh = plate.clone();
        if let Some(color) = plate_of.corners {
            let corners = vec![color.to_array(); mesh.count_vertices()];
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, corners);
        }
        let mut entity = commands.spawn((Mesh3d(meshes.add(mesh)), transform, NoFrustumCulling));
        if plate_of.is_in_hand {
            entity.insert(MeshMaterial3d(in_hands.add(in_hand(&plate_of.material))));
        } else {
            entity.insert(MeshMaterial3d(materials.add(plate_of.material.clone())));
        }
        if let Some(grey) = plate_of.behind {
            let mut material = surface(Vec3::splat(grey), 0.0, 0.0);
            material.base.unlit = true;
            commands.spawn((
                Mesh3d(wall.clone()),
                MeshMaterial3d(materials.add(material)),
                Transform::from_translation(place * 1.02),
            ));
        }
        if plate_of.is_shaded {
            // Nobody sees what adds nothing, but the sun does.
            let place = Transform::from_translation(place + TO_SUN.normalize());
            commands.spawn((Mesh3d(wall.clone()), MeshMaterial3d(nothing.clone()), place));
        }
        placed.push((plate_of, place));
    }
    commands.insert_resource(Plates(placed));
}

/// What one sees of a grey ramp that runs over a plate and lies deep in it. `ParallaxOffset1Step`
/// of Unity's shaders moves the texture by half of its depth, and along the look.
fn seen_in(plate: &Plate, place: Vec3) -> Color {
    let look = plate.turn.inverse() * -place.normalize();
    let moved = 0.5 * plate.material.extension.height * look.x / (look.z + 0.42);
    let shade = ramp_at((0.5 + moved) * 256.0 - 0.5) / 255.0;
    Color::srgb(shade, shade, shade)
}

/// So flat that a pixel more or less does not matter.
fn ramp_at(texel: f32) -> f32 {
    100.0 + 0.4 * texel
}

fn take_picture(mut commands: Commands, time: Res<Time>, mut left: Local<f32>) {
    *left += time.delta_secs();
    if *left > PAUSE {
        *left = 0.0;
        commands
            .spawn(Screenshot::primary_window())
            .observe(compare);
    }
}

fn compare(
    picture: On<ScreenshotCaptured>,
    plates: Res<Plates>,
    time: Res<Time>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok((camera, eye)) = cameras.single() else {
        return;
    };
    let mut worst = 0.0_f32;
    let mut lines = Vec::new();
    for (plate, place) in &plates.0 {
        let expected = plate.expected(*place);
        let found = camera
            .world_to_viewport(eye, *place)
            .ok()
            .and_then(|at| mean_around(&picture.image, at));
        let error = found.map_or(1.0, |found| (found - expected).abs().max_element());
        worst = worst.max(error);
        let steps = |color: Vec3| color.to_array().map(|part| (part * 255.0).round() as i32);
        lines.push(format!(
            "{:5.1} {:20} {:?} expected, {:?} found",
            error * 255.0,
            plate.name,
            steps(expected),
            found.map(steps),
        ));
    }
    let is_right = worst <= TOLERANCE;
    if !is_right && time.elapsed_secs() < PATIENCE {
        return;
    }
    println!("{}", lines.join("\n"));
    println!("The largest error is {:.1} of 255.", worst * 255.0);
    save_to_disk(PICTURE)(picture);
    exit.write(match is_right {
        true => AppExit::Success,
        false => AppExit::error(),
    });
}

/// The mean of a few pixels, because the last step of the picture adds a little noise.
fn mean_around(image: &Image, at: Vec2) -> Option<Vec3> {
    let mut sum = Vec3::ZERO;
    for x in -2..=2 {
        for y in -2..=2 {
            let at = at.floor().as_ivec2() + IVec2::new(x, y);
            let color = image.get_color_at(at.x as u32, at.y as u32).ok()?;
            sum += color.to_srgba().to_vec3();
        }
    }
    Some(sum / 25.0)
}

pub fn is_wanted() -> bool {
    std::env::args_os().any(|arg| arg == "--light-preview")
}

/// Nothing of the game is there but its light.
pub fn run(plugins: PluginGroupBuilder) -> AppExit {
    let mut app = App::new();
    app.add_plugins(plugins)
        .insert_resource(bevy::winit::WinitSettings::continuous());
    super::install(&mut app);
    app.add_systems(Startup, build)
        .add_systems(Update, take_picture)
        .run()
}
