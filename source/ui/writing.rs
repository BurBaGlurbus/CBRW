//! Text on flat sheets in the world: clocks and score boards on the walls, name tags and the
//! numbers of hits. The letters are those of the windows (`caption`), but here the graphics
//! card draws them: each one is a rectangle with a piece of the picture of its font. So they
//! are sharp at every distance, and a new text costs next to nothing.

use super::{
    caption::{Caption, Face, Fonts, Layout, Letters, MoreFonts, Opacity, Stamp, lay_out},
    copies::numbers_with_smaller_copies,
    menu::MenuFonts,
};
use bevy::{
    asset::{AssetEventSystems, RenderAssetUsages, embedded_asset},
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology},
    pbr::{MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};
use std::collections::HashMap;

/// Stands for letters that no font has, like in the original.
const MISSING: char = '□';
/// Copies of the pictures of fonts, each half as large as the one before. In still smaller ones
/// the letters would run into each other.
const COPIES: u32 = 3;
/// Added to `u` for letters of the second picture, see the shader.
const OTHERS: f32 = 2.0;

/// A text in the world. All sizes of the caption are in metres. The lines run along the x axis
/// of the entity, y points up and z towards the reader. Shadows and bullets are left out.
#[derive(Component, Debug, Clone, PartialEq)]
#[require(Transform, Visibility, Opacity)]
pub struct Writing {
    pub caption: Caption,
    /// The point of the text that is at the place of the entity, in shares of its size and
    /// seen from its middle: (-0.5, 0.5) is the corner at the top left.
    pub anchor: Vec2,
    /// It stands so many lines lower.
    pub line: usize,
}

impl Writing {
    pub fn new(caption: Caption) -> Self {
        Self {
            caption,
            anchor: Vec2::ZERO,
            line: 0,
        }
    }

    /// Replaces the text but keeps its colour.
    pub fn set_text(writing: &mut Mut<Self>, text: &str) {
        let color = writing.caption.main_color();
        Self::set(writing, text, color);
    }

    /// Replaces the text by one of one colour. Nothing changes if it is the same.
    pub fn set(writing: &mut Mut<Self>, text: &str, color: Color) {
        Caption::set(
            &mut writing.reborrow().map_unchanged(|it| &mut it.caption),
            text,
            color,
        );
    }
}

/// Draws letters out of the pictures of their fonts ("TextMeshPro/Distance Field").
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, PartialEq)]
pub struct LetterMaterial {
    /// The distance in the pictures at which a letter ends.
    #[uniform(0)]
    edge: f32,
    #[uniform(0)]
    opacity: f32,
    #[texture(1)]
    #[sampler(2)]
    letters: Handle<Image>,
    /// The letters that the font itself lacks.
    #[texture(3)]
    others: Option<Handle<Image>>,
}

impl Material for LetterMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://CBRW/ui/writing.wesl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    /// From behind, a text shows as in a mirror.
    fn specialize(
        _: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The pictures of the fonts for the graphics card.
#[derive(Resource, Default)]
struct Pictures(HashMap<Face, Handle<Image>>);

impl Pictures {
    fn of(&mut self, letters: &Letters, images: &mut Assets<Image>) -> Handle<Image> {
        let picture = self.0.entry(letters.face).or_insert_with(|| {
            let distances = letters.distances();
            images.add(numbers_with_smaller_copies(
                distances,
                letters.size(),
                COPIES,
            ))
        });
        picture.clone()
    }
}

/// The text without the letters that no font has.
fn without_missing_letters(fonts: &Fonts, caption: &Caption) -> Caption {
    let mut caption = caption.clone();
    for (text, _) in &mut caption.spans {
        *text = text
            .chars()
            .map(|letter| match fonts.has(letter) {
                true => letter,
                false if fonts.has(MISSING) => MISSING,
                false => '?',
            })
            .collect();
    }
    caption
}

/// The rectangles of all letters.
fn sheet(writing: &Writing, layout: &Layout, stamps: &[Stamp]) -> Mesh {
    let lower = Vec2::new(0.0, layout.step * writing.line as f32);
    let middle = -(writing.anchor * layout.size + lower);
    let corner = middle + Vec2::new(-0.5, 0.5) * layout.size;
    let mut places = Vec::new();
    let mut sources = Vec::new();
    let mut colors = Vec::new();
    let mut corners = Vec::new();
    for (number, stamp) in stamps.iter().enumerate() {
        let Rect { min, max } = stamp.place;
        let source = stamp.source;
        let aside = if stamp.is_other { OTHERS } else { 0.0 };
        for (x, y, u, v) in [
            (min.x, min.y, source.min.x, source.min.y),
            (min.x, max.y, source.min.x, source.max.y),
            (max.x, max.y, source.max.x, source.max.y),
            (max.x, min.y, source.max.x, source.min.y),
        ] {
            places.push([corner.x + x, corner.y - y, 0.0]);
            sources.push([aside + u, v]);
            // The shader wants them as they are written.
            colors.push(stamp.color.to_srgba().to_f32_array());
        }
        let first = 4 * number as u32;
        corners.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, places)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, sources)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(corners))
}

type Sheet<'a> = (
    Entity,
    Ref<'a, Writing>,
    &'a Opacity,
    Option<&'a MeshMaterial3d<LetterMaterial>>,
);

fn draw_writings(
    mut commands: Commands,
    (menu, more): (Res<MenuFonts>, Res<MoreFonts>),
    writings: Query<Sheet>,
    mut pictures: ResMut<Pictures>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<LetterMaterial>>,
) {
    for (entity, writing, opacity, material) in &writings {
        if !writing.is_changed() && !more.is_changed() {
            continue;
        }
        let caption = &writing.caption;
        let fonts = more.of(&menu, caption.face);
        let layout = lay_out(&fonts, caption, 1.0)
            .or_else(|| lay_out(&fonts, &without_missing_letters(&fonts, caption), 1.0));
        let Some(layout) = layout else { continue };
        let stamps = layout.stamps(&fonts);
        let mut entity = commands.entity(entity);
        if stamps.is_empty() {
            entity.remove::<Mesh3d>();
            continue;
        }
        let others = fonts
            .others
            .filter(|_| stamps.iter().any(|stamp| stamp.is_other));
        let look = LetterMaterial {
            edge: caption.edge(),
            opacity: opacity.0,
            letters: pictures.of(&fonts.main, &mut images),
            others: others.map(|others| pictures.of(&others, &mut images)),
        };
        entity.insert((
            Mesh3d(meshes.add(sheet(&writing, &layout, &stamps))),
            NotShadowCaster,
            NotShadowReceiver,
        ));
        if material.and_then(|old| materials.get(&old.0)) != Some(&look) {
            entity.insert(MeshMaterial3d(materials.add(look)));
        }
    }
}

type Faded = (With<Writing>, Changed<Opacity>);

/// Changes how strong a text shows.
fn fade_writings(
    writings: Query<(&Opacity, &MeshMaterial3d<LetterMaterial>), Faded>,
    mut materials: ResMut<Assets<LetterMaterial>>,
) {
    for (opacity, material) in &writings {
        if let Some(mut material) = materials.get_mut(&material.0) {
            material.opacity = opacity.0;
        }
    }
}

/// Draws the texts, late in a frame, so that they show as soon as somebody has written them.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WritingSystems;

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "writing.wesl");
    app.add_plugins(MaterialPlugin::<LetterMaterial>::default())
        .init_resource::<Pictures>()
        .add_systems(
            PostUpdate,
            (fade_writings, draw_writings)
                .chain()
                .in_set(WritingSystems)
                .before(TransformSystems::Propagate)
                .before(AssetEventSystems),
        );
}
