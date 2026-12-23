//! "Texture Resolution" in the settings: how many of the larger copies of every texture are left
//! out. The original does not even load them. Here they are loaded and nobody looks at them, so
//! that another setting shows at once.

use crate::{
    light::{HandMaterial, LitMaterial},
    map::{shield::ShieldMaterial, water::WaterMaterial},
};
use bevy::{
    asset::AssetEventSystems,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::{
        Extract, ExtractSchedule, Render, RenderApp, RenderSystems,
        erased_render_asset::prepare_erased_assets,
        render_asset::{RenderAssets, prepare_assets},
        render_resource::Sampler,
        renderer::RenderDevice,
        texture::GpuImage,
    },
};
use fps_controller::settings::GameSettings;
use std::hash::Hash;

/// Textures with this name follow the setting.
const NAME: &str = "texture with smaller copies";

/// How many of the largest copies are left out. `CurrentSettings.UpdateTextureQuality`
/// (`0x1053630`) gives this number to `QualitySettings.masterTextureLimit`.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
struct LeftOut(u8);

impl LeftOut {
    fn new(settings: &GameSettings) -> Self {
        Self(3 - settings.texture_quality.min(3) as u8)
    }
}

/// How the original reads the textures of surfaces. All of them are "Bilinear", which never mixes
/// two of the smaller copies, and its quality level "Very Low" switches anisotropic filters off.
fn sampler(left_out: LeftOut) -> ImageSamplerDescriptor {
    ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mipmap_filter: ImageFilterMode::Nearest,
        lod_min_clamp: left_out.0.into(),
        ..ImageSamplerDescriptor::linear()
    }
}

/// From now on the texture repeats, and looks as fine as the player wants it.
pub fn follow_setting(texture: &mut Image) {
    texture.texture_descriptor.label = Some(NAME);
    texture.sampler = ImageSampler::Descriptor(sampler(LeftOut::new(&GameSettings::default())));
}

fn read_setting(mut left_out: ResMut<LeftOut>, settings: Extract<Res<GameSettings>>) {
    left_out.set_if_neq(LeftOut::new(&settings));
}

/// Textures only exist on the graphics card once they are loaded. So they get their sampler
/// there, before the materials take it from them.
fn leave_out(
    left_out: Res<LeftOut>,
    device: Res<RenderDevice>,
    mut textures: ResMut<RenderAssets<GpuImage>>,
    mut shared: Local<Option<Sampler>>,
) {
    if left_out.is_changed() {
        *shared = None;
    }
    let shared = shared.get_or_insert_with(|| device.create_sampler(&sampler(*left_out).as_wgpu()));
    for (_, texture) in textures.iter_mut() {
        let follows = texture.texture_descriptor.label == Some(NAME);
        if follows && texture.sampler.id() != shared.id() {
            texture.sampler = shared.clone();
        }
    }
}

/// A material keeps the samplers that its textures had when it was prepared.
fn prepare_again<M: Material>(
    settings: Res<GameSettings>,
    // The test level has no water and no walls of light.
    materials: Option<ResMut<Assets<M>>>,
    mut used: Local<Option<LeftOut>>,
) {
    let wanted = LeftOut::new(&settings);
    let has_changed = used.replace(wanted).is_some_and(|used| used != wanted);
    if let Some(mut materials) = materials.filter(|_| has_changed) {
        for _ in materials.iter_mut() {}
    }
}

/// The textures of these materials can follow the setting.
fn install_for<M: Material<Data: Eq + Hash + Clone>>(app: &mut App) {
    app.add_systems(PostUpdate, prepare_again::<M>.before(AssetEventSystems));
    if let Some(drawing) = app.get_sub_app_mut(RenderApp) {
        let preparing = prepare_erased_assets::<MeshMaterial3d<M>>;
        drawing.configure_sets(Render, LeavingOut.before(preparing));
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
struct LeavingOut;

pub fn install(app: &mut App) {
    install_for::<LitMaterial>(app);
    install_for::<HandMaterial>(app);
    install_for::<ShieldMaterial>(app);
    install_for::<WaterMaterial>(app);
    if let Some(drawing) = app.get_sub_app_mut(RenderApp) {
        let leave_out = leave_out
            .in_set(LeavingOut)
            .in_set(RenderSystems::PrepareAssets)
            .after(prepare_assets::<GpuImage>);
        drawing
            .insert_resource(LeftOut::new(&GameSettings::default()))
            .add_systems(ExtractSchedule, read_setting)
            .add_systems(Render, leave_out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finer_setting_leaves_fewer_copies_out() {
        let left_out = |texture_quality| {
            let settings = GameSettings {
                texture_quality,
                ..default()
            };
            sampler(LeftOut::new(&settings)).lod_min_clamp
        };
        assert_eq!([0, 1, 2, 3].map(left_out), [3.0, 2.0, 1.0, 0.0]);
        // A broken file of settings does no harm.
        assert_eq!(left_out(9), 0.0);
    }

    #[test]
    fn the_test_level_starts_without_the_materials_of_the_maps() {
        let mut app = App::new();
        app.init_resource::<GameSettings>()
            .add_systems(PostUpdate, prepare_again::<ShieldMaterial>);
        app.update();
    }

    #[test]
    fn materials_are_prepared_again_when_the_setting_changes() {
        let mut app = App::new();
        app.add_plugins(AssetPlugin::default())
            .init_asset::<ShieldMaterial>()
            .init_resource::<GameSettings>()
            .add_systems(
                PostUpdate,
                prepare_again::<ShieldMaterial>.before(AssetEventSystems),
            );
        let material = app.world().resource::<Assets<ShieldMaterial>>();
        let material = material.reserve_handle();
        let wall = ShieldMaterial::new(Vec4::ONE, Vec4::ONE, None);
        let mut materials = app.world_mut().resource_mut::<Assets<ShieldMaterial>>();
        materials.insert(&material, wall).unwrap();
        let mut prepared_after = |change: fn(&mut GameSettings)| {
            change(&mut app.world_mut().resource_mut::<GameSettings>());
            let mut messages = app
                .world_mut()
                .resource_mut::<Messages<AssetEvent<ShieldMaterial>>>();
            messages.clear();
            app.update();
            let messages = app
                .world()
                .resource::<Messages<AssetEvent<ShieldMaterial>>>();
            let mut messages = messages.iter_current_update_messages();
            messages.any(|event| event.is_modified(&material))
        };
        assert!(!prepared_after(|_| ()));
        assert!(!prepared_after(|settings| settings.fov = 100));
        assert!(prepared_after(|settings| settings.texture_quality = 0));
        assert!(!prepared_after(|_| ()));
        assert!(prepared_after(|settings| settings.texture_quality = 3));
    }
}
