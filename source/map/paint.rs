//! Materials, textures and meshes as the importers write them. Maps and figures share them.

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
    render::render_resource::{Extent3d, Face, TextureDimension, TextureFormat},
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

/// Colour and texture of a surface.
#[derive(Deserialize, Clone)]
pub struct Paint {
    color: [f32; 4],
    glow: [f32; 3],
    gloss: f32,
    metallic: f32,
    alpha_mode: String,
    texture: Option<(String, u32, u32)>,
    normal: Option<(String, u32, u32)>,
}

/// A material whose textures are still numbers.
pub struct Look {
    material: StandardMaterial,
    texture: Option<usize>,
    normal: Option<usize>,
}

/// Reads textures. Several surfaces share them.
pub struct Textures {
    root: PathBuf,
    pub images: Vec<Image>,
    known: HashMap<(String, bool), Option<usize>>,
}

impl Textures {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            images: Vec::new(),
            known: HashMap::new(),
        }
    }

    fn read(&mut self, of: &(String, u32, u32), is_color: bool) -> Option<usize> {
        let (name, width, height) = of;
        let (root, images) = (&self.root, &mut self.images);
        let entry = self.known.entry((name.clone(), is_color));
        *entry.or_insert_with(|| {
            let pixels = fs::read(root.join(format!("{name}.rgba"))).ok()?;
            let size = Extent3d {
                width: *width,
                height: *height,
                depth_or_array_layers: 1,
            };
            if pixels.len() != 4 * (*width as usize) * (*height as usize) {
                return None;
            }
            let format = if is_color {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            };
            let usage = RenderAssetUsages::RENDER_WORLD;
            let mut image = Image::new(size, TextureDimension::D2, pixels, format, usage);
            image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                address_mode_u: ImageAddressMode::Repeat,
                address_mode_v: ImageAddressMode::Repeat,
                ..ImageSamplerDescriptor::linear()
            });
            images.push(image);
            Some(images.len() - 1)
        })
    }
}

impl Look {
    pub fn new(paint: &Paint, textures: &mut Textures) -> Self {
        let [red, green, blue, alpha] = paint.color;
        let [glow_red, glow_green, glow_blue] = paint.glow;
        let alpha_mode = match paint.alpha_mode.as_str() {
            "blend" => AlphaMode::Blend,
            "mask" => AlphaMode::Mask(0.5),
            _ => AlphaMode::Opaque,
        };
        let is_opaque = alpha_mode == AlphaMode::Opaque;
        let mut read = |of: &Option<_>, is_color| {
            let of = of.as_ref()?;
            textures.read(of, is_color)
        };
        Self {
            texture: read(&paint.texture, true),
            normal: read(&paint.normal, false),
            material: StandardMaterial {
                base_color: Color::srgba(red, green, blue, alpha),
                flip_normal_map_y: true,
                perceptual_roughness: (1.0 - paint.gloss).clamp(0.12, 1.0),
                metallic: paint.metallic.clamp(0.0, 1.0),
                emissive: LinearRgba::new(glow_red, glow_green, glow_blue, 1.0),
                alpha_mode,
                double_sided: !is_opaque,
                cull_mode: is_opaque.then_some(Face::Back),
                ..default()
            },
        }
    }

    pub fn has_normal_map(&self) -> bool {
        self.normal.is_some()
    }

    pub fn add(
        self,
        images: &[Handle<Image>],
        materials: &mut Assets<StandardMaterial>,
    ) -> Handle<StandardMaterial> {
        let image = |texture: Option<usize>| texture.map(|texture| images[texture].clone());
        materials.add(StandardMaterial {
            base_color_texture: image(self.texture),
            normal_map_texture: image(self.normal),
            ..self.material
        })
    }
}

/// The floats of a file, in groups.
pub fn read_vectors<const N: usize>(file: &Path) -> io::Result<Vec<[f32; N]>> {
    let bytes = fs::read(file)?;
    let (words, _) = bytes.as_chunks();
    let floats: Vec<f32> = words.iter().map(|word| f32::from_le_bytes(*word)).collect();
    Ok(floats.as_chunks().0.to_vec())
}

/// Each vertex is a position, a normal and a place in the texture. `corners` are the vertices
/// of the triangles, three by three.
pub fn build_mesh(vertices: &[[f32; 8]], corners: Vec<u32>, has_normal_map: bool) -> Mesh {
    let positions: Vec<_> = vertices.iter().map(|v| [v[0], v[1], v[2]]).collect();
    let normals: Vec<_> = vertices.iter().map(|v| [v[3], v[4], v[5]]).collect();
    let uvs: Vec<_> = vertices.iter().map(|v| [v[6], v[7]]).collect();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_indices(Indices::U32(corners))
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    if has_normal_map {
        let _ = mesh.generate_tangents();
    }
    mesh
}

pub fn parse<T: DeserializeOwned>(text: &str) -> io::Result<T> {
    serde_json::from_str(text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
