//! `--light-preview` draws plates of many materials in a hidden window and compares them with
//! [`formula`](super::formula): only a graphics card can run a shader. It fails if a colour is
//! wrong by more than two of 255 steps.

use super::{
    Fog, HandMaterial, Lamp, LitMaterial, Mix, ambient, ambient_in_haze,
    formula::{Arriving, Ways, fades, gloss, shown},
    in_hand, lit, sun,
};
use crate::{
    map::{
        shield::{self, ShieldMaterial},
        water::{self, Liquid, WaterMaterial},
    },
    shadow,
};
use bevy::{
    app::PluginGroupBuilder,
    asset::RenderAssetUsages,
    camera::{
        Hdr, RenderTarget,
        visibility::{NoFrustumCulling, RenderLayers},
    },
    core_pipeline::tonemapping::{DebandDither, Tonemapping},
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    light::Cascades,
    mesh::VertexAttributeValues,
    prelude::*,
    render::{
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
};
use fps_controller::settings::GameSettings;
use std::f32::consts::{FRAC_PI_6, PI};

const TOLERANCE: f32 = 2.0 / 255.0;
/// Seconds between two pictures, and until the shaders have to be ready.
const PAUSE: f32 = 1.0;
const PATIENCE: f32 = 60.0;
const PICTURE: &str = "target/light.png";
const SIZE: UVec2 = UVec2::new(1920, 1080);

const COLUMNS: usize = 8;
const ROWS: usize = 6;
/// Metres to the plates and between their middles.
const DEPTH: f32 = 10.0;
const GAP: f32 = 1.3;
/// Half the width of a plate, and of a wall that hides it.
const HALF: f32 = 0.45;
const WALL: f32 = 0.6;
/// What shines through a plate is so many times as far away.
const BEHIND: f32 = 1.02;
/// Half the width of a square on a plate, in pixels, and all of it.
const EVEN: i32 = 24;
const LINE: usize = 2 * EVEN as usize + 1;
/// The hand's own camera sees as much, so that a plate in the hand is where it seems to be.
const FIELD_OF_VIEW: f32 = 2.0 * FRAC_PI_6;

const AMBIENT_COLOR: Vec3 = Vec3::new(0.6, 0.5, 0.7);
const SUN_COLOR: Vec3 = Vec3::new(1.0, 0.957, 0.839);
const SUN_INTENSITY: f32 = 0.5;
const SHADOW: f32 = 0.635;
const TO_SUN: Vec3 = Vec3::new(0.35, 0.55, 1.0);
const FOG: Fog = Fog {
    color: Vec3::new(0.3, 0.6, 0.9),
    density: 0.012,
};
/// Two lamps and their places.
const LAMPS: [(Lamp, Vec3); 2] = [
    (
        Lamp {
            color: Vec3::new(0.5, 0.3, 0.1),
            range: 6.0,
        },
        Vec3::new(-3.0, -1.0, -8.0),
    ),
    (
        Lamp {
            color: Vec3::new(0.1, 0.4, 0.2),
            range: 20.0,
        },
        Vec3::new(4.0, 0.0, -5.0),
    ),
];

/// What only the sun sees.
const SHADE_LAYER: usize = 1;
/// The filter of soft shadows looks so many texels to each side.
const SOFTNESS: f32 = 3.5;

/// What the player sees of the wall of light that throws a shadow. It is in the middle of a step.
const LIGHT_OPACITY: f32 = 0.3;

/// What stands between a plate and the sun.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shade {
    Nothing,
    Wall,
    /// A wall that hides the right half of the plate.
    HalfWall,
    /// A pane that lets half of what it does not reflect through.
    Pane,
    /// A wall of light.
    Light,
}

impl Shade {
    /// How much of the sun stays away from the middle of a plate.
    fn at(self, place: Vec3) -> f32 {
        let share = match self {
            Self::Nothing => 0.0,
            Self::Wall => 1.0,
            Self::HalfWall => 0.5,
            // The opacity of the pane is 0.61, so it has the tenth of 16 steps.
            Self::Pane => 10.0 / 16.0,
            // That of a wall of light is `LIGHT_OPACITY`.
            Self::Light => 4.0 / 16.0,
        };
        share * (1.0 - fading(place))
    }
}

/// Shadows get lighter on the last fifth of the way to the end of the sphere that all of them are
/// in.
fn fading(place: Vec3) -> f32 {
    let reach = GameSettings::default().shadow_max_distance();
    let middle = 0.4 * (1.0 - FIELD_OF_VIEW / PI) * reach;
    let away = place.distance(Vec3::NEG_Z * middle);
    ((away - (reach - middle)) / (0.2 * reach) + 1.0).clamp(0.0, 1.0)
}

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
    /// How much of its surroundings its occlusion leaves.
    open: f32,
    /// How many times farther away it is, and larger.
    away: f32,
    shade: Shade,
    /// Its colour is the same everywhere, and it is large enough for a square of [`EVEN`].
    is_even: bool,
    /// The grey behind it, for what lets light through.
    behind: Option<f32>,
    is_in_hand: bool,
    /// The colour of its corners.
    corners: Option<Vec4>,
    other: Option<Other>,
}

/// What a plate can be made of instead.
#[derive(Clone)]
enum Other {
    /// Water with foam of this colour everywhere.
    Water(WaterMaterial, Vec3),
    Light(ShieldMaterial),
}

impl Other {
    /// Its colour as it is written, and its opacity.
    fn shown(&self, plate: &Plate, place: Vec3) -> Vec4 {
        match self {
            Self::Water(WaterMaterial { liquid, .. }, foam) => {
                let depth = plate.behind.map_or(1e5, |_| -place.z * (BEHIND - 1.0));
                let below = Vec3::splat(plate.behind.unwrap_or(0.0));
                let water = liquid.shown(below, depth, place.length(), *foam);
                FOG.color.lerp(water, FOG.leaves(-place.z)).extend(1.0)
            }
            Self::Light(ShieldMaterial { color, rim, .. }) => {
                let ways = Ways {
                    normal: plate.turn * Vec3::Z,
                    to_sun: TO_SUN.normalize(),
                    to_eye: -place.normalize(),
                };
                let aside = 1.0 - ways.normal.dot(ways.to_eye);
                let opacity = aside * aside;
                let gloss = SUN_COLOR * SUN_INTENSITY * gloss(&ways);
                let color = color.truncate() + rim.truncate() * opacity + gloss;
                (color * opacity).extend(opacity)
            }
        }
    }
}

impl Plate {
    fn new(name: &'static str, material: LitMaterial) -> Self {
        Self {
            name,
            plain: material.clone(),
            material,
            turn: Quat::IDENTITY,
            lean: Vec2::ZERO,
            open: 1.0,
            away: 1.0,
            shade: Shade::Nothing,
            is_even: false,
            behind: None,
            is_in_hand: false,
            corners: None,
            other: None,
        }
    }

    /// The colour in its middle. `shade` is how much of the sun does not arrive.
    fn expected(&self, place: Vec3, shade: f32, is_hazy: bool) -> Vec3 {
        if let Some(other) = &self.other {
            return self.over_what_is_behind(other.shown(self, place));
        }
        let normal = self.turn * Vec3::Z;
        let leaning = self.turn * self.lean.extend((1.0 - self.lean.length_squared()).sqrt());
        let lamps = LAMPS.map(|(lamp, at)| {
            let way = at - place;
            let facing = normal.dot(way.normalize()).max(0.0);
            lamp.color * facing * fades(way.length(), lamp.range)
        });
        let arriving = Arriving {
            ambient: AMBIENT_COLOR,
            lamps: lamps.into_iter().sum(),
            sun: SUN_COLOR * SUN_INTENSITY * (1.0 - SHADOW * shade),
            haze: if is_hazy { self.open } else { 0.0 },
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
        self.over_what_is_behind(shown(&plain, &arriving, &ways, Some((FOG, -place.z))))
    }

    fn over_what_is_behind(&self, written: Vec4) -> Vec3 {
        let behind = Vec3::splat(self.behind.unwrap_or(0.0));
        (written.truncate() + behind * (1.0 - written.w)).min(Vec3::ONE)
    }
}

/// The plates with their middles. First they stand in a map, and then in the main menu.
#[derive(Resource)]
struct Plates {
    placed: Vec<(Plate, Vec3)>,
    is_hazy: bool,
}

/// What the camera sees. It holds colours as they are written, and a window would show them as if
/// they were light.
#[derive(Resource)]
struct Seen(Handle<Image>);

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
        let plain = Plate {
            is_even: name == "white",
            ..Plate::new(name, material.clone())
        };
        plates.push(plain.clone());
        plates.push(Plate {
            shade: Shade::Wall,
            ..plain.clone()
        });
        plates.push(Plate {
            turn: to_the_spot,
            ..plain.clone()
        });
        plates.push(Plate {
            turn: aside,
            away: 4.0,
            is_even: false,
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
    hollow.open = 0.6;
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

    let shaded = |name, shade, away| Plate {
        shade,
        away,
        ..Plate::new(name, white.clone())
    };
    plates.push(shaded("below a pane", Shade::Pane, 1.0));
    plates.push(shaded("below a wall of light", Shade::Light, 1.0));
    plates.push(shaded("below an edge", Shade::HalfWall, 1.0));
    // Most of the way to where the shadows end.
    plates.push(shaded("far away", Shade::Wall, 7.0));
    // The sun hardly touches it. It would have stripes if it stood in its own shadow.
    plates.push(Plate {
        turn: Quat::from_rotation_y(-1.1),
        is_even: true,
        ..Plate::new("steep", white.clone())
    });

    let foam = add(&[[102, 51, 0, 255]], TextureFormat::Rgba8Unorm);
    for (name, behind, edge_depth) in [
        ("water", Some(0.5), 0.05),
        ("edge of water", Some(0.5), 1.0),
        ("deep water", None, 1.0),
    ] {
        let material = WaterMaterial::new(liquid(edge_depth), foam.clone());
        plates.push(Plate {
            behind,
            other: Some(Other::Water(material, Vec3::new(0.4, 0.2, 0.0))),
            ..Plate::new(name, white.clone())
        });
    }
    plates.push(Plate {
        turn: aside,
        behind: Some(1.0),
        other: Some(Other::Light(wall_of_light())),
        ..Plate::new("wall of light", white)
    });
    plates
}

fn wall_of_light() -> ShieldMaterial {
    let [color, rim] = [Vec4::new(0.2, 0.5, 0.1, 1.0), Vec4::new(1.2, 0.4, 0.6, 1.0)];
    ShieldMaterial::new(color, rim, None)
}

/// Water without waves, which would move the plate.
fn liquid(edge_depth: f32) -> Liquid {
    Liquid {
        deep: Vec3::new(0.1, 0.2, 0.6),
        depth_density: 3.0,
        far: Vec3::new(0.6, 0.1, 0.1),
        distance_density: 0.02,
        shallow: Vec3::new(0.2, 0.9, 1.4),
        foam: 0.5,
        edge: Vec3::new(0.3, 0.2, 0.1),
        edge_depth,
        waves: [Vec4::ZERO; 2],
        foam_size: 5.0,
        foam_speed: 0.02,
        foam_shift: 0.32,
    }
}

fn build(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<LitMaterial>>,
    mut in_hands: ResMut<Assets<HandMaterial>>,
    mut waters: ResMut<Assets<WaterMaterial>>,
    mut lights: ResMut<Assets<ShieldMaterial>>,
) {
    let seen = Image::new_target_texture(SIZE.x, SIZE.y, TextureFormat::Rgba16Float, None);
    let seen = images.add(seen);
    commands.insert_resource(Seen(seen.clone()));
    commands.spawn((
        Camera3d::default(),
        RenderTarget::Image(seen.into()),
        Hdr,
        Tonemapping::None,
        DebandDither::Disabled,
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
        RenderLayers::from_layers(&[0, SHADE_LAYER]),
    ));
    commands.insert_resource(ambient(AMBIENT_COLOR));
    commands.insert_resource(ClearColor(Color::BLACK));
    commands.spawn(FOG);
    commands.spawn_batch(LAMPS.map(|(lamp, place)| (lamp, Transform::from_translation(place))));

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
    let wall = meshes.add(Plane3d::new(Vec3::Z, Vec2::splat(WALL)));
    let solid = materials.add(surface(Vec3::ONE, 0.0, 0.0));
    let pane = materials.add(translucent(1.0, 0.5, 0.0, Mix::Glass));
    let light = lights.add(wall_of_light());

    let mut placed = Vec::new();
    for (number, mut plate_of) in plates(&mut images).into_iter().enumerate() {
        let (column, row) = (number % COLUMNS, number / COLUMNS);
        let right = (column as f32 - (COLUMNS - 1) as f32 / 2.0) * GAP;
        let up = ((ROWS - 1) as f32 / 2.0 - row as f32) * GAP;
        let place = Vec3::new(right, up, -DEPTH) * plate_of.away;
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
        match &plate_of.other {
            Some(Other::Water(water, _)) => {
                entity.insert(MeshMaterial3d(waters.add(water.clone())));
            }
            Some(Other::Light(light)) => {
                entity.insert(MeshMaterial3d(lights.add(light.clone())));
            }
            None if plate_of.is_in_hand => {
                entity.insert(MeshMaterial3d(in_hands.add(in_hand(&plate_of.material))));
            }
            None => {
                entity.insert(MeshMaterial3d(materials.add(plate_of.material.clone())));
            }
        }
        if let Some(grey) = plate_of.behind {
            let mut material = surface(Vec3::splat(grey), 0.0, 0.0);
            material.base.unlit = true;
            commands.spawn((
                Mesh3d(wall.clone()),
                MeshMaterial3d(materials.add(material)),
                Transform::from_translation(place * BEHIND),
            ));
        }
        if plate_of.shade != Shade::Nothing {
            let aside = match plate_of.shade {
                Shade::HalfWall => Vec3::X * WALL,
                _ => Vec3::ZERO,
            };
            let above = place + (TO_SUN.normalize() + aside) * plate_of.away;
            let turn = match plate_of.shade {
                Shade::Light => Quat::from_rotation_arc(Vec3::Z, seen_from_aside(above)),
                _ => Quat::IDENTITY,
            };
            let mut shade = commands.spawn((
                Mesh3d(wall.clone()),
                Transform::from_translation(above)
                    .with_rotation(turn)
                    .with_scale(Vec3::splat(plate_of.away)),
                RenderLayers::layer(SHADE_LAYER),
            ));
            match plate_of.shade {
                Shade::Light => shade.insert(MeshMaterial3d(light.clone())),
                Shade::Pane => shade.insert(MeshMaterial3d(pane.clone())),
                _ => shade.insert(MeshMaterial3d(solid.clone())),
            };
        }
        placed.push((plate_of, place));
    }
    commands.insert_resource(Plates {
        placed,
        is_hazy: false,
    });
}

/// Where a wall of light at this place looks when the player sees [`LIGHT_OPACITY`] of it, and the
/// sun its front.
fn seen_from_aside(place: Vec3) -> Vec3 {
    let to_eye = -place.normalize();
    let facing = 1.0 - LIGHT_OPACITY.sqrt();
    to_eye * facing + TO_SUN.reject_from(to_eye).normalize() * (1.0 - facing * facing).sqrt()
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

fn take_picture(mut commands: Commands, seen: Res<Seen>, time: Res<Time>, mut left: Local<f32>) {
    *left += time.delta_secs();
    if *left > PAUSE {
        *left = 0.0;
        commands
            .spawn(Screenshot::image(seen.0.clone()))
            .observe(compare);
    }
}

fn compare(
    picture: On<ScreenshotCaptured>,
    mut plates: ResMut<Plates>,
    mut ambient: ResMut<GlobalAmbientLight>,
    time: Res<Time>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    suns: Query<(&GlobalTransform, &Cascades)>,
    mut exit: MessageWriter<AppExit>,
) {
    let (Ok((camera, eye)), Ok((sun, cascades))) = (cameras.single(), suns.single()) else {
        return;
    };
    let shadow_map = cascades
        .cascades
        .values()
        .next()
        .and_then(|all| all.first());
    let mut worst = 0.0_f32;
    let mut lines = Vec::new();
    let is_hazy = plates.is_hazy;
    for (plate, place) in &plates.placed {
        let expected = plate.expected(*place, plate.shade.at(*place), is_hazy);
        let middle = camera.world_to_viewport(eye, *place).ok();
        let seen = |half| middle.and_then(|at| pixels_around(&picture.image, at, half));
        let mean = |pixels: Vec<Vec3>| pixels.iter().sum::<Vec3>() / pixels.len() as f32;
        // The holes in a shadow leave a pattern behind.
        let half = match plate.shade {
            Shade::Pane | Shade::Light => 24,
            _ => 2,
        };
        let found = seen(half).map(mean);
        let mut error = found.map_or(1.0, |found| (found - expected).abs().max_element());
        if plate.is_even {
            error = error.max(seen(EVEN).map_or(1.0, |pixels| unevenness(&pixels)));
        }
        if plate.shade == Shade::HalfWall {
            let texel = shadow_map.map_or(1.0, |map| map.texel_size);
            let metre = camera.world_to_viewport(eye, *place + Vec3::X).ok();
            let pixels = metre
                .zip(middle)
                .map_or(1.0, |(end, start)| end.x - start.x);
            let texels = sun.right().x / texel / pixels;
            let ends = [0.0, 1.0].map(|shade| plate.expected(*place, shade, is_hazy));
            error = seen(EVEN).map_or(1.0, |pixels| edge_error(middle_line(&pixels), ends, texels));
        }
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
    let scene = if is_hazy { "the main menu" } else { "a map" };
    println!(
        "The largest error in {scene} is {:.1} of 255.",
        worst * 255.0
    );
    if is_right && !is_hazy {
        plates.is_hazy = true;
        *ambient = ambient_in_haze(AMBIENT_COLOR);
        return;
    }
    if let Err(error) = save(&picture.image) {
        warn!("{PICTURE} is missing: {error}");
    }
    exit.write(match is_right {
        true => AppExit::Success,
        false => AppExit::error(),
    });
}

/// The colour of a pixel as it is written.
fn written_at(image: &Image, at: UVec2) -> Option<Vec3> {
    let color = image.get_color_at(at.x, at.y).ok()?;
    // The numbers stay as they are.
    Some(color.to_linear().to_vec3().min(Vec3::ONE))
}

/// A square of pixels, line by line.
fn pixels_around(image: &Image, at: Vec2, half: i32) -> Option<Vec<Vec3>> {
    let middle = at.floor().as_ivec2();
    let square = (-half..=half).flat_map(|y| (-half..=half).map(move |x| IVec2::new(x, y)));
    let pixels = square.map(|way| written_at(image, (middle + way).as_uvec2()));
    pixels.collect()
}

fn save(image: &Image) -> Result {
    let places = (0..SIZE.y).flat_map(|y| (0..SIZE.x).map(move |x| UVec2::new(x, y)));
    let pixels = places.flat_map(|at| {
        let color = written_at(image, at).unwrap_or_default().extend(1.0);
        color.to_array().map(|part| (part * 255.0).round() as u8)
    });
    let picture = Image::new(
        Extent3d {
            width: SIZE.x,
            height: SIZE.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels.collect(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    picture.try_into_dynamic()?.save(PICTURE)?;
    Ok(())
}

/// How far neighbours of a square with the half width [`EVEN`] differ.
fn unevenness(pixels: &[Vec3]) -> f32 {
    let lines = pixels.chunks(LINE);
    let steps = lines.flat_map(|line| line.windows(2).map(|pair| (pair[1] - pair[0]).abs()));
    steps.fold(0.0, |most, step| most.max(step.max_element()))
}

fn middle_line(pixels: &[Vec3]) -> &[Vec3] {
    &pixels[EVEN as usize * LINE..][..LINE]
}

/// How wrong the colours across the edge of a soft shadow are. `ends` are the colours in the sun
/// and in the shadow, and `texels` is how many texels of the shadow map one pixel is wide. Where
/// exactly the edge is depends on where the texels lie.
fn edge_error(line: &[Vec3], [lit, shaded]: [Vec3; 2], texels: f32) -> f32 {
    let error = |shift: f32| {
        let wrong = line.iter().enumerate().map(|(number, found)| {
            let way = (number as f32 - EVEN as f32) * texels + shift;
            (lit.lerp(shaded, beside_edge(way)) - found)
                .abs()
                .max_element()
        });
        wrong.fold(0.0, f32::max)
    };
    let shifts = (-40..=40).map(|step| step as f32 / 20.0);
    shifts.map(error).fold(1.0, f32::min)
}

/// How dark it is so many texels inside of the edge of a shadow: the part of a tent over this
/// place that stands in the shadow.
fn beside_edge(texels: f32) -> f32 {
    let left = (SOFTNESS - texels.abs()).max(0.0) / SOFTNESS;
    let share = left * left / 2.0;
    if texels < 0.0 { share } else { 1.0 - share }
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
    shadow::install(&mut app);
    shield::install(&mut app);
    water::install(&mut app);
    app.insert_resource(GameSettings::default())
        .add_systems(Startup, build)
        .add_systems(Update, take_picture)
        .run()
}
