//! The shadows of the sun as Unity 2020.3 draws them for the original's settings.
//!
//! Bevy takes the pictures of the shadows, but [`cascade`] decides what is on them, `caster.wesl`
//! moves whatever is on them out of its own shadow, and `sun.wesl` looks at them. A material takes
//! part like this:
//!
//! - its pixels ask `sun_shadow(number of the light, place)` out of `CBRW::shadow::sun`,
//! - its `specialize` calls [`move_casters`].

mod cascade;

use bevy::{
    asset::{embedded_asset, uuid_handle},
    light::{
        CascadeShadowConfig, Cascades, DirectionalLightShadowMap, SimulationLightSystems,
        cascade::build_directional_light_cascades,
    },
    mesh::{MeshAttributeCompressionFlags, MeshVertexBufferLayoutRef},
    pbr::MeshPipelineKey,
    prelude::*,
    render::render_resource::{RenderPipelineDescriptor, SpecializedMeshPipelineError},
    window::PrimaryWindow,
};
use cascade::{Lens, Sight, Sun};
use fps_controller::settings::{GameSettings, NoDynamicShadow};
use std::f32::consts::SQRT_2;

/// `m_Shadows` of every light in the game: whatever casts a shadow is pushed this many metres away
/// from the light (`m_Bias`), and made smaller by this many texels where it stands across the
/// light (`m_NormalBias`).
const PUSH: f32 = 0.05;
const INSET: f32 = 0.4;
/// Soft shadows need more of the second (`0x5AA650`), because their filter looks farther.
const SOFT_INSET: f32 = 3.65;

/// `QualitySettings.shadows`
const NO_SHADOWS: usize = 0;
const SOFT_SHADOWS: usize = 2;

/// Marks a sun whose shadows have sharp edges (`LightShadows.Hard`).
#[derive(Component)]
pub struct SharpShadow;

/// `OverrideShadowSettings` (`Awake` `0xDEF3B0`) in Block Drop and Death From Above: whatever the
/// player has set, there are shadows, and they reach this far. It ends with its entity.
#[derive(Component)]
pub struct FarShadows;

impl FarShadows {
    const DISTANCE: f32 = 160.0;
}

const CASTER: Handle<Shader> = uuid_handle!("6d0c1f0e-7f1b-4c56-9d0e-2b6a1e0f9c31");

/// Makes the pictures of shadows as the player has set them.
fn follow_settings(
    settings: Res<GameSettings>,
    far: Query<(), With<FarShadows>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut map: ResMut<DirectionalLightShadowMap>,
    mut suns: Query<
        (
            &mut DirectionalLight,
            &mut CascadeShadowConfig,
            Has<SharpShadow>,
        ),
        Without<NoDynamicShadow>,
    >,
) {
    let (quality, distance) = if far.is_empty() {
        (settings.shadow_quality, settings.shadow_max_distance())
    } else {
        (SOFT_SHADOWS, FarShadows::DISTANCE)
    };
    let count = settings.shadow_cascade_count();
    let picture = windows
        .iter()
        .next()
        .map_or(UVec2::new(1920, 1080), Window::physical_size);
    let size = settings.sun_shadow_size(picture.max_element());
    if map.size != size {
        map.size = size;
    }
    // Only materials of Bevy itself look at the ends of the slices. All others want to know the
    // last number, where shadows end.
    let lens = Lens {
        fov: (settings.fov as f32).to_radians(),
        aspect: picture.x as f32 / picture.y.max(1) as f32,
        near: 0.0,
    };
    let mut bounds = lens.ends(distance, count);
    if let Some(last) = bounds.last_mut() {
        *last = distance;
    }

    for (mut sun, mut config, is_sharp) in &mut suns {
        // The strength of the shadow is where other colours have their opacity.
        let is_on = quality > NO_SHADOWS && distance > 0.0 && sun.color.alpha() > 0.0;
        let is_soft = quality == SOFT_SHADOWS && !is_sharp;
        // Bevy multiplies it by this root.
        let inset = if is_soft { INSET * SOFT_INSET } else { INSET } / SQRT_2;
        let wanted = (is_on, PUSH, inset);
        let present = (
            sun.shadow_maps_enabled,
            sun.shadow_depth_bias,
            sun.shadow_normal_bias,
        );
        if present != wanted {
            (
                sun.shadow_maps_enabled,
                sun.shadow_depth_bias,
                sun.shadow_normal_bias,
            ) = wanted;
        }
        if config.bounds != bounds || config.overlap_proportion != 0.0 {
            *config = CascadeShadowConfig {
                bounds: bounds.clone(),
                overlap_proportion: 0.0,
                minimum_distance: 0.0,
            };
        }
    }
}

/// Puts Unity's pictures in the place of Bevy's.
fn take_pictures(
    map: Res<DirectionalLightShadowMap>,
    cameras: Query<(&GlobalTransform, &Projection)>,
    mut suns: Query<(
        &GlobalTransform,
        &DirectionalLight,
        &CascadeShadowConfig,
        &mut Cascades,
    )>,
) {
    for (turn, light, config, mut cascades) in &mut suns {
        if !light.shadow_maps_enabled {
            continue;
        }
        let sun = Sun {
            turn: turn.rotation(),
            distance: config.bounds.last().copied().unwrap_or(0.0),
            count: config.bounds.len(),
            size: map.size,
            inset: light.shadow_normal_bias * SQRT_2,
        };
        for (camera, pictures) in &mut cascades.cascades {
            let Ok((place, Projection::Perspective(lens))) = cameras.get(*camera) else {
                continue;
            };
            *pictures = sun.pictures(&Sight {
                place: place.translation(),
                ahead: *place.forward(),
                lens: Lens {
                    fov: lens.fov,
                    aspect: lens.aspect_ratio,
                    near: lens.near,
                },
            });
        }
    }
}

/// Lets a mesh cast its shadow from where the original does. The `specialize` of every material
/// that casts shadows has to call this.
pub fn move_casters(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    key: MeshPipelineKey,
) -> Result<(), SpecializedMeshPipelineError> {
    // Only pictures of a sun's shadows are drawn like this.
    let is_picture = key.contains(MeshPipelineKey::UNCLIPPED_DEPTH_ORTHO);
    if !is_picture || !layout.0.contains(Mesh::ATTRIBUTE_NORMAL) {
        return Ok(());
    }
    // Bevy leaves the normals out here. The place is that of its own depth pass with normals.
    let normals = layout
        .0
        .get_layout(&[Mesh::ATTRIBUTE_NORMAL.at_shader_location(3)])?;
    if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
        buffer.attributes.extend(normals.attributes);
    }
    let mut names = vec!["NORMAL_PREPASS_OR_DEFERRED_PREPASS", "VERTEX_NORMALS"];
    let compression = layout.0.get_attribute_compression();
    if compression.contains(MeshAttributeCompressionFlags::COMPRESS_NORMAL) {
        names.push("VERTEX_NORMALS_COMPRESSED");
    }
    let names = names.into_iter().map(Into::into);
    descriptor.vertex.shader = CASTER;
    if let Some(fragment) = &mut descriptor.fragment {
        fragment.shader_defs.extend(names.clone());
    }
    descriptor.vertex.shader_defs.extend(names);
    Ok(())
}

/// Modules that other shaders import have to be there before them, and to stay.
#[derive(Resource)]
struct Library(#[expect(dead_code, reason = "keeps it loaded")] Handle<Shader>);

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "sun.wesl");
    let library = app
        .world()
        .resource::<AssetServer>()
        .load("embedded://CBRW/shadow/sun.wesl");
    let caster = Shader::from_wesl(
        include_str!("caster.wesl"),
        "embedded://CBRW/shadow/caster.wesl",
    );
    // It can only fail for a handle whose asset is gone.
    let _ = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .insert(&CASTER, caster);
    app.insert_resource(Library(library)).add_systems(
        PostUpdate,
        (
            follow_settings.before(build_directional_light_cascades),
            take_pictures
                .after(SimulationLightSystems::UpdateDirectionalLightCascades)
                .before(SimulationLightSystems::UpdateLightFrusta),
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn the_shaders_know_the_numbers() {
        let sun = include_str!("sun.wesl");
        for (name, value) in [
            ("SPHERE_AHEAD", cascade::SPHERE_AHEAD),
            ("MARGIN", cascade::MARGIN),
            ("IN_FRONT", cascade::IN_FRONT),
        ] {
            let line = format!("const {name}: f32 = {value:?};");
            assert!(sun.contains(&line), "{line}");
        }
        let line = format!("const PUSH: f32 = {PUSH:?};");
        assert!(include_str!("caster.wesl").contains(&line), "{line}");
    }

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(GameSettings::default());
        world.init_resource::<DirectionalLightShadowMap>();
        world.spawn((
            Window {
                resolution: (1920, 1080).into(),
                ..default()
            },
            PrimaryWindow,
        ));
        world
    }

    fn follow(world: &mut World) {
        world.run_system_once(follow_settings).unwrap();
    }

    fn sun(world: &World, sun: Entity) -> (bool, f32, f32) {
        let light = world.get::<DirectionalLight>(sun).unwrap();
        let config = world.get::<CascadeShadowConfig>(sun).unwrap();
        let reach = *config.bounds.last().unwrap();
        (
            light.shadow_maps_enabled,
            reach,
            light.shadow_normal_bias * SQRT_2,
        )
    }

    #[test]
    fn shadows_are_as_the_player_has_set_them() {
        let mut world = world();
        let soft = world.spawn(DirectionalLight::default()).id();
        let sharp = world.spawn((DirectionalLight::default(), SharpShadow)).id();
        let faint = world
            .spawn(DirectionalLight {
                color: Color::srgba(1.0, 1.0, 1.0, 0.0),
                ..default()
            })
            .id();
        let is_near = |a: (bool, f32, f32), b: (bool, f32, f32)| {
            a.0 == b.0 && a.1 == b.1 && (a.2 - b.2).abs() < 1e-6
        };
        follow(&mut world);
        assert!(is_near(sun(&world, soft), (true, 80.0, 1.46)));
        assert!(is_near(sun(&world, sharp), (true, 80.0, 0.4)));
        assert!(!sun(&world, faint).0);
        // Two pictures of 2048 texels.
        assert_eq!(world.resource::<DirectionalLightShadowMap>().size, 2048);
        let config = world.get::<CascadeShadowConfig>(soft).unwrap();
        assert_eq!(config.bounds.len(), 2);

        world.resource_mut::<GameSettings>().shadow_quality = 1;
        follow(&mut world);
        assert!(is_near(sun(&world, soft), (true, 80.0, 0.4)));

        // "Low" is no distance at all.
        world.resource_mut::<GameSettings>().shadow_distance = 0;
        follow(&mut world);
        assert!(!sun(&world, soft).0);

        world.resource_mut::<GameSettings>().shadow_quality = 0;
        let far = world.spawn(FarShadows).id();
        follow(&mut world);
        assert!(is_near(sun(&world, soft), (true, 160.0, 1.46)));
        assert!(is_near(sun(&world, sharp), (true, 160.0, 0.4)));
        world.despawn(far);
        follow(&mut world);
        assert!(!sun(&world, soft).0);
    }

    #[test]
    fn suns_without_a_choice_stay_as_they_are() {
        let mut world = world();
        let light = DirectionalLight {
            shadow_maps_enabled: false,
            ..default()
        };
        let plain = world.spawn((light, NoDynamicShadow)).id();
        follow(&mut world);
        let light = world.get::<DirectionalLight>(plain).unwrap();
        assert!(!light.shadow_maps_enabled);
        let untouched = DirectionalLight::DEFAULT_SHADOW_NORMAL_BIAS;
        assert_eq!(light.shadow_normal_bias, untouched);
    }

    #[test]
    fn every_camera_gets_its_own_pictures() {
        let mut world = world();
        let camera = |x: f32| {
            let place = Transform::from_xyz(x, 2.0, 0.0);
            (GlobalTransform::from(place), Projection::default())
        };
        let near = world.spawn(camera(0.0)).id();
        let far = world.spawn(camera(500.0)).id();
        let flat = world
            .spawn((
                GlobalTransform::IDENTITY,
                Projection::Orthographic(OrthographicProjection::default_3d()),
            ))
            .id();
        let mut cascades = Cascades::default();
        for camera in [near, far, flat] {
            cascades.cascades.insert(camera, Vec::new());
        }
        let place = Transform::default().looking_to(Vec3::NEG_Y, Vec3::X);
        let light = DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        };
        let sun = (light, place, GlobalTransform::from(place), cascades);
        let sun = world.spawn(sun).id();
        follow(&mut world);
        world.run_system_once(take_pictures).unwrap();
        let pictures = &world.get::<Cascades>(sun).unwrap().cascades;
        assert_eq!(pictures[&near].len(), 2);
        assert!(pictures[&flat].is_empty());
        let look = |camera: Entity, x: f32| {
            let matrix = pictures[&camera][0].clip_from_world;
            let seen = matrix.project_point3(Vec3::new(x, 0.0, -5.0));
            seen.truncate().abs().max_element() < 1.0
        };
        assert!(look(near, 0.0) && !look(near, 500.0));
        assert!(look(far, 500.0) && !look(far, 0.0));
    }
}
