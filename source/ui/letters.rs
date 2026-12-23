//! How the letters of the interface get into the picture. The graphics card draws each of them out of
//! the picture of its font, whose points tell how far the edge of the letter is. The original does the
//! same ("TextMeshPro/Distance Field"), and the numbers here are those of its shader and its
//! materials. So letters are as wide and as soft as there, stand exactly where they stand there and
//! not only on whole pixels, and a new text costs next to nothing.

use super::{
    canvas::LETTER,
    caption::{Face, Layout, Letters, Opacity, Source, Stamp},
    copies::numbers_with_smaller_copies,
    menu::UNITS,
    signs,
};
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    math::{Affine2, Mat2},
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp,
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        sync_world::MainEntityHashSet,
    },
    sprite::BorderRect,
    ui::{
        CalculatedClip, ComputedNode, ComputedStackIndex, ComputedUiRenderTargetInfo,
        ComputedUiTargetCamera, ResolvedBorderRadius, UiGlobalTransform,
    },
    ui_render::{
        ExtractedUiItem, ExtractedUiNode, ExtractedUiNodes, NodeType, RenderUiSystems, UiCameraMap,
        stack_z_offsets,
    },
};
use std::{collections::HashMap, f32::consts::SQRT_2};

/// Copies of the pictures of fonts for texts in the world, each half as large as the one before. In
/// still smaller ones the letters would run into each other. The interface only needs the first.
const COPIES: u32 = 3;

/// `<b>` in a font without bold letters of its own moves the edge outwards: a quarter of
/// `_WeightBold`, times `_ScaleRatioA`. This and the next three are in shares of the reach.
const BOLD: f32 = 0.75 / 4.0 * 0.8333;
/// `_ScaleRatioC`, by which everything about the black letters behind a text is made smaller.
const SHADE: f32 = 0.6771;
/// `_UnderlayOffsetX` 0.7 and `_UnderlayOffsetY` -0.7.
const SHADOW_OFFSET: f32 = 0.7 * SHADE;
/// `_UnderlayDilate` of the material with a rim, and the alpha of its `_UnderlayColor`.
const RIM_WIDTH: f32 = 0.6 * SHADE;
const RIM_STRENGTH: f32 = 0.502;
/// The piece of a picture for a letter goes so many points further than it has to
/// (`ShaderUtilities.GetPadding` `0x311820`).
const MARGIN: f32 = 1.25;

/// Black letters behind those of a text (`UNDERLAY_ON`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Shade {
    #[default]
    None,
    /// As large as these, but further to the right and down.
    Shadow,
    /// Half black, and larger than these.
    Rim,
}

/// How the letters of a text look, beside their size and colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Style {
    pub is_strong: bool,
    pub shade: Shade,
}

/// What the points of a picture tell: 0.5 at the edge of a letter, more within it.
struct Field {
    /// `_GradientScale`: so many points away from the edge it is 0 or 1.
    reach: f32,
    /// What the original's own picture reaches of that, for letters of the same size.
    share: f32,
}

/// The game brings the pictures of its fonts along.
const OWN: Field = Field {
    reach: 6.0,
    share: 1.0,
};
/// The game draws that of Liberation Sans while it runs, with a reach of 10 for letters of 86. Ours has
/// 5 for letters of 40 (`importers/unity_fonts.py`). All else comes from the material of the text
/// (`TMP_MaterialManager.GetFallbackMaterial` `0x501120`).
const OTHERS: Field = Field {
    reach: 5.0,
    share: (10.0 / 86.0) / (5.0 / 40.0),
};
const SIGNS: Field = Field {
    reach: signs::REACH,
    share: 1.0,
};
/// So many points of the game's own pictures the shadow of a letter is to its right and below it.
pub(super) const SHADOW_POINTS: f32 = SHADOW_OFFSET * OWN.reach;

impl Style {
    fn bold(self) -> f32 {
        if self.is_strong { BOLD } else { 0.0 }
    }

    /// What the points of the original's own pictures tell at the edge of a letter.
    pub fn edge(self) -> f32 {
        self.edge_in(&OWN)
    }

    fn edge_in(self, field: &Field) -> f32 {
        0.5 - 0.5 * field.share * self.bold()
    }

    /// How many points around a letter its piece of a picture takes along.
    pub fn border(self) -> f32 {
        let shade = match self.shade {
            Shade::None => 0.0,
            Shade::Shadow => SHADOW_OFFSET,
            Shade::Rim => RIM_WIDTH,
        };
        ((self.bold() + shade) * OWN.reach + MARGIN).min(OWN.reach)
    }
}

/// What the shader has to know about all letters that a text takes from one picture.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// What the points tell at the edge of a letter.
    edge: f32,
    /// By how much that has to grow, at least, from one unit to the next so that a letter ends within
    /// one step: the edge is as soft as the diagonal of a pixel is long.
    sharpness: f32,
    /// The edge of the black letters behind them, and how black these are.
    shade_edge: f32,
    shade_strength: f32,
    /// How much further to the right and down they stand, in shares of the picture.
    shade_offset: Vec2,
}

impl Look {
    /// `point` is how large a point of the picture is in units.
    fn new(style: Style, field: &Field, point: f32, picture: Vec2) -> Self {
        let edge = style.edge_in(field);
        let (wider, shade_strength, offset) = match style.shade {
            Shade::None => (0.0, 0.0, 0.0),
            Shade::Shadow => (0.0, 1.0, SHADOW_OFFSET),
            Shade::Rim => (RIM_WIDTH, RIM_STRENGTH, 0.0),
        };
        Self {
            edge,
            sharpness: SQRT_2 * field.reach * point,
            shade_edge: edge - 0.5 * field.share * wider,
            shade_strength,
            shade_offset: field.share * field.reach * offset / picture,
        }
    }
}

/// A letter and where it stands.
#[derive(Debug)]
struct Letter {
    /// In points of the picture.
    piece: Rect,
    /// In units, from the top left corner of the text.
    place: Rect,
    color: LinearRgba,
}

/// Letters that follow each other and come from the same picture.
#[derive(Debug)]
struct Run {
    picture: Handle<Image>,
    look: Look,
    letters: Vec<Letter>,
}

/// The letters of a text, ready to be drawn.
#[derive(Component, Debug, Default)]
pub struct Print(Vec<Run>);

/// The pictures of the fonts and of the signs, for the graphics card.
#[derive(Resource, Default)]
pub(super) struct Pictures {
    fonts: HashMap<Face, Handle<Image>>,
    signs: Option<Handle<Image>>,
}

impl Pictures {
    pub fn of(&mut self, letters: &Letters, images: &mut Assets<Image>) -> Handle<Image> {
        let picture = self.fonts.entry(letters.face).or_insert_with(|| {
            let distances = letters.distances();
            images.add(numbers_with_smaller_copies(
                distances,
                letters.size(),
                COPIES,
            ))
        });
        picture.clone()
    }

    fn of_signs(&mut self, images: &mut Assets<Image>) -> Handle<Image> {
        let picture = self.signs.get_or_insert_with(|| {
            let (size, distances) = signs::picture();
            images.add(picture_of_signs(size, distances))
        });
        picture.clone()
    }

    /// Gets a text ready whose places are in units.
    pub fn print(&mut self, layout: &Layout, style: Style, images: &mut Assets<Image>) -> Print {
        let stamps = layout.stamps(style.border());
        let runs = stamps.chunk_by(|one, next| one.from.is_same(&next.from));
        Print(runs.map(|run| self.run(run, style, images)).collect())
    }

    /// All of these stamps have the same picture.
    fn run(&mut self, stamps: &[Stamp], style: Style, images: &mut Assets<Image>) -> Run {
        let first = &stamps[0];
        let (picture, look) = match &first.from {
            Source::Font(letters) => {
                let field = match letters.face {
                    Face::Others => &OTHERS,
                    _ => &OWN,
                };
                let size = Vec2::splat(letters.size() as f32);
                let look = Look::new(style, field, first.point, size);
                (self.of(letters, images), look)
            }
            Source::Signs => {
                let look = Look::new(Style::default(), &SIGNS, first.point, Vec2::ONE);
                (self.of_signs(images), look)
            }
        };
        let letters = stamps.iter().map(|stamp| Letter {
            piece: stamp.piece,
            place: stamp.place,
            color: stamp.color.to_linear(),
        });
        Run {
            picture,
            look,
            letters: letters.collect(),
        }
    }
}

fn picture_of_signs([width, height]: [usize; 2], distances: Vec<u8>) -> Image {
    let size = Extent3d {
        width: width as u32,
        height: height as u32,
        depth_or_array_layers: 1,
    };
    let format = TextureFormat::R8Unorm;
    let usage = RenderAssetUsages::RENDER_WORLD;
    let mut image = Image::new(size, TextureDimension::D2, distances, format, usage);
    image.sampler = ImageSampler::linear();
    image
}

impl Letter {
    /// The letter for the shader (`canvas.wesl`), in a text whose units are so many pixels large.
    fn item(&self, look: &Look, sharpness: f32, unit: f32, opacity: f32) -> ExtractedUiItem {
        let scaling = unit * self.place.size() / self.piece.size();
        ExtractedUiItem::Node {
            color: self.color.with_alpha(self.color.alpha * opacity),
            // Bevy draws it in this size, and divides it by that of the whole picture.
            rect: Rect::from_corners(scaling * self.piece.min, scaling * self.piece.max),
            atlas_scaling: Some(scaling),
            flip_x: false,
            flip_y: false,
            border: BorderRect {
                min_inset: Vec2::new(look.edge, sharpness),
                max_inset: Vec2::new(look.shade_edge, look.shade_strength),
            },
            border_radius: ResolvedBorderRadius {
                top_left: look.shade_offset,
                ..ResolvedBorderRadius::ZERO
            },
            node_type: NodeType::Border(LETTER),
        }
    }
}

type Reprinted = Or<(Changed<Print>, Changed<Opacity>)>;

/// Bevy only looks at its own components to find out what has to be drawn anew.
fn notice_prints(mut texts: Query<&mut BackgroundColor, Reprinted>) {
    for mut background in &mut texts {
        background.set_changed();
    }
}

type Printed<'a> = (
    (&'a Print, &'a Opacity),
    (&'a ComputedNode, &'a UiGlobalTransform),
    &'a ComputedStackIndex,
    &'a InheritedVisibility,
    Option<&'a CalculatedClip>,
    (&'a ComputedUiTargetCamera, &'a ComputedUiRenderTargetInfo),
);

/// Hands the letters over to be drawn, like Bevy does it with those of its own texts.
fn extract_prints(
    mut commands: Commands,
    mut nodes: ResMut<ExtractedUiNodes>,
    prints: Extract<Query<Printed>>,
    cameras: Extract<UiCameraMap>,
) {
    let ExtractedUiNodes { uinodes, changed } = &mut *nodes;
    let changed: &MainEntityHashSet = changed;
    let mut cameras = cameras.get_mapper();
    for entity in changed {
        let Ok((text, place, layer, visibility, clip, target)) = prints.get(entity.entity()) else {
            continue;
        };
        let ((print, opacity), (node, transform), (camera, target)) = (text, place, target);
        if !visibility.get() || print.0.is_empty() || opacity.0 <= 0.0 {
            continue;
        }
        let Some(camera) = cameras.map(camera) else {
            continue;
        };
        let (_, parts) = uinodes
            .entry(*entity)
            .or_insert_with(|| (camera, default()));
        let unit = target.physical_size().y as f32 / UNITS;
        let transform = Affine2::from(transform);
        // Buttons grow under the mouse, and their letters stay as sharp as they are.
        let zoom = transform.matrix2.determinant().abs().sqrt();
        let corner = transform * Affine2::from_translation(-0.5 * node.size());
        for run in &print.0 {
            let sharpness = zoom * unit * run.look.sharpness;
            for letter in &run.letters {
                let middle = Affine2::from_translation(unit * letter.place.center());
                let part = ExtractedUiNode {
                    z_order: layer.0 as f32 + stack_z_offsets::TEXT,
                    image: run.picture.id(),
                    clip: clip.cloned(),
                    transform: corner * middle,
                    item: letter.item(&run.look, sharpness, unit, opacity.0),
                };
                parts.insert(commands.spawn_empty().id(), part);
            }
        }
    }
}

/// Letters of the system's fonts are pictures for whole pixels, and would get dim between two of them.
fn align_system_letters(mut nodes: ResMut<ExtractedUiNodes>) {
    let ExtractedUiNodes { uinodes, changed } = &mut *nodes;
    let changed: &MainEntityHashSet = changed;
    for entity in changed {
        let parts = uinodes.get_mut(entity);
        for part in parts.into_iter().flat_map(|(_, parts)| parts.values_mut()) {
            let is_text = matches!(part.item, ExtractedUiItem::Glyphs { .. });
            if is_text && part.transform.matrix2 == Mat2::IDENTITY {
                part.transform.translation = part.transform.translation.round();
            }
        }
    }
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<Pictures>().add_systems(
        PostUpdate,
        notice_prints.after(super::caption::CaptionSystems),
    );
    if let Some(drawing) = app.get_sub_app_mut(RenderApp) {
        drawing.add_systems(
            ExtractSchedule,
            (
                extract_prints.in_set(RenderUiSystems::ExtractText),
                align_system_letters
                    .after(RenderUiSystems::ExtractText)
                    .before(RenderUiSystems::ExtractDebug),
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::picture::studio::Studio;

    const SIZE: [u32; 2] = [48, 32];
    /// So many units are one pixel here.
    const PIXEL: f32 = UNITS / SIZE[1] as f32;
    /// How large the points of a font's picture are in these texts, in pixels.
    const POINT: f32 = 0.8;
    /// The picture has so many points in both directions, and in it is a letter as a box.
    const POINTS: usize = 48;
    const LETTER_BOX: Rect = Rect {
        min: Vec2::new(16.0, 12.0),
        max: Vec2::new(32.0, 36.0),
    };
    /// Where that begins on the screen, in pixels.
    const CORNER: Vec2 = Vec2::new(17.4, 6.3);
    /// What is behind it, from 0 to 1.
    const BEHIND: f32 = 0.4;
    const STRONG: Style = Style {
        is_strong: true,
        shade: Shade::None,
    };

    fn shaded(shade: Shade) -> Style {
        Style {
            is_strong: false,
            shade,
        }
    }

    /// How far a place is within a box.
    fn depth(place: Vec2, area: Rect) -> f32 {
        let depth = (place - area.min).min(area.max - place);
        depth.min_element()
    }

    /// The picture of that font.
    fn font() -> Image {
        let points = (0..POINTS).flat_map(|y| (0..POINTS).map(move |x| [x, y]));
        let distances = points.map(|point| {
            let place = Vec2::from(point.map(|at| at as f32 + 0.5));
            let distance = 0.5 + 0.5 * depth(place, LETTER_BOX) / OWN.reach;
            (255.0 * distance).round().clamp(0.0, 255.0) as u8
        });
        numbers_with_smaller_copies(distances.collect(), POINTS, 0)
    }

    /// A white text with that letter, so many times as large.
    fn print(picture: Handle<Image>, style: Style) -> Print {
        let point = POINT * PIXEL;
        let piece = LETTER_BOX.inflate(style.border());
        let place = |at: Vec2| PIXEL * CORNER + point * (at - LETTER_BOX.min);
        Print(vec![Run {
            picture,
            look: Look::new(style, &OWN, point, Vec2::splat(POINTS as f32)),
            letters: vec![Letter {
                piece,
                place: Rect::from_corners(place(piece.min), place(piece.max)),
                color: LinearRgba::WHITE,
            }],
        }])
    }

    /// How much of a pixel something covers whose edge is so many pixels away.
    fn cover(depth: f32) -> f32 {
        (0.5 + depth / SQRT_2).clamp(0.0, 1.0)
    }

    /// Compares a row and a column of a picture with what they should be, from 0 to 1. At the corners
    /// of the letter the points of its picture are too far apart for exact numbers.
    #[track_caller]
    fn compare(studio: &mut Studio, expected: impl Fn(Vec2) -> f32) {
        // The picture of the font has only 255 steps.
        const ERROR: f32 = 4.0 / 255.0;
        for (number, pixel) in studio.look().into_iter().enumerate() {
            let place = [number as u32 % SIZE[0], number as u32 / SIZE[0]];
            if place[0] != SIZE[0] / 2 && place[1] != SIZE[1] / 2 {
                continue;
            }
            let expected = expected(Vec2::from(place.map(|at| at as f32 + 0.5)));
            let found = pixel[0];
            assert!(
                (found - expected).abs() < ERROR,
                "{place:?}: {found} should be {expected}"
            );
        }
    }

    fn studio() -> Studio {
        let mut studio = Studio::new(SIZE, default());
        studio.hang(&[[BEHIND, BEHIND, BEHIND, 1.0]; (SIZE[0] * SIZE[1]) as usize]);
        studio
    }

    /// Where the letter is on the screen, if its edge lies so many points further out.
    fn seen(wider: f32) -> Rect {
        let size = POINT * LETTER_BOX.size();
        Rect::from_corners(CORNER, CORNER + size).inflate(POINT * wider)
    }

    fn mix(behind: f32, front: f32, share: f32) -> f32 {
        behind + share * (front - behind)
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn letters_are_as_wide_and_soft_as_in_the_original() {
        let mut studio = studio();
        let font = studio.keep(font());
        // `<b>` moves the edge by 0.9375 points.
        for (style, wider) in [(Style::default(), 0.0), (STRONG, 6.0 * BOLD)] {
            let print = print(font.clone(), style);
            let text = studio.cover((Node::default(), print, Opacity(1.0)));
            compare(&mut studio, |place| {
                mix(BEHIND, 1.0, cover(depth(place, seen(wider))))
            });
            studio.change(text, Opacity(0.4));
            compare(&mut studio, |place| {
                mix(BEHIND, 1.0, 0.4 * cover(depth(place, seen(wider))))
            });
            studio.remove(text);
        }
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn black_letters_are_behind_those_with_a_shadow_or_a_rim() {
        let mut studio = studio();
        let font = studio.keep(font());
        for (shade, wider, aside, strength) in [
            (Shade::Shadow, 0.0, POINT * SHADOW_POINTS, 1.0),
            (Shade::Rim, 6.0 * RIM_WIDTH, 0.0, RIM_STRENGTH),
        ] {
            let print = print(font.clone(), shaded(shade));
            let text = studio.cover((Node::default(), print, Opacity(1.0)));
            compare(&mut studio, |place| {
                let black = depth(place - aside, seen(wider));
                let behind = mix(BEHIND, 0.0, strength * cover(black));
                mix(behind, 1.0, cover(depth(place, seen(0.0))))
            });
            studio.remove(text);
        }
    }

    /// A button grows under the mouse. Its letters do not get softer.
    #[test]
    #[ignore = "needs a graphics card"]
    fn larger_letters_are_as_sharp_as_small_ones() {
        const ZOOM: f32 = 1.25;
        let mut studio = studio();
        let font = studio.keep(font());
        let print = print(font, Style::default());
        let zoom = UiTransform::from_scale(Vec2::splat(ZOOM));
        studio.cover((Node::default(), print, Opacity(1.0), zoom));
        let larger = Rect {
            min: ZOOM * seen(0.0).min,
            max: ZOOM * seen(0.0).max,
        };
        compare(&mut studio, |place| {
            mix(BEHIND, 1.0, cover(depth(place, larger)))
        });
    }

    /// Numbers of the original's materials for its own fonts, and for that which it draws itself.
    #[test]
    fn letters_look_alike_in_both_kinds_of_pictures() {
        let near = |found: f32, expected: f32| {
            assert!((found - expected).abs() < 1e-3, "{found}, {expected}");
        };
        near(STRONG.edge(), 0.4219);
        near(STRONG.edge_in(&OTHERS), 0.4273);
        let look = |shade, field| Look::new(shaded(shade), field, 1.0, Vec2::ONE);
        near(look(Shade::Rim, &OWN).shade_edge, 0.2969);
        near(look(Shade::Rim, &OTHERS).shade_edge, 0.3111);
        near(look(Shade::Shadow, &OWN).shade_offset.x, 2.844);
        near(look(Shade::Shadow, &OTHERS).shade_offset.y, 2.204);
        for (style, border) in [
            (Style::default(), 1.25),
            (STRONG, 2.1875),
            (shaded(Shade::Shadow), 4.094),
            (shaded(Shade::Rim), 3.6875),
            (
                Style {
                    is_strong: true,
                    shade: Shade::Shadow,
                },
                5.0313,
            ),
        ] {
            near(style.border(), border);
        }
    }
}
