//! Materials, textures and meshes as the importers write them. Maps and figures share them.

use super::shield::ShieldMaterial;
use bevy::{
    asset::RenderAssetUsages,
    ecs::system::SystemParam,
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
    /// It is as bright as its colour, whatever light there is.
    #[serde(default)]
    unlit: bool,
    /// Only walls of light have this second colour.
    #[serde(default)]
    edge: Option<[f32; 3]>,
    texture: Option<(String, u32, u32)>,
    normal: Option<(String, u32, u32)>,
}

/// What a surface does with the colours of its corners, and with what is behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// Light reaches it. Unity's standard shader does not know the colours of corners.
    Lit,
    Blend,
    /// Lets through what the square of its opacity leaves.
    Veil,
    Add,
}

/// The original mixes colours as they are written (`m_ActiveColorSpace` is gamma), but Bevy
/// mixes light.
const GAMMA: f32 = 2.2;

impl Cover {
    /// The light and the opacity with which a colour gives the original's result over black
    /// and over white.
    pub fn tint(self, color: Vec4) -> [f32; 4] {
        let alpha = color.w;
        let added = color.truncate() * alpha;
        let light = added.powf(GAMMA);
        let kept = match self {
            Self::Lit => return [1.0; 4],
            Self::Add => return light.extend(1.0).to_array(),
            Self::Blend => 1.0 - alpha,
            Self::Veil => 1.0 - alpha * alpha,
        };
        let over_white = (added + kept).min(Vec3::ONE).powf(GAMMA);
        let strength = (1.0 + light - over_white).element_sum() / 3.0;
        (light / strength.max(1e-6)).extend(strength).to_array()
    }
}

/// A material in the world.
#[derive(Debug, Clone)]
pub enum Coat {
    Plain(Handle<StandardMaterial>),
    Light(Handle<ShieldMaterial>),
}

impl Coat {
    pub fn put_on(&self, mesh: &mut EntityCommands) {
        match self {
            Self::Plain(material) => mesh.insert(MeshMaterial3d(material.clone())),
            Self::Light(material) => mesh.insert(MeshMaterial3d(material.clone())),
        };
    }
}

/// A material that is ready to be used.
pub struct Surface {
    pub coat: Coat,
    pub cover: Cover,
}

/// Where materials are kept.
#[derive(SystemParam)]
pub struct Paints<'w> {
    pub plain: ResMut<'w, Assets<StandardMaterial>>,
    light: ResMut<'w, Assets<ShieldMaterial>>,
}

/// A material whose textures are still numbers.
pub struct Look {
    material: StandardMaterial,
    cover: Cover,
    /// The two colours of a wall of light.
    shield: Option<[Vec4; 2]>,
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
        let (alpha_mode, cover) = match paint.alpha_mode.as_str() {
            "blend" => (AlphaMode::Blend, Cover::Blend),
            "veil" => (AlphaMode::Blend, Cover::Veil),
            "add" => (AlphaMode::Add, Cover::Add),
            "mask" => (AlphaMode::Mask(0.5), Cover::Lit),
            _ => (AlphaMode::Opaque, Cover::Lit),
        };
        let is_opaque = alpha_mode == AlphaMode::Opaque;
        let mut read = |of: &Option<_>, is_color| {
            let of = of.as_ref()?;
            textures.read(of, is_color)
        };
        let shield = paint.edge.map(|[r, g, b]| {
            let color = Vec4::new(red, green, blue, 1.0);
            [color, Vec4::new(r, g, b, 1.0)]
        });
        Self {
            texture: read(&paint.texture, shield.is_none()),
            normal: read(&paint.normal, false),
            cover: if paint.unlit { cover } else { Cover::Lit },
            shield,
            material: StandardMaterial {
                unlit: paint.unlit,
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

    pub fn cover(&self) -> Cover {
        self.cover
    }

    pub fn add(self, images: &[Handle<Image>], paints: &mut Paints) -> Coat {
        let image = |texture: Option<usize>| texture.map(|texture| images[texture].clone());
        let texture = image(self.texture);
        if let Some([color, rim]) = self.shield {
            return Coat::Light(paints.light.add(ShieldMaterial {
                color,
                rim,
                pattern: texture,
            }));
        }
        Coat::Plain(paints.plain.add(StandardMaterial {
            base_color_texture: texture,
            normal_map_texture: image(self.normal),
            ..self.material
        }))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left of a grey behind a surface, both as they are written.
    fn over(behind: f32, tint: [f32; 4]) -> f32 {
        let [light, .., alpha] = tint;
        (light * alpha + behind.powf(GAMMA) * (1.0 - alpha)).powf(1.0 / GAMMA)
    }

    #[test]
    fn colours_mix_as_they_are_written() {
        for (shade, alpha) in [(1.0, 0.5), (0.3, 0.8), (0.0, 0.4), (0.7, 1.0)] {
            let color = Vec3::splat(shade).extend(alpha);
            let kept = [
                (Cover::Blend, 1.0 - alpha),
                (Cover::Veil, 1.0 - alpha * alpha),
            ];
            for (cover, kept) in kept {
                for behind in [0.0, 1.0] {
                    let expected = (shade * alpha + behind * kept).min(1.0);
                    let found = over(behind, cover.tint(color));
                    assert!(
                        (found - expected).abs() < 1e-3,
                        "{color} over {behind}: {found}"
                    );
                }
            }
        }
        assert_eq!(Cover::Lit.tint(Vec4::ZERO), [1.0; 4]);
        assert_eq!(Cover::Add.tint(Vec4::ONE), [1.0; 4]);
    }
}
