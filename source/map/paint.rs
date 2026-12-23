//! Materials, textures and meshes as the importers write them. Maps and figures share them.

use super::{
    glass::{GlassMaterial, OwnNormals},
    shield::ShieldMaterial,
};
use crate::ui::copies::with_smaller_copies;
use bevy::{
    asset::RenderAssetUsages,
    ecs::system::SystemParam,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
    render::render_resource::{Face, TextureFormat},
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
    /// How much of the relief in `normal` there is.
    bump: f32,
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
pub const GAMMA: f32 = 2.2;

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
    Glass(Handle<GlassMaterial>),
    Light(Handle<ShieldMaterial>),
}

impl Coat {
    pub fn put_on(&self, mesh: &mut EntityCommands) {
        match self {
            Self::Plain(material) => mesh.insert(MeshMaterial3d(material.clone())),
            Self::Glass(material) => mesh.insert(MeshMaterial3d(material.clone())),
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
    glass: ResMut<'w, Assets<GlassMaterial>>,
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

/// What the pixels of a texture say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Content {
    Color,
    Numbers,
    /// Where a surface looks, with the bits of its [`Paint::bump`].
    Relief(u32),
}

/// Unity only keeps how far a surface leans to the right (in the alpha, while the red is 1) and
/// upwards (in the green). Bevy wants the whole direction. `UnpackScaleNormal` of Unity's
/// shaders does the same for every pixel on the screen.
fn unpack_relief(pixels: &mut [u8], strength: f32) {
    for pixel in pixels.as_chunks_mut().0 {
        let [red, green, _, alpha] = pixel.map(|part| f32::from(part) / 255.0);
        let lean = (Vec2::new(red * alpha, green) * 2.0 - 1.0) * strength;
        let ahead = (1.0 - lean.length_squared()).max(0.0).sqrt();
        let way = (lean.extend(ahead).normalize() + 1.0) * 127.5;
        let [x, y, z] = way.round().to_array().map(|part| part as u8);
        *pixel = [x, y, z, 255];
    }
}

/// `_Glossiness` of Unity's standard shader, seen from the other side.
pub fn roughness(gloss: f32) -> f32 {
    (1.0 - gloss).clamp(0.12, 1.0)
}

/// Reads textures. Several surfaces share them.
pub struct Textures {
    root: PathBuf,
    pub images: Vec<Image>,
    known: HashMap<(String, Content), Option<usize>>,
}

impl Textures {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            images: Vec::new(),
            known: HashMap::new(),
        }
    }

    fn read(&mut self, of: &(String, u32, u32), content: Content) -> Option<usize> {
        let (name, width, height) = of;
        let (root, images) = (&self.root, &mut self.images);
        let entry = self.known.entry((name.clone(), content));
        *entry.or_insert_with(|| {
            let mut pixels = fs::read(root.join(format!("{name}.rgba"))).ok()?;
            if pixels.len() != 4 * (*width as usize) * (*height as usize) {
                return None;
            }
            if let Content::Relief(strength) = content {
                unpack_relief(&mut pixels, f32::from_bits(strength));
            }
            let format = if content == Content::Color {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            };
            // The original has smaller copies of these textures too. Its quality level "Very Low"
            // switches anisotropic filters off.
            let mut image = with_smaller_copies(pixels, *width, *height);
            image.texture_descriptor.format = format;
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
        let mut read = |of: &Option<_>, content| {
            let of = of.as_ref()?;
            textures.read(of, content)
        };
        let shield = paint.edge.map(|[r, g, b]| {
            let color = Vec4::new(red, green, blue, 1.0);
            [color, Vec4::new(r, g, b, 1.0)]
        });
        let content = if shield.is_some() {
            Content::Numbers
        } else {
            Content::Color
        };
        Self {
            texture: read(&paint.texture, content),
            normal: read(&paint.normal, Content::Relief(paint.bump.to_bits())),
            cover: if paint.unlit { cover } else { Cover::Lit },
            shield,
            material: StandardMaterial {
                unlit: paint.unlit,
                base_color: Color::srgba(red, green, blue, alpha),
                flip_normal_map_y: true,
                perceptual_roughness: roughness(paint.gloss),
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
        let material = StandardMaterial {
            base_color_texture: texture,
            normal_map_texture: image(self.normal),
            ..self.material
        };
        let is_translucent = matches!(material.alpha_mode, AlphaMode::Blend | AlphaMode::Add);
        if is_translucent && !material.unlit {
            return Coat::Glass(paints.glass.add(GlassMaterial {
                base: material,
                extension: OwnNormals {},
            }));
        }
        Coat::Plain(paints.plain.add(material))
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

    #[test]
    fn a_relief_becomes_directions() {
        // As the game keeps them: flat, leaning to the right, leaning up, and a steep one.
        let packed = [
            [255, 128, 128, 128],
            [255, 128, 128, 204],
            [255, 204, 204, 128],
            [255, 255, 255, 255],
        ];
        let directions = |strength| {
            let mut pixels = packed.as_flattened().to_vec();
            unpack_relief(&mut pixels, strength);
            let (pixels, _) = pixels.as_chunks::<4>();
            let way = |&[x, y, z, _]: &[u8; 4]| Vec3::from([x, y, z].map(f32::from)) / 127.5 - 1.0;
            pixels.iter().map(way).collect::<Vec<_>>()
        };
        let slope = Vec2::splat(0.5f32.sqrt());
        for (strength, expected) in [
            (
                1.0,
                [
                    Vec3::Z,
                    Vec3::new(0.6, 0.0, 0.8),
                    Vec3::new(0.0, 0.6, 0.8),
                    slope.extend(0.0),
                ],
            ),
            (0.0, [Vec3::Z; 4]),
        ] {
            for (found, expected) in directions(strength).into_iter().zip(expected) {
                assert!(
                    found.distance(expected) < 0.01,
                    "{found} instead of {expected}"
                );
            }
        }
    }
}
