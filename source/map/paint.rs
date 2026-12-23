//! Materials, textures and meshes as the importers write them. Maps and figures share them.

use super::{
    shield::ShieldMaterial,
    water::{Liquid, WaterMaterial},
};
use crate::{
    light::{LitMaterial, Mix, Shine},
    ui::copies::texture_with_smaller_copies,
};
use bevy::{
    asset::RenderAssetUsages,
    ecs::system::SystemParam,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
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

/// The name, the width and the height of a texture.
type Picture = (String, u32, u32);

/// Colour and texture of a surface, with the numbers of Unity's shader "Standard".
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
    /// What only water and lava have. The texture is their foam.
    #[serde(default)]
    liquid: Option<Liquid>,
    texture: Option<Picture>,
    /// The texture has no smaller copies and does not repeat.
    #[serde(default)]
    is_sprite: bool,
    normal: Option<Picture>,
    /// How much of the relief in `normal` there is.
    bump: f32,
    /// What it reflects from the front, if its shader does not work that out from the metal.
    #[serde(default)]
    specular: Option<Vec3>,
    /// Suns leave no bright spot on it.
    #[serde(default)]
    is_dull: bool,
    /// Where it is metal (red) and how smooth it is (alpha), instead of the numbers.
    #[serde(default)]
    sheen: Option<Picture>,
    /// How much of the ambient light arrives, and how much that counts.
    #[serde(default)]
    occlusion: Option<(Picture, f32)>,
    /// How high it is, and how far the texture seems to go into it.
    #[serde(default)]
    height: Option<(Picture, f32)>,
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

impl Cover {
    /// The colour of a corner for `standard.wesl`, which does the mixing.
    pub fn tint(self, color: Vec4) -> [f32; 4] {
        match self {
            Self::Lit => [1.0; 4],
            _ => color.to_array(),
        }
    }
}

/// A material in the world.
#[derive(Debug, Clone)]
pub enum Coat {
    Plain(Handle<LitMaterial>),
    Light(Handle<ShieldMaterial>),
    Water(Handle<WaterMaterial>),
}

impl Coat {
    pub fn put_on(&self, mesh: &mut EntityCommands) {
        match self {
            Self::Plain(material) => mesh.insert(MeshMaterial3d(material.clone())),
            Self::Light(material) => mesh.insert(MeshMaterial3d(material.clone())),
            Self::Water(material) => mesh.insert(MeshMaterial3d(material.clone())),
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
    pub plain: ResMut<'w, Assets<LitMaterial>>,
    light: ResMut<'w, Assets<ShieldMaterial>>,
    water: ResMut<'w, Assets<WaterMaterial>>,
}

/// A material whose textures are still numbers.
pub struct Look {
    material: LitMaterial,
    cover: Cover,
    /// The two colours of a wall of light.
    shield: Option<[Vec4; 2]>,
    liquid: Option<Liquid>,
    texture: Option<usize>,
    normal: Option<usize>,
    sheen: Option<usize>,
    occlusion: Option<usize>,
    height: Option<usize>,
}

/// What the pixels of a texture say. None of them are turned into light, because the original
/// mixes neighbours and makes smaller copies of them as they are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Content {
    /// A colour, or up to four numbers.
    Whole,
    /// A colour that is always read from the texture as it is.
    Sprite,
    /// Where a surface looks.
    Relief,
    /// Only the green of the original, which has a file of its own.
    Green,
}

impl Content {
    fn read(self, root: &Path, (name, width, height): &Picture) -> Option<Image> {
        let (ending, channels) = match self {
            Self::Whole | Self::Sprite | Self::Relief => ("rgba", 4),
            Self::Green => ("green", 1),
        };
        let size = [*width, *height];
        let pixels = fs::read(root.join(format!("{name}.{ending}"))).ok()?;
        if pixels.len() != channels * size.map(|side| side as usize).iter().product::<usize>() {
            return None;
        }
        Some(match self {
            Self::Whole => {
                texture_with_smaller_copies::<4>(pixels, size, TextureFormat::Rgba8Unorm)
            }
            Self::Sprite => Image::new(
                Extent3d {
                    width: *width,
                    height: *height,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                pixels,
                TextureFormat::Rgba8Unorm,
                RenderAssetUsages::RENDER_WORLD,
            ),
            Self::Relief => {
                let leaning = unpack_relief(&pixels);
                texture_with_smaller_copies::<2>(leaning, size, TextureFormat::Rg8Unorm)
            }
            Self::Green => texture_with_smaller_copies::<1>(pixels, size, TextureFormat::R8Unorm),
        })
    }
}

/// How the original reads the textures of surfaces. All of them are "Bilinear", which never mixes
/// two of the smaller copies. Its quality level "Very Low" switches anisotropic filters off, and the
/// usual "Texture Resolution" leaves the largest copy out
/// (`CurrentSettings.UpdateTextureQuality` `0x1053630`).
fn sampler(content: Content) -> ImageSampler {
    let beyond = match content {
        Content::Sprite => ImageAddressMode::ClampToEdge,
        _ => ImageAddressMode::Repeat,
    };
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: beyond,
        address_mode_v: beyond,
        mipmap_filter: ImageFilterMode::Nearest,
        lod_min_clamp: 1.0,
        ..ImageSamplerDescriptor::linear()
    })
}

/// Unity only keeps how far a surface leans to the right (in the alpha, while the red is 1) and
/// upwards (in the green), as `UnpackScaleNormal` of its shaders reads it.
fn unpack_relief(pixels: &[u8]) -> Vec<u8> {
    let (pixels, _) = pixels.as_chunks();
    let leaning = pixels.iter().flat_map(|&[red, green, _, alpha]| {
        let right = (u32::from(red) * u32::from(alpha) + 127) / 255;
        [right as u8, green]
    });
    leaning.collect()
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

    fn read(&mut self, of: &Picture, content: Content) -> Option<usize> {
        let (root, images) = (&self.root, &mut self.images);
        let entry = self.known.entry((of.0.clone(), content));
        *entry.or_insert_with(|| {
            let mut image = content.read(root, of)?;
            image.sampler = sampler(content);
            images.push(image);
            Some(images.len() - 1)
        })
    }
}

impl Look {
    pub fn new(paint: &Paint, textures: &mut Textures) -> Self {
        let [red, green, blue, alpha] = paint.color;
        let [glow_red, glow_green, glow_blue] = paint.glow;
        let (alpha_mode, mix, cover) = match paint.alpha_mode.as_str() {
            "glass" => (AlphaMode::Premultiplied, Mix::Glass, Cover::Blend),
            "blend" => (AlphaMode::Premultiplied, Mix::Blend, Cover::Blend),
            "veil" => (AlphaMode::Premultiplied, Mix::Veil, Cover::Veil),
            "add" => (AlphaMode::Premultiplied, Mix::Add, Cover::Add),
            "mask" => (AlphaMode::Mask(0.5), Mix::Solid, Cover::Lit),
            _ => (AlphaMode::Opaque, Mix::Solid, Cover::Lit),
        };
        let mut read = |of: Option<&Picture>, content| textures.read(of?, content);
        let shield = paint.edge.map(|[r, g, b]| {
            let color = Vec4::new(red, green, blue, 1.0);
            [color, Vec4::new(r, g, b, 1.0)]
        });
        let base = StandardMaterial {
            unlit: paint.unlit,
            base_color: Color::srgba(red, green, blue, alpha),
            flip_normal_map_y: true,
            perceptual_roughness: 1.0 - paint.gloss,
            metallic: paint.metallic,
            emissive: LinearRgba::new(glow_red, glow_green, glow_blue, 1.0),
            alpha_mode,
            // "Standard" never shows the back of a surface.
            cull_mode: (!paint.unlit).then_some(Face::Back),
            ..default()
        };
        let color = match paint.is_sprite {
            true => Content::Sprite,
            false => Content::Whole,
        };
        let strength = |of: &Option<(Picture, f32)>| of.as_ref().map_or(0.0, |of| of.1);
        let extension = Shine {
            specular: paint.specular,
            is_dull: paint.is_dull,
            mix,
            relief: paint.bump,
            occlusion: strength(&paint.occlusion),
            height: strength(&paint.height),
            ..default()
        };
        Self {
            texture: read(paint.texture.as_ref(), color),
            normal: read(paint.normal.as_ref(), Content::Relief),
            sheen: read(paint.sheen.as_ref(), Content::Whole),
            occlusion: read(paint.occlusion.as_ref().map(|of| &of.0), Content::Green),
            height: read(paint.height.as_ref().map(|of| &of.0), Content::Green),
            cover: if paint.unlit { cover } else { Cover::Lit },
            shield,
            liquid: paint.liquid.clone(),
            material: LitMaterial { base, extension },
        }
    }

    /// Whether its shader has to know where its textures go to the right and upwards.
    pub fn needs_tangents(&self) -> bool {
        self.normal.is_some() || self.height.is_some()
    }

    pub fn cover(&self) -> Cover {
        self.cover
    }

    pub fn hide_from_lamps(&mut self) {
        self.material.extension.hide_from_lamps();
    }

    pub fn add(self, images: &[Handle<Image>], paints: &mut Paints) -> Coat {
        let image = |texture: Option<usize>| texture.map(|texture| images[texture].clone());
        let texture = image(self.texture);
        if let Some([color, rim]) = self.shield {
            return Coat::Light(paints.light.add(ShieldMaterial::new(color, rim, texture)));
        }
        if let Some(liquid) = self.liquid {
            return Coat::Water(paints.water.add(WaterMaterial::new(liquid, texture)));
        }
        let mut material = self.material;
        material.base = StandardMaterial {
            base_color_texture: texture,
            normal_map_texture: image(self.normal),
            metallic_roughness_texture: image(self.sheen),
            occlusion_texture: image(self.occlusion),
            depth_map: image(self.height),
            ..material.base
        };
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
pub fn build_mesh(vertices: &[[f32; 8]], corners: Vec<u32>, needs_tangents: bool) -> Mesh {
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
    if needs_tangents {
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

    #[test]
    fn a_relief_says_how_far_a_surface_leans() {
        // As the game keeps them: leaning to the right, leaning up, and one of another kind,
        // which has the right in its red.
        let packed = [
            [255, 128, 128, 204],
            [255, 204, 204, 128],
            [64, 32, 255, 255],
        ];
        let leaning = unpack_relief(packed.as_flattened());
        assert_eq!(leaning, [204, 128, 128, 204, 64, 32]);
    }

    #[test]
    fn textures_are_half_as_fine_and_repeat_unless_they_are_signs() {
        let descriptor = |content| match sampler(content) {
            ImageSampler::Descriptor(descriptor) => descriptor,
            ImageSampler::Default => ImageSamplerDescriptor::default(),
        };
        let [wall, sign] = [Content::Whole, Content::Sprite].map(descriptor);
        // Coarser copies are never mixed with finer ones.
        assert_eq!(
            (wall.lod_min_clamp, wall.mipmap_filter),
            (1.0, ImageFilterMode::Nearest)
        );
        assert_eq!(wall.address_mode_u, ImageAddressMode::Repeat);
        assert_eq!(sign.address_mode_v, ImageAddressMode::ClampToEdge);
    }

    fn paint(rest: &str) -> Paint {
        let usual = r#""color":[1,1,1,0.5],"glow":[0,0,0.5],"gloss":0.25,"metallic":0,"bump":1,
            "texture":null,"normal":null"#;
        serde_json::from_str(&format!("{{{usual},{rest}}}")).unwrap()
    }

    #[test]
    fn a_paint_becomes_a_surface_of_the_original() {
        let mut textures = Textures::new(PathBuf::new());
        let look = |rest| Look::new(&paint(rest), &mut Textures::new(PathBuf::new()));
        let glass = look(r#""alpha_mode":"glass","specular":[0.5,0,0],"is_dull":true"#);
        let LitMaterial { base, extension } = &glass.material;
        assert_eq!(base.alpha_mode, AlphaMode::Premultiplied);
        assert_eq!(base.cull_mode, Some(Face::Back));
        assert_eq!((base.perceptual_roughness, base.emissive.blue), (0.75, 0.5));
        assert_eq!((extension.mix, glass.cover), (Mix::Glass, Cover::Lit));
        assert_eq!(
            (extension.specular, extension.is_dull),
            (Some(Vec3::X * 0.5), true)
        );
        let sprite = look(r#""alpha_mode":"blend","unlit":true"#);
        assert_eq!(sprite.material.base.cull_mode, None);
        assert_eq!(
            (sprite.material.extension.mix, sprite.cover),
            (Mix::Blend, Cover::Blend)
        );
        // Only what is lit ignores the colours of corners.
        assert_eq!(glass.cover.tint(Vec4::ZERO), [1.0; 4]);
        assert_eq!(sprite.cover.tint(Vec4::ZERO), [0.0; 4]);

        // A file that is not there is no reason to give up the strength of a map.
        let deep = paint(r#""alpha_mode":"opaque","height":[["none",4,4],0.02]"#);
        let deep = Look::new(&deep, &mut textures);
        assert!(textures.images.is_empty() && !deep.needs_tangents());
        assert_eq!(deep.material.extension.height, 0.02);
        assert_eq!(deep.material.base.alpha_mode, AlphaMode::Opaque);
    }
}
