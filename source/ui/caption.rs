//! Text in the game's own letters (`TextMeshProUGUI`). Those fonts are pictures of the ASCII
//! letters, so a text with any other letter, for example a player's name, falls back to a
//! font of the system.

use super::menu::{FontData, GlyphInfo, MenuFonts, sample_sdf, unit};
use bevy::{
    asset::RenderAssetUsages,
    picking::Pickable,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    text::{FontSource, FontWeight, LineBreak},
    window::PrimaryWindow,
};
use std::{collections::HashMap, ops::Range};

/// Pixels around the letters of a picture, for the shadow and soft edges.
const BORDER: f32 = 8.0;
/// Arial's letters are wider than Roboto's.
const SYSTEM_FONT_SHARE: f32 = 0.94;
/// The descriptions of the modes are lists. The sign in front of each line comes from a font
/// that has no picture, so it is drawn as a disc: its step, radius and height, in font sizes.
const BULLET: char = '•';
const BULLET_ADVANCE: f32 = 0.34;
const BULLET_RADIUS: f32 = 0.105;
const BULLET_HEIGHT: f32 = 0.3;

/// The letters of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Face {
    Regular,
    #[default]
    Bold,
    Italic,
    Light,
    Black,
    /// Atkinson Hyperlegible, the names of items.
    Item,
    /// Share Tech Mono, clocks.
    Digits,
}

/// The fonts that the main menu does not have. Until they are there, the text is bold.
#[derive(Resource, Default)]
pub struct MoreFonts(pub HashMap<Face, (FontData, Vec<u8>)>);

impl MoreFonts {
    fn of<'a>(&'a self, menu: &'a MenuFonts, face: Face) -> (&'a FontData, &'a [u8]) {
        match self.0.get(&face) {
            Some((font, atlas)) => (font, atlas),
            None if face == Face::Italic => (&menu.italic, &menu.italic_atlas),
            None if face == Face::Light => self.of(menu, Face::Regular),
            None => (&menu.bold, &menu.bold_atlas),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Left,
    Middle,
    Right,
}

/// How much room a text may take, in units.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Room {
    #[default]
    Free,
    /// Longer lines break here, and the text always takes the whole width.
    Lines { width: f32 },
    /// A longer line gets smaller letters, down to this size.
    Fit { width: f32, smallest: f32 },
    /// Longer lines break, and too many lines get smaller letters.
    Block { box_size: Vec2, smallest: f32 },
}

/// One or more lines of text of the interface. Its node takes the size of the text.
#[derive(Component, Debug, Clone, PartialEq)]
#[require(Node, Visibility, Opacity, Pickable = Pickable::IGNORE)]
pub struct Caption {
    pub spans: Vec<(String, Color)>,
    /// The original's font size, in units of its 1080 lines high canvas.
    pub size: f32,
    face: Face,
    side: Side,
    room: Room,
    shadow: bool,
}

/// `1.0` shows a text as it is, `0.0` not at all.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Opacity(pub f32);

impl Default for Opacity {
    fn default() -> Self {
        Self(1.0)
    }
}

impl Caption {
    pub fn new(text: impl Into<String>, size: f32, color: Color) -> Self {
        Self::spans([(text.into(), color)], size)
    }

    /// A text of several colours.
    pub fn spans(spans: impl IntoIterator<Item = (String, Color)>, size: f32) -> Self {
        Self {
            spans: spans.into_iter().collect(),
            size,
            face: Face::Bold,
            side: Side::Left,
            room: Room::Free,
            shadow: false,
        }
    }

    pub fn face(self, face: Face) -> Self {
        Self { face, ..self }
    }

    pub fn side(self, side: Side) -> Self {
        Self { side, ..self }
    }

    pub fn wrapped(self, width: f32) -> Self {
        Self {
            room: Room::Lines { width },
            ..self
        }
    }

    pub fn fitting(self, width: f32, smallest: f32) -> Self {
        Self {
            room: Room::Fit { width, smallest },
            ..self
        }
    }

    pub fn within(self, width: f32, height: f32, smallest: f32) -> Self {
        Self {
            room: Room::Block {
                box_size: Vec2::new(width, height),
                smallest,
            },
            ..self
        }
    }

    pub fn shadowed(self) -> Self {
        Self {
            shadow: true,
            ..self
        }
    }

    /// Where the lines break.
    fn width(&self) -> Option<f32> {
        match self.room {
            Room::Lines { width } => Some(width),
            Room::Block { box_size, .. } => Some(box_size.x),
            Room::Free | Room::Fit { .. } => None,
        }
    }

    /// Replaces the text by one of one colour. Nothing is drawn again if it is the same.
    pub fn set(caption: &mut Mut<Self>, text: &str, color: Color) {
        let same = matches!(&caption.spans[..], [(old, tint)] if old == text && *tint == color);
        if !same {
            caption.spans = vec![(text.to_owned(), color)];
        }
    }
}

/// A picture of a text.
struct Picture {
    image: Image,
    /// The size of the text without the border, in pixels.
    size: Vec2,
}

enum Shape<'a> {
    Glyph(&'a GlyphInfo),
    Bullet,
    Nothing,
}

struct Letter<'a> {
    shape: Shape<'a>,
    /// Left end in its line, in pixels.
    x: f32,
    advance: f32,
    color: Color,
    is_space: bool,
    ends_line: bool,
}

/// The letters of all spans, one behind the other. `None` if the font lacks one of them.
fn set_letters<'a>(font: &'a FontData, caption: &Caption, scale: f32) -> Option<Vec<Letter<'a>>> {
    let mut letters = Vec::new();
    let mut pen = 0.0;
    for (span, color) in &caption.spans {
        for letter in span.chars() {
            let shape = match letter {
                '\n' => Shape::Nothing,
                BULLET => Shape::Bullet,
                _ => Shape::Glyph(font.glyph(letter)?),
            };
            let advance = match shape {
                Shape::Glyph(glyph) => glyph.adv * scale * glyph.scale * glyph.cscale,
                Shape::Bullet => BULLET_ADVANCE * scale * font.point_size as f32,
                Shape::Nothing => 0.0,
            };
            letters.push(Letter {
                shape,
                x: pen,
                advance,
                color: *color,
                is_space: letter == ' ',
                ends_line: letter == '\n',
            });
            pen += advance;
        }
    }
    Some(letters)
}

/// Where the lines of a text start and end.
fn break_lines(letters: &[Letter], widest: Option<f32>) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut last_space = None;
    let mut index = 0;
    while index < letters.len() {
        let letter = &letters[index];
        if letter.ends_line {
            lines.push(start..index);
            start = index + 1;
            last_space = None;
        } else if letter.is_space {
            last_space = Some(index);
        } else if let Some(widest) = widest
            && letter.x + letter.advance - letters[start].x > widest
            && index > start
        {
            // A word that is longer than a line breaks anywhere.
            lines.push(start..last_space.unwrap_or(index));
            start = last_space.map_or(index, |space| space + 1);
            last_space = None;
            index = start;
            continue;
        }
        index += 1;
    }
    lines.push(start..letters.len());
    lines
}

/// Length of a line without the spaces at its end.
fn line_width(letters: &[Letter]) -> f32 {
    let last = letters.iter().rfind(|letter| !letter.is_space);
    last.map_or(0.0, |last| last.x + last.advance - letters[0].x)
}

/// Draws a text. `None` if the font lacks one of the letters.
fn draw(font: &FontData, atlas: &[u8], caption: &Caption, pixels_per_unit: f32) -> Option<Picture> {
    let mut scale = caption.size * pixels_per_unit / font.point_size as f32;
    let mut letters = set_letters(font, caption, scale)?;
    if let Room::Fit { width, smallest } = caption.room {
        let share = width * pixels_per_unit / line_width(&letters).max(1.0);
        if share < 1.0 {
            scale *= share.max(smallest / caption.size).min(1.0);
            letters = set_letters(font, caption, scale)?;
        }
    }
    let widest = match caption.room {
        Room::Lines { width } => Some(width * pixels_per_unit),
        Room::Block { box_size, .. } => Some(box_size.x * pixels_per_unit),
        Room::Free | Room::Fit { .. } => None,
    };
    let mut lines = break_lines(&letters, widest);
    if let Room::Block { box_size, smallest } = caption.room {
        let least = smallest * pixels_per_unit / font.point_size as f32;
        while lines.len() as f32 * font.line_height * scale > box_size.y * pixels_per_unit
            && scale > least
        {
            scale = (0.96 * scale).max(least);
            letters = set_letters(font, caption, scale)?;
            lines = break_lines(&letters, widest);
        }
    }
    let width = widest.unwrap_or_else(|| {
        let widths = lines.iter().map(|line| line_width(&letters[line.clone()]));
        widths.fold(1.0, f32::max)
    });
    let line_height = font.line_height * scale;
    let size = Vec2::new(width, line_height * lines.len() as f32);

    let mut canvas = Canvas::new(size + 2.0 * BORDER);
    let margin = 0.5 * (line_height - (font.ascent - font.descent) * scale);
    let pen = Pen {
        font,
        atlas,
        scale,
        shadow: caption.shadow,
    };
    for (number, line) in lines.iter().enumerate() {
        let letters = &letters[line.clone()];
        let Some(first) = letters.first() else {
            continue;
        };
        let room = width - line_width(letters);
        let left = BORDER - first.x
            + match caption.side {
                Side::Left => 0.0,
                Side::Middle => 0.5 * room,
                Side::Right => room,
            };
        let baseline = BORDER + margin + font.ascent * scale + line_height * number as f32;
        for letter in letters {
            canvas.draw(&pen, letter, Vec2::new(left + letter.x, baseline));
        }
    }
    Some(Picture {
        image: canvas.into_image(),
        size,
    })
}

/// What all letters of a text have in common.
struct Pen<'a> {
    font: &'a FontData,
    atlas: &'a [u8],
    /// Pixels per unit of the font.
    scale: f32,
    shadow: bool,
}

/// Pixels with straight alpha.
struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(size: Vec2) -> Self {
        let (width, height) = (size.x.ceil() as usize, size.y.ceil() as usize);
        Self {
            width,
            height,
            pixels: vec![[0.0; 4]; width * height],
        }
    }

    /// Draws a letter whose line begins at `place`.
    fn draw(&mut self, pen: &Pen, letter: &Letter, place: Vec2) {
        match letter.shape {
            Shape::Glyph(glyph) if glyph.rw > 0 && glyph.rh > 0 => {
                self.draw_glyph(pen, glyph, place, letter.color);
            }
            Shape::Bullet => {
                let size = pen.font.point_size as f32 * pen.scale;
                let middle = place + Vec2::new(0.5 * letter.advance, -BULLET_HEIGHT * size);
                self.draw_disc(middle, BULLET_RADIUS * size, letter.color);
            }
            Shape::Glyph(_) | Shape::Nothing => {}
        }
    }

    /// The same drawing as [`render_sdf_text`](super::menu::render_sdf_text).
    fn draw_glyph(&mut self, pen: &Pen, glyph: &GlyphInfo, place: Vec2, color: Color) {
        let Pen { font, atlas, .. } = *pen;
        let scale = pen.scale * glyph.scale * glyph.cscale;
        let padding = font.padding as f32;
        let corner = place + Vec2::new(glyph.bx - padding, -glyph.by - padding) * scale;
        let size = Vec2::new(glyph.rw as f32, glyph.rh as f32) + 2.0 * padding;
        let atlas_left = glyph.rx as f32 - padding;
        let atlas_top = font.atlas_size as f32 - (glyph.ry + glyph.rh) as f32 - padding;
        let edge = (0.08 / scale.max(0.25)).clamp(0.03, 0.14);
        // `_UnderlayOffsetX` 0.7 and `_UnderlayOffsetY` -0.7 of the material.
        let offset = 0.7 * padding;
        let alpha = color.alpha();
        self.fill(corner, size * scale, color, |x, y| {
            let (x, y) = (x / scale, y / scale);
            if x < -2.0 || y < -2.0 || x > size.x + 2.0 || y > size.y + 2.0 {
                return (0.0, 0.0);
            }
            let cover = |x, y, edge: f32| {
                let distance = sample_sdf(atlas, font.atlas_size, atlas_left + x, atlas_top + y);
                ((distance - 0.5) / edge + 0.5).clamp(0.0, 1.0) * alpha
            };
            let shadow = if pen.shadow {
                cover(x - offset, y - offset, edge * 1.3)
            } else {
                0.0
            };
            (cover(x, y, edge), shadow)
        });
    }

    fn draw_disc(&mut self, middle: Vec2, radius: f32, color: Color) {
        let alpha = color.alpha();
        self.fill(middle - radius, Vec2::splat(2.0 * radius), color, |x, y| {
            let distance = Vec2::new(x - radius, y - radius).length();
            ((radius - distance + 0.5).clamp(0.0, 1.0) * alpha, 0.0)
        });
    }

    /// Paints a rectangle. `cover` tells how much of the colour and of the black shadow a
    /// place in it gets.
    fn fill(
        &mut self,
        corner: Vec2,
        size: Vec2,
        color: Color,
        cover: impl Fn(f32, f32) -> (f32, f32),
    ) {
        let Srgba {
            red, green, blue, ..
        } = color.to_srgba();
        let columns = (corner.x.floor() - 3.0).max(0.0) as usize
            ..((corner.x + size.x).ceil() as usize + 4).min(self.width);
        let rows = (corner.y.floor() - 3.0).max(0.0) as usize
            ..((corner.y + size.y).ceil() as usize + 4).min(self.height);
        for row in rows {
            for column in columns.clone() {
                let x = column as f32 + 0.5 - corner.x;
                let y = row as f32 + 0.5 - corner.y;
                let (face, shadow) = cover(x, y);
                let above = face + shadow * (1.0 - face);
                if above <= 0.001 {
                    continue;
                }
                let pixel = &mut self.pixels[row * self.width + column];
                let below = pixel[3] * (1.0 - above);
                let sum = above + below;
                for (channel, value) in pixel.iter_mut().zip([red, green, blue]) {
                    *channel = (value * face + *channel * below) / sum;
                }
                pixel[3] = sum;
            }
        }
    }

    fn into_image(self) -> Image {
        let to_byte = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u8;
        Image::new(
            Extent3d {
                width: self.width as u32,
                height: self.height as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            self.pixels
                .iter()
                .flat_map(|pixel| pixel.map(to_byte))
                .collect(),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        )
    }
}

/// What shows a caption, and for how many pixels per unit it was drawn.
#[derive(Component)]
pub struct Drawn {
    child: Entity,
    pixels_per_unit: f32,
}

type Shown<'a> = (
    Entity,
    Ref<'a, Caption>,
    &'a mut Node,
    &'a Opacity,
    Option<&'a Drawn>,
);

fn draw_captions(
    mut commands: Commands,
    (menu, more): (Res<MenuFonts>, Res<MoreFonts>),
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    mut images: ResMut<Assets<Image>>,
    mut captions: Query<Shown>,
) {
    let height = window.map_or(1080.0, |window| window.physical_height() as f32);
    let pixels_per_unit = (height / 1080.0).clamp(0.5, 4.0);
    for (entity, caption, mut node, opacity, drawn) in &mut captions {
        let is_current = drawn.is_some_and(|drawn| drawn.pixels_per_unit == pixels_per_unit);
        if is_current && !caption.is_changed() && !more.is_changed() {
            continue;
        }
        if let Some(drawn) = drawn {
            commands.entity(drawn.child).try_despawn();
        }
        let (font, atlas) = more.of(&menu, caption.face);
        node.flex_shrink = 0.0;
        let child = match draw(font, atlas, &caption, pixels_per_unit) {
            Some(picture) => {
                let units = |pixels: f32| unit(pixels / pixels_per_unit);
                node.width = units(picture.size.x);
                node.height = units(picture.size.y);
                let whole = picture.image.size_f32();
                let image = ImageNode {
                    color: Color::WHITE.with_alpha(opacity.0),
                    ..ImageNode::new(images.add(picture.image))
                };
                let node = Node {
                    position_type: PositionType::Absolute,
                    left: units(-BORDER),
                    top: units(-BORDER),
                    width: units(whole.x),
                    height: units(whole.y),
                    ..default()
                };
                commands.spawn((Pickable::IGNORE, image, node)).id()
            }
            None => {
                node.width = caption.width().map_or(auto(), unit);
                node.height = auto();
                spawn_system_text(&mut commands, &caption, opacity.0)
            }
        };
        commands
            .entity(entity)
            .insert(Drawn {
                child,
                pixels_per_unit,
            })
            .add_child(child);
    }
}

fn spawn_system_text(commands: &mut Commands, caption: &Caption, opacity: f32) -> Entity {
    let font = TextFont {
        font: FontSource::Family("Arial".into()),
        weight: match caption.face {
            Face::Regular | Face::Italic | Face::Light | Face::Digits => FontWeight::NORMAL,
            Face::Bold | Face::Black | Face::Item => FontWeight::BOLD,
        },
        font_size: FontSize::Vh(caption.size / 10.8 * SYSTEM_FONT_SHARE),
        ..default()
    };
    let (width, line_break) = match caption.width() {
        Some(width) => (unit(width), LineBreak::WordOrCharacter),
        None => (auto(), LineBreak::NoWrap),
    };
    let layout = TextLayout {
        justify: match caption.side {
            Side::Left => Justify::Left,
            Side::Middle => Justify::Center,
            Side::Right => Justify::Right,
        },
        linebreak: line_break,
    };
    let paint = |color: Color| TextColor(color.with_alpha(color.alpha() * opacity));
    let mut spans = caption.spans.iter();
    let (text, color) = spans.next().cloned().unwrap_or_default();
    let mut entity = commands.spawn((
        Pickable::IGNORE,
        Text(text),
        font.clone(),
        paint(color),
        layout,
        Node { width, ..default() },
    ));
    if caption.shadow {
        entity.insert(TextShadow {
            offset: Vec2::splat(2.0),
            color: Color::BLACK.with_alpha(0.75 * opacity),
        });
    }
    entity
        .with_children(|children| {
            for (text, color) in spans {
                children.spawn((TextSpan(text.clone()), font.clone(), paint(*color)));
            }
        })
        .id()
}

type Fading<'a> = (&'a Opacity, &'a Drawn, &'a Caption);

/// Changes how strong a text shows without drawing it again.
fn fade_captions(
    captions: Query<Fading, Changed<Opacity>>,
    mut pictures: Query<&mut ImageNode>,
    mut texts: Query<&mut TextColor>,
    children: Query<&Children>,
) {
    for (opacity, drawn, caption) in &captions {
        if let Ok(mut picture) = pictures.get_mut(drawn.child) {
            picture.color.set_alpha(opacity.0);
            continue;
        }
        let spans = children.get(drawn.child).into_iter().flatten();
        let pieces = std::iter::once(drawn.child).chain(spans.copied());
        for (piece, (_, color)) in pieces.zip(&caption.spans) {
            if let Ok(mut text) = texts.get_mut(piece) {
                text.0 = color.with_alpha(color.alpha() * opacity.0);
            }
        }
    }
}

/// Draws the texts, late in a frame, so that they show as soon as somebody has written them.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CaptionSystems;

pub fn install(app: &mut App) {
    app.init_resource::<MoreFonts>().add_systems(
        PostUpdate,
        (draw_captions, fade_captions)
            .chain()
            .in_set(CaptionSystems)
            .before(bevy::ui::UiSystems::Content),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters that are all 10 pixels wide.
    fn letters(text: &str) -> Vec<Letter<'static>> {
        let mut x = 0.0;
        text.chars()
            .map(|letter| {
                let advance = if letter == '\n' { 0.0 } else { 10.0 };
                x += advance;
                Letter {
                    shape: Shape::Nothing,
                    x: x - advance,
                    advance,
                    color: Color::WHITE,
                    is_space: letter == ' ',
                    ends_line: letter == '\n',
                }
            })
            .collect()
    }

    fn lines(text: &str, widest: Option<f32>) -> Vec<&str> {
        let ranges = break_lines(&letters(text), widest);
        ranges.into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn long_lines_break_between_words() {
        assert_eq!(lines("one two three", None), ["one two three"]);
        assert_eq!(lines("one two three", Some(80.0)), ["one two", "three"]);
        assert_eq!(lines("one\n\ntwo", Some(80.0)), ["one", "", "two"]);
        assert_eq!(
            lines("incomprehensible", Some(60.0)),
            ["incomp", "rehens", "ible"]
        );
        assert_eq!(lines("", Some(60.0)), [""]);
    }

    #[test]
    fn spaces_at_the_end_have_no_width() {
        assert_eq!(line_width(&letters("ab  ")), 20.0);
        assert_eq!(line_width(&letters("  ")), 0.0);
        assert_eq!(line_width(&[]), 0.0);
    }
}
