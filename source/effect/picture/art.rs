//! The original's own pictures for its post-processing. A thread reads them, and runs the importer
//! (`importers/import_picture.py`) before if that has not happened yet, which takes some seconds.

use crate::{effect::game_data, map::import::python};
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::{
        RenderApp,
        extract_resource::ExtractResource,
        render_resource::{
            Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
        },
    },
};
use std::{
    fs, io,
    path::PathBuf,
    thread::{self, JoinHandle},
};

/// `Bloom.dirtTexture` of the profile "GamePP". Its numbers are colours as they are written, and
/// it is never shown smaller than it is.
const DIRT: (&str, Shape) = (
    "dirt",
    Shape {
        size: [1024, 512, 1],
        format: TextureFormat::Rgba8Unorm,
    },
);
/// The pictures of blue noise `LDR_LLL1_0` to `LDR_LLL1_63`.
const NOISE: (&str, Shape) = (
    "noise",
    Shape {
        size: [64, 64, 64],
        format: TextureFormat::R8Unorm,
    },
);
/// `AreaTex` and `SearchTex`, the two tables that smooth edges need (`edges.wesl`).
const EDGE_AREAS: (&str, Shape) = (
    "edge_areas",
    Shape {
        size: [160, 560, 1],
        format: TextureFormat::Rgba8Unorm,
    },
);
const EDGE_LENGTHS: (&str, Shape) = (
    "edge_lengths",
    Shape {
        size: [64, 16, 1],
        format: TextureFormat::R8Unorm,
    },
);

#[derive(Clone, Copy)]
struct Shape {
    /// Width, height and number of pictures.
    size: [u32; 3],
    format: TextureFormat,
}

impl Shape {
    fn image(self, pixels: Vec<u8>) -> Image {
        let [width, height, count] = self.size;
        let size = Extent3d {
            width,
            height,
            depth_or_array_layers: count,
        };
        let usage = RenderAssetUsages::RENDER_WORLD;
        let mut image = Image::new_uninit(size, TextureDimension::D2, self.format, usage);
        image.data = Some(pixels);
        image
    }

    fn bytes(self) -> usize {
        let pixels: u32 = self.size.iter().product();
        pixels as usize * self.format.block_copy_size(None).unwrap_or(1) as usize
    }

    /// One pixel that changes nothing, until the original's picture is there.
    fn plain(self, pixel: Vec<u8>) -> Image {
        let size = [1; 3];
        Self { size, ..self }.image(pixel)
    }
}

/// So that the shaders see a single picture as several ones, too.
fn as_stack(mut image: Image) -> Image {
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image
}

/// All of them, as pictures or as what stands for them.
#[derive(Clone)]
pub struct Set<T> {
    pub dirt: T,
    pub noise: T,
    pub edge_areas: T,
    pub edge_lengths: T,
}

#[derive(Resource, ExtractResource, Clone)]
#[extract_app(RenderApp)]
pub struct Art(pub Set<Handle<Image>>);

/// The thread that reads them.
#[derive(Resource)]
struct Reader(JoinHandle<io::Result<Set<Image>>>);

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/picture")
}

fn read_file((name, shape): (&str, Shape)) -> io::Result<Image> {
    let pixels = fs::read(folder().join(format!("{name}.bin")))?;
    if pixels.len() != shape.bytes() {
        return Err(io::Error::other(format!("{name}.bin has a wrong size")));
    }
    Ok(shape.image(pixels))
}

fn read_files() -> io::Result<Set<Image>> {
    Ok(Set {
        dirt: read_file(DIRT)?,
        noise: as_stack(read_file(NOISE)?),
        edge_areas: read_file(EDGE_AREAS)?,
        edge_lengths: read_file(EDGE_LENGTHS)?,
    })
}

fn read() -> io::Result<Set<Image>> {
    if let Ok(read) = read_files() {
        return Ok(read);
    }
    let status = python("import_picture.py")
        .arg(game_data())
        .arg(folder())
        .status()?;
    if !status.success() {
        return Err(io::Error::other("import_picture.py failed"));
    }
    read_files()
}

/// Stands in for the original's pictures.
pub fn prepare(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(Art(Set {
        dirt: images.add(DIRT.1.plain(vec![0; 4])),
        noise: images.add(as_stack(NOISE.1.plain(vec![128]))),
        edge_areas: images.add(EDGE_AREAS.1.plain(vec![0; 4])),
        edge_lengths: images.add(EDGE_LENGTHS.1.plain(vec![0])),
    }));
}

fn begin(mut commands: Commands) {
    commands.insert_resource(Reader(thread::spawn(read)));
}

fn take(world: &mut World) {
    let is_ready = |reader: &Reader| reader.0.is_finished();
    if !world.get_resource::<Reader>().is_some_and(is_ready) {
        return;
    }
    let Some(Reader(thread)) = world.remove_resource() else {
        return;
    };
    let read = match thread.join() {
        Ok(Ok(read)) => read,
        Ok(Err(error)) => return error!("The post-processing has no pictures: {error}"),
        Err(_) => return error!("The post-processing has no pictures"),
    };
    let art = world.resource::<Art>().clone();
    art.hang(&mut world.resource_mut::<Assets<Image>>(), read);
}

impl Art {
    /// Puts the pictures where the stand-ins are.
    fn hang(&self, images: &mut Assets<Image>, read: Set<Image>) {
        let Self(own) = self;
        for (handle, image) in [
            (&own.dirt, read.dirt),
            (&own.noise, read.noise),
            (&own.edge_areas, read.edge_areas),
            (&own.edge_lengths, read.edge_lengths),
        ] {
            if images.insert(handle, image).is_err() {
                error!("The post-processing has lost a picture");
            }
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(Startup, begin).add_systems(Update, take);
}

#[cfg(test)]
impl Art {
    /// The same colour everywhere.
    pub fn set_dirt(&self, images: &mut Assets<Image>, color: [u8; 4]) {
        let image = DIRT.1.plain(color.into());
        images.insert(&self.0.dirt, image).unwrap();
    }

    /// The same noise everywhere.
    pub fn set_noise(&self, images: &mut Assets<Image>, noise: u8) {
        let image = as_stack(NOISE.1.plain(vec![noise]));
        images.insert(&self.0.noise, image).unwrap();
    }

    /// The tables of the original, which `importers/import_picture.py` has to write before.
    pub fn set_tables(&self, images: &mut Assets<Image>) {
        let areas = read_file(EDGE_AREAS).unwrap();
        images.insert(&self.0.edge_areas, areas).unwrap();
        let lengths = read_file(EDGE_LENGTHS).unwrap();
        images.insert(&self.0.edge_lengths, lengths).unwrap();
    }
}
