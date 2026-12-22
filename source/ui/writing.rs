//! Text on flat sheets in the world: clocks and score boards on the walls, name tags and the
//! numbers of hits. The letters are those of the windows (`caption`).

use super::{
    caption::{Caption, Fonts, MoreFonts, Opacity, Picture, draw, fitting_size},
    menu::MenuFonts,
};
use bevy::{
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    light::{NotShadowCaster, NotShadowReceiver},
    prelude::*,
};
use std::ops::RangeInclusive;

/// Height of a line in the picture of a text, in pixels, for small and for large letters.
const SHARPNESS: RangeInclusive<f32> = 64.0..=128.0;
/// The same for a line that is one metre high.
const SHARPNESS_OF_A_METRE: f32 = 96.0;
/// Stands for letters that no font has, like in the original.
const MISSING: char = '□';

/// A text in the world. All sizes of the caption are in metres. The lines run along the x axis
/// of the entity, y points up and z towards the reader.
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

    /// Replaces the text by one of one colour. Nothing is drawn again if it is the same.
    pub fn set(writing: &mut Mut<Self>, text: &str, color: Color) {
        Caption::set(
            &mut writing.reborrow().map_unchanged(|it| &mut it.caption),
            text,
            color,
        );
    }
}

/// Draws a text as sharp as it is needed.
fn picture(fonts: &Fonts, caption: &Caption) -> Option<(Picture, f32)> {
    let size = fitting_size(fonts, caption)?;
    let (least, most) = SHARPNESS.into_inner();
    let pixels_per_metre = (SHARPNESS_OF_A_METRE * size).clamp(least, most) / size;
    Some((draw(fonts, caption, pixels_per_metre)?, pixels_per_metre))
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

type Sheet<'a> = (Entity, Ref<'a, Writing>, &'a Opacity);

fn draw_writings(
    mut commands: Commands,
    (menu, more): (Res<MenuFonts>, Res<MoreFonts>),
    writings: Query<Sheet>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (entity, writing, opacity) in &writings {
        if !writing.is_changed() && !more.is_changed() {
            continue;
        }
        if writing.caption.is_empty() {
            commands.entity(entity).remove::<Mesh3d>();
            continue;
        }
        let fonts = more.of(&menu, writing.caption.face);
        let drawn = picture(&fonts, &writing.caption)
            .or_else(|| picture(&fonts, &without_missing_letters(&fonts, &writing.caption)));
        let Some((picture, pixels_per_metre)) = drawn else {
            continue;
        };
        let size = picture.whole_size() / pixels_per_metre;
        let lower = Vec2::new(0.0, picture.step * writing.line as f32);
        let offset = -(writing.anchor * picture.size + lower) / pixels_per_metre;
        let mesh = Mesh::from(Rectangle::from_size(size)).translated_by(offset.extend(0.0));
        let mut image = picture.with_smaller_copies();
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            anisotropy_clamp: 8,
            address_mode_u: ImageAddressMode::ClampToEdge,
            address_mode_v: ImageAddressMode::ClampToEdge,
            ..ImageSamplerDescriptor::linear()
        });
        let material = StandardMaterial {
            base_color: Color::WHITE.with_alpha(opacity.0),
            base_color_texture: Some(images.add(image)),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            fog_enabled: false,
            cull_mode: None,
            ..default()
        };
        commands.entity(entity).insert((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(materials.add(material)),
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}

/// Changes how strong a text shows without drawing it again.
fn fade_writings(
    writings: Query<
        (&Opacity, &MeshMaterial3d<StandardMaterial>),
        (With<Writing>, Changed<Opacity>),
    >,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (opacity, material) in &writings {
        if let Some(mut material) = materials.get_mut(&material.0) {
            material.base_color.set_alpha(opacity.0);
        }
    }
}

/// Draws the texts, late in a frame, so that they show as soon as somebody has written them.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WritingSystems;

pub fn install(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (fade_writings, draw_writings)
            .chain()
            .in_set(WritingSystems)
            .before(TransformSystems::Propagate),
    );
}
