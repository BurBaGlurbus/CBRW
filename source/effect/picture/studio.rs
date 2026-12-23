//! A camera without a window, for tests. It takes a picture that the test hands it, or sees what the
//! test puts in front of it, and gives the finished picture back, with the interface on it. All
//! colours are as they are written.

use super::{
    art::Art,
    install_steps,
    treatment::{Lens, Treatment, camera},
};
use crate::ui::{
    canvas,
    shaders::{self, Missing},
};
use bevy::{
    anti_alias::AntiAliasPlugin,
    asset::RenderAssetUsages,
    audio::AudioPlugin,
    camera::{CameraMainTextureUsages, RenderTarget},
    core_pipeline::{Core3d, Core3dSystems},
    diagnostic::DiagnosticsStore,
    log::LogPlugin,
    post_process::PostProcessPlugin,
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        diagnostic::RenderDiagnosticsPlugin,
        extract_component::{ExtractComponent, ExtractComponentPlugin},
        gpu_readback::{Readback, ReadbackComplete},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_asset::RenderAssets,
        render_resource::{
            CachedPipelineState, Extent3d, PipelineCache, TextureDimension, TextureFormat,
            TextureUsages,
        },
        renderer::{RenderContext, ViewQuery},
        settings::{Backends, RenderCreation, WgpuSettings},
        texture::GpuImage,
        view::ViewTarget,
    },
    tasks::tick_global_task_pools_on_main_thread,
    window::ExitCondition,
    winit::WinitPlugin,
};
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Red, green, blue and alpha.
pub type Pixel = [f32; 4];

/// The tests share one graphics card with everything else on this computer.
static STUDIO: Mutex<()> = Mutex::new(());
/// The graphics card has to have everything ready by then.
const PATIENCE: Duration = Duration::from_secs(60);
/// The row of a picture that is read back is as long as a multiple of this.
const ROW_BYTES: usize = 256;

/// Takes the place of what the camera sees.
#[derive(Component, ExtractComponent, Clone)]
#[extract_app(RenderApp)]
struct Shown(Handle<Image>);

/// One after the other.
#[derive(Resource, Default)]
struct Finished(Vec<Vec<u8>>);

pub struct Studio {
    app: App,
    camera: Entity,
    target: Handle<Image>,
    size: [u32; 2],
    _alone: MutexGuard<'static, ()>,
}

fn blank([width, height]: [u32; 2], format: TextureFormat, usages: TextureUsages) -> Image {
    let size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let bytes = format.block_copy_size(None).unwrap() * width * height;
    let bytes = vec![0; bytes as usize];
    let usage = RenderAssetUsages::RENDER_WORLD;
    let mut image = Image::new(size, TextureDimension::D2, bytes, format, usage);
    image.texture_descriptor.usage |= usages;
    image
}

/// Copies the picture of the test over that of the camera.
fn hang_up(
    view: ViewQuery<(&ViewTarget, &Shown)>,
    images: Res<RenderAssets<GpuImage>>,
    mut context: RenderContext,
) {
    let (target, shown) = view.into_inner();
    if let Some(image) = images.get(&shown.0) {
        context.command_encoder().copy_texture_to_texture(
            image.texture.as_image_copy(),
            target.main_texture().as_image_copy(),
            image.texture_descriptor.size,
        );
    }
}

fn new_app() -> App {
    let graphics = WgpuSettings {
        backends: Some(Backends::VULKAN),
        ..default()
    };
    let drawing = RenderPlugin {
        render_creation: RenderCreation::Automatic(Box::new(graphics)),
        ..default()
    };
    let nowhere = WindowPlugin {
        primary_window: None,
        exit_condition: ExitCondition::DontExit,
        ..default()
    };
    // Whatever is not needed here would want its shaders first.
    let plugins = DefaultPlugins
        .set(drawing)
        .set(nowhere)
        .disable::<PipelinedRenderingPlugin>()
        .disable::<PostProcessPlugin>()
        .disable::<AntiAliasPlugin>()
        .disable::<WinitPlugin>()
        .disable::<AudioPlugin>()
        .disable::<LogPlugin>();
    let mut app = App::new();
    let shown = ExtractComponentPlugin::<Shown>::default();
    app.add_plugins((plugins, RenderDiagnosticsPlugin, shown))
        .init_resource::<Finished>()
        .add_observer(
            |picture: On<ReadbackComplete>, mut finished: ResMut<Finished>| {
                finished.0.push(picture.data.clone());
            },
        );
    shaders::install(&mut app);
    install_steps(&mut app);
    canvas::install(&mut app);
    app.sub_app_mut(RenderApp).add_systems(
        Core3d,
        hang_up
            .after(Core3dSystems::MainPass)
            .before(Core3dSystems::PostProcess),
    );
    while app.plugins_state() == bevy::app::PluginsState::Adding {
        tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    app
}

impl Studio {
    pub fn new(size: [u32; 2], treatment: Treatment) -> Self {
        let alone = STUDIO.lock().unwrap_or_else(PoisonError::into_inner);
        let mut app = new_app();
        let world = app.world_mut();
        let mut images = world.resource_mut::<Assets<Image>>();
        let usages = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
        let target = images.add(blank(size, TextureFormat::Rgba32Float, usages));
        let camera = world
            .spawn((
                camera(Lens::Eyes),
                Camera {
                    clear_color: ClearColorConfig::Custom(Color::BLACK),
                    ..default()
                },
                RenderTarget::Image(target.clone().into()),
                CameraMainTextureUsages::default().with(TextureUsages::COPY_DST),
            ))
            .insert(treatment)
            .id();
        app.update();
        Self {
            app,
            camera,
            target,
            size,
            _alone: alone,
        }
    }

    /// Changes the original's pictures for the post-processing.
    pub fn redecorate(&mut self, change: impl FnOnce(&Art, &mut Assets<Image>)) {
        let world = self.app.world_mut();
        let art = world.resource::<Art>().clone();
        change(&art, &mut world.resource_mut::<Assets<Image>>());
    }

    pub fn treat(&mut self, treatment: Treatment) {
        self.app
            .world_mut()
            .entity_mut(self.camera)
            .insert(treatment);
    }

    /// Changes something that belongs to the whole program.
    pub fn set(&mut self, resource: impl Resource) {
        self.app.insert_resource(resource);
    }

    /// Changes the camera in other ways.
    pub fn equip(&mut self, components: impl Bundle) {
        self.app
            .world_mut()
            .entity_mut(self.camera)
            .insert(components);
    }

    /// Puts something in front of the camera that is grey all over, as bright as `grey` says.
    pub fn place(&mut self, mesh: impl Into<Mesh>, place: Transform, grey: f32) -> Entity {
        self.place_glass(mesh, place, grey, 1.0)
    }

    /// The same, but as Bevy draws water: it could show what is behind it, and comes after
    /// everything opaque.
    pub fn place_water(&mut self, mesh: impl Into<Mesh>, place: Transform, grey: f32) {
        let water = self.place(mesh, place, grey);
        let world = self.app.world_mut();
        let material = world.get::<MeshMaterial3d<StandardMaterial>>(water);
        let material = material.unwrap().0.clone();
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        materials.get_mut(&material).unwrap().specular_transmission = 1.0;
    }

    /// The same, but it covers only a part of what is behind it.
    pub fn place_glass(
        &mut self,
        mesh: impl Into<Mesh>,
        place: Transform,
        grey: f32,
        opacity: f32,
    ) -> Entity {
        let world = self.app.world_mut();
        let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        let material = materials.add(StandardMaterial {
            base_color: Color::linear_rgba(grey, grey, grey, opacity),
            alpha_mode: if opacity < 1.0 {
                AlphaMode::Blend
            } else {
                AlphaMode::Opaque
            },
            cull_mode: None,
            unlit: true,
            ..default()
        });
        world
            .spawn((Mesh3d(mesh), MeshMaterial3d(material), place))
            .id()
    }

    /// Lays something of the interface over the picture.
    pub fn cover(&mut self, node: impl Bundle) -> Entity {
        let camera = UiTargetCamera(self.camera);
        self.app.world_mut().spawn((camera, node)).id()
    }

    /// Keeps a picture for the interface.
    pub fn keep(&mut self, picture: Image) -> Handle<Image> {
        let world = self.app.world_mut();
        world.resource_mut::<Assets<Image>>().add(picture)
    }

    pub fn remove(&mut self, thing: Entity) {
        self.app.world_mut().despawn(thing);
    }

    /// Changes something that is there already.
    pub fn change(&mut self, thing: Entity, components: impl Bundle) {
        self.app.world_mut().entity_mut(thing).insert(components);
    }

    pub fn put(&mut self, thing: Entity, place: Transform) {
        self.change(thing, place);
    }

    pub fn aim(&mut self, place: Transform, projection: PerspectiveProjection) {
        let projection = Projection::Perspective(projection);
        let mut camera = self.app.world_mut().entity_mut(self.camera);
        camera.insert((place, projection));
    }

    /// What the camera makes out of a picture whose rows are given from the top.
    pub fn develop(&mut self, picture: &[Pixel]) -> Vec<Pixel> {
        self.hang(picture);
        self.look()
    }

    /// Hands the camera a picture in place of what it sees.
    pub fn hang(&mut self, picture: &[Pixel]) {
        let mut shown = blank(
            self.size,
            TextureFormat::Rgba16Float,
            TextureUsages::COPY_SRC,
        );
        for (place, &[red, green, blue, alpha]) in picture.iter().enumerate() {
            let [x, y] = [place as u32 % self.size[0], place as u32 / self.size[0]];
            let color = Color::linear_rgba(red, green, blue, alpha);
            shown.set_color_at(x, y, color).unwrap();
        }
        let world = self.app.world_mut();
        let shown = world.resource_mut::<Assets<Image>>().add(shown);
        world.entity_mut(self.camera).insert(Shown(shown));
    }

    /// The finished picture of what the camera sees.
    pub fn look(&mut self) -> Vec<Pixel> {
        self.look_after(|_| {})
    }

    /// The first picture after a change.
    pub fn look_after(&mut self, change: impl FnOnce(&mut Self)) -> Vec<Pixel> {
        self.watch(1, change).remove(0)
    }

    /// So many pictures after a change.
    pub fn watch(&mut self, count: usize, change: impl FnOnce(&mut Self)) -> Vec<Vec<Pixel>> {
        self.wait_for_shaders();
        change(self);
        let world = self.app.world_mut();
        world.resource_mut::<Finished>().0.clear();
        let request = world.spawn(Readback::texture(self.target.clone())).id();
        let start = Instant::now();
        while self.app.world().resource::<Finished>().0.len() < count {
            self.app.update();
            assert!(start.elapsed() < PATIENCE, "the pictures do not come");
        }
        let world = self.app.world_mut();
        world.despawn(request);
        let mut pictures = std::mem::take(&mut world.resource_mut::<Finished>().0);
        pictures.truncate(count);
        pictures.iter().map(|bytes| self.read(bytes)).collect()
    }

    fn read(&self, bytes: &[u8]) -> Vec<Pixel> {
        let row = self.size[0] as usize * size_of::<Pixel>();
        bytes
            .chunks_exact(row.next_multiple_of(ROW_BYTES))
            .flat_map(|line| line[..row].as_chunks::<{ size_of::<Pixel>() }>().0)
            .map(|pixel| {
                let number = |at: usize| pixel[at..at + 4].try_into().unwrap();
                [0, 4, 8, 12].map(|at| f32::from_le_bytes(number(at)))
            })
            .collect()
    }

    /// How many milliseconds the graphics card needs for each part of a picture, at the quickest
    /// of so many. It saves power whenever it has little to do, and is slower then.
    pub fn time(&mut self, pictures: usize) -> BTreeMap<String, f64> {
        self.wait_for_shaders();
        let mut quickest = BTreeMap::new();
        for _ in 0..pictures {
            self.app.update();
            let store = self.app.world().resource::<DiagnosticsStore>();
            for part in store.iter() {
                let name = part.path().as_str().strip_suffix("/elapsed_gpu");
                if let (Some(name), Some(now)) = (name, part.value()) {
                    let least: &mut f64 = quickest.entry(name.into()).or_insert(now);
                    *least = least.min(now);
                }
            }
        }
        quickest
    }

    fn wait_for_shaders(&mut self) {
        let start = Instant::now();
        let mut complete = 0;
        while complete < 3 {
            self.app.update();
            self.fail_with_a_wrong_shader();
            let missing = self.app.world().resource::<Missing>().count();
            complete = if missing == 0 { complete + 1 } else { 0 };
            assert!(
                start.elapsed() < PATIENCE,
                "{missing} pipelines are missing"
            );
        }
    }

    fn fail_with_a_wrong_shader(&self) {
        let drawing = self.app.sub_app(RenderApp).world();
        for pipeline in drawing.resource::<PipelineCache>().pipelines() {
            if let CachedPipelineState::Err(error) = &pipeline.state {
                assert!(is_only_late(error), "{error}");
            }
        }
    }
}

/// Files of shaders come one after the other.
fn is_only_late(error: &bevy::shader::ShaderCacheError) -> bool {
    use bevy::shader::ShaderCacheError::{ShaderImportNotYetAvailable, ShaderNotLoaded};
    matches!(error, ShaderNotLoaded(_) | ShaderImportNotYetAvailable)
}
