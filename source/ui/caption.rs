//! Text in the game's own letters (`TextMeshProUGUI`). Those fonts are pictures of the ASCII
//! letters. All others, for example in a player's name, come from a picture of Liberation
//! Sans, as in the original. A text with a letter that is missing there too uses a font of the
//! system.

use super::{
    copies::with_smaller_copies,
    menu::{FontData, GlyphInfo, MenuFonts, sample_sdf, unit},
};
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
/// Takes the place of what does not fit into a line.
const ELLIPSIS: char = '…';
/// `<b>` in a font without bold letters of its own: the edge of a letter lies where the
/// distance in the picture has this value instead of 0.5 (`_WeightBold` 0.75), and there is
/// more room between the letters (`boldSpacing` 7).
const STRONG_EDGE: f32 = 0.416;
const STRONG_SPACING: f32 = 0.07;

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
    /// Liberation Sans, only the letters that all the others lack.
    Others,
}

/// The fonts that the main menu does not have. Until they are there, the text is bold.
#[derive(Resource, Default)]
pub struct MoreFonts(pub HashMap<Face, (FontData, Vec<u8>)>);

/// A font and the picture of its letters.
#[derive(Clone, Copy)]
struct Letters<'a> {
    font: &'a FontData,
    atlas: &'a [u8],
}

/// The letters for one text.
#[derive(Clone, Copy)]
pub(super) struct Fonts<'a> {
    main: Letters<'a>,
    others: Option<Letters<'a>>,
}

impl<'a> Fonts<'a> {
    pub fn has(&self, letter: char) -> bool {
        matches!(letter, '\n' | BULLET) || self.find(letter).is_some()
    }

    fn find(&self, letter: char) -> Option<(&'a GlyphInfo, Letters<'a>)> {
        let choices = [Some(self.main), self.others].into_iter().flatten();
        choices
            .filter_map(|letters| Some((letters.font.glyph(letter)?, letters)))
            .next()
    }
}

impl MoreFonts {
    pub(super) fn of<'a>(&'a self, menu: &'a MenuFonts, face: Face) -> Fonts<'a> {
        let read = |face| {
            let (font, atlas) = self.0.get(&face)?;
            Some(Letters { font, atlas })
        };
        let bold = Letters {
            font: &menu.bold,
            atlas: &menu.bold_atlas,
        };
        let italic = Letters {
            font: &menu.italic,
            atlas: &menu.italic_atlas,
        };
        Fonts {
            main: match face {
                Face::Italic => italic,
                Face::Light => read(face).or_else(|| read(Face::Regular)).unwrap_or(bold),
                _ => read(face).unwrap_or(bold),
            },
            others: read(Face::Others),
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
    /// A longer line ends with an ellipsis.
    Cut { width: f32 },
}

/// One or more lines of text of the interface. Its node takes the size of the text.
#[derive(Component, Debug, Clone, PartialEq)]
#[require(Node, Visibility, Opacity, Pickable = Pickable::IGNORE)]
pub struct Caption {
    pub spans: Vec<(String, Color)>,
    /// The original's font size, in units of its 1080 lines high canvas.
    pub size: f32,
    pub(super) face: Face,
    side: Side,
    room: Room,
    shadow: bool,
    /// Additional room between letters and between lines, in font sizes.
    spacing: Vec2,
    /// Its strokes are thicker than those of its font.
    is_strong: bool,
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
            spacing: Vec2::ZERO,
            is_strong: false,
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

    pub fn cut(self, width: f32) -> Self {
        Self {
            room: Room::Cut { width },
            ..self
        }
    }

    pub fn strong(self, is_strong: bool) -> Self {
        Self { is_strong, ..self }
    }

    pub fn shadowed(self) -> Self {
        Self {
            shadow: true,
            ..self
        }
    }

    /// More or less room between letters (`x`) and between lines (`y`), in font sizes.
    pub fn spaced(self, spacing: Vec2) -> Self {
        Self { spacing, ..self }
    }

    /// Where the lines break.
    fn width(&self) -> Option<f32> {
        match self.room {
            Room::Lines { width } => Some(width),
            Room::Block { box_size, .. } => Some(box_size.x),
            Room::Free | Room::Fit { .. } | Room::Cut { .. } => None,
        }
    }

    /// Additional room between two letters, in font sizes.
    fn letter_spacing(&self) -> f32 {
        self.spacing.x + if self.is_strong { STRONG_SPACING } else { 0.0 }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.spans.iter().all(|(text, _)| text.is_empty())
    }

    /// The colour of its first letters.
    pub(super) fn main_color(&self) -> Color {
        self.spans.first().map_or(Color::WHITE, |(_, color)| *color)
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
pub(super) struct Picture {
    canvas: Canvas,
    /// The size of the text without the border, in pixels.
    pub size: Vec2,
    /// From one line to the next.
    pub step: f32,
}

impl Picture {
    pub fn whole_size(&self) -> Vec2 {
        Vec2::new(self.canvas.width as f32, self.canvas.height as f32)
    }

    pub fn into_image(self) -> Image {
        self.canvas.into_image()
    }

    pub fn with_smaller_copies(self) -> Image {
        let Canvas { width, height, .. } = self.canvas;
        with_smaller_copies(self.canvas.into_bytes(), width as u32, height as u32)
    }
}

enum Shape<'a> {
    Glyph(&'a GlyphInfo, Letters<'a>),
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

/// A letter in a size. `None` if no font has it.
fn letter<'a>(fonts: &Fonts<'a>, letter: char, size: f32, color: Color) -> Option<Letter<'a>> {
    let (shape, advance) = match letter {
        '\n' => (Shape::Nothing, 0.0),
        BULLET => (Shape::Bullet, BULLET_ADVANCE * size),
        _ => {
            let (glyph, letters) = fonts.find(letter)?;
            let scale = size / letters.font.point_size as f32;
            let advance = glyph.adv * scale * glyph.scale * glyph.cscale;
            (Shape::Glyph(glyph, letters), advance)
        }
    };
    Some(Letter {
        shape,
        x: 0.0,
        advance,
        color,
        is_space: letter == ' ',
        ends_line: letter == '\n',
    })
}

/// The letters of all spans in a size, one behind the other. `None` if a letter is missing.
fn set_letters<'a>(fonts: &Fonts<'a>, caption: &Caption, size: f32) -> Option<Vec<Letter<'a>>> {
    let spacing = caption.letter_spacing() * size;
    let mut letters: Vec<Letter> = Vec::new();
    let mut pen = 0.0;
    for (span, color) in &caption.spans {
        for sign in span.chars() {
            let letter = letter(fonts, sign, size, *color)?;
            let next = pen + letter.advance + if letter.ends_line { 0.0 } else { spacing };
            letters.push(Letter { x: pen, ..letter });
            pen = next;
        }
    }
    if let Room::Cut { width } = caption.room {
        let width = width * size / caption.size;
        if line_width(&letters) > width {
            let dots = letter(fonts, ELLIPSIS, size, Color::WHITE);
            cut(&mut letters, dots, spacing, width);
        }
    }
    Some(letters)
}

/// Takes letters away until the rest of the line has room together with the ellipsis.
fn cut<'a>(letters: &mut Vec<Letter<'a>>, ellipsis: Option<Letter<'a>>, spacing: f32, width: f32) {
    let needed = ellipsis.as_ref().map_or(0.0, |dots| spacing + dots.advance);
    while !letters.is_empty() && line_width(letters) + needed > width {
        letters.pop();
    }
    if let (Some(dots), Some(last)) = (ellipsis, letters.last()) {
        let (x, color) = (last.x + last.advance + spacing, last.color);
        letters.push(Letter { x, color, ..dots });
    }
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

/// Length of the longest word.
fn longest_word(letters: &[Letter]) -> f32 {
    let words = letters.split(|letter| letter.is_space || letter.ends_line);
    let lengths = words.filter(|word| !word.is_empty()).map(line_width);
    lengths.fold(0.0, f32::max)
}

/// Height of the first line, and the step from one line to the next, for a font size.
fn line_heights(fonts: &Fonts, caption: &Caption, size: f32) -> (f32, f32) {
    let font = fonts.main.font;
    let height = size * font.line_height / font.point_size as f32;
    (height, height + caption.spacing.y * size)
}

/// The font size with which a text fits into its room, in units.
pub(super) fn fitting_size(fonts: &Fonts, caption: &Caption) -> Option<f32> {
    let mut size = caption.size;
    let mut letters = set_letters(fonts, caption, size)?;
    match caption.room {
        Room::Free | Room::Lines { .. } | Room::Cut { .. } => {}
        Room::Fit { width, smallest } => {
            let share = width / line_width(&letters).max(f32::EPSILON);
            size *= share.max(smallest / size).min(1.0);
        }
        Room::Block { box_size, smallest } => loop {
            let lines = break_lines(&letters, Some(box_size.x)).len();
            let (height, step) = line_heights(fonts, caption, size);
            // Only a word in the smallest letters may break.
            let fits = height + step * (lines - 1) as f32 <= box_size.y
                && longest_word(&letters) <= box_size.x;
            if fits || size <= smallest {
                break;
            }
            size = (0.96 * size).max(smallest);
            letters = set_letters(fonts, caption, size)?;
        },
    }
    Some(size)
}

/// Draws a text. `None` if one of its letters is missing.
pub(super) fn draw(fonts: &Fonts, caption: &Caption, pixels_per_unit: f32) -> Option<Picture> {
    let size = fitting_size(fonts, caption)? * pixels_per_unit;
    let letters = set_letters(fonts, caption, size)?;
    let widest = caption.width().map(|width| width * pixels_per_unit);
    let lines = break_lines(&letters, widest);
    let width = widest.unwrap_or_else(|| {
        let widths = lines.iter().map(|line| line_width(&letters[line.clone()]));
        widths.fold(1.0, f32::max)
    });
    let (line_height, step) = line_heights(fonts, caption, size);
    let picture_size = Vec2::new(width, line_height + step * (lines.len() - 1) as f32);

    let mut canvas = Canvas::new(picture_size + 2.0 * BORDER, caption.main_color());
    let font = fonts.main.font;
    let scale = size / font.point_size as f32;
    let margin = 0.5 * (line_height - (font.ascent - font.descent) * scale);
    let pen = Pen {
        size,
        shadow: caption.shadow,
        edge: if caption.is_strong { STRONG_EDGE } else { 0.5 },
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
        let baseline = BORDER + margin + font.ascent * scale + step * number as f32;
        for letter in letters {
            canvas.draw(&pen, letter, Vec2::new(left + letter.x, baseline));
        }
    }
    Some(Picture {
        canvas,
        size: picture_size,
        step,
    })
}

/// What all letters of a text have in common.
struct Pen {
    /// The font size in pixels.
    size: f32,
    shadow: bool,
    /// The distance in the picture at which a letter ends.
    edge: f32,
}

/// Pixels with straight alpha.
struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    /// The colour also belongs to the transparent pixels, because the graphics card mixes
    /// neighbours.
    fn new(size: Vec2, color: Color) -> Self {
        let (width, height) = (size.x.ceil() as usize, size.y.ceil() as usize);
        let Srgba {
            red, green, blue, ..
        } = color.to_srgba();
        Self {
            width,
            height,
            pixels: vec![[red, green, blue, 0.0]; width * height],
        }
    }

    /// Draws a letter whose line begins at `place`.
    fn draw(&mut self, pen: &Pen, letter: &Letter, place: Vec2) {
        match letter.shape {
            Shape::Glyph(glyph, letters) if glyph.rw > 0 && glyph.rh > 0 => {
                self.draw_glyph(pen, glyph, letters, place, letter.color);
            }
            Shape::Bullet => {
                let middle = place + Vec2::new(0.5 * letter.advance, -BULLET_HEIGHT * pen.size);
                self.draw_disc(middle, BULLET_RADIUS * pen.size, letter.color);
            }
            Shape::Glyph(..) | Shape::Nothing => {}
        }
    }

    /// The same drawing as [`render_sdf_text`](super::menu::render_sdf_text).
    fn draw_glyph(
        &mut self,
        pen: &Pen,
        glyph: &GlyphInfo,
        Letters { font, atlas }: Letters,
        place: Vec2,
        color: Color,
    ) {
        let scale = pen.size / font.point_size as f32 * glyph.scale * glyph.cscale;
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
                ((distance - pen.edge) / edge + 0.5).clamp(0.0, 1.0) * alpha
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

    fn into_bytes(self) -> Vec<u8> {
        let to_byte = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u8;
        let pixels = self.pixels.into_iter();
        pixels.flat_map(|pixel| pixel.map(to_byte)).collect()
    }

    fn into_image(self) -> Image {
        Image::new(
            Extent3d {
                width: self.width as u32,
                height: self.height as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            self.into_bytes(),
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
        let fonts = more.of(&menu, caption.face);
        node.flex_shrink = 0.0;
        let child = match draw(&fonts, &caption, pixels_per_unit) {
            Some(picture) => {
                let units = |pixels: f32| unit(pixels / pixels_per_unit);
                node.width = units(picture.size.x);
                node.height = units(picture.size.y);
                let whole = picture.whole_size();
                let image = ImageNode {
                    color: Color::WHITE.with_alpha(opacity.0),
                    ..ImageNode::new(images.add(picture.into_image()))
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
            Face::Regular | Face::Italic | Face::Light | Face::Digits | Face::Others => {
                FontWeight::NORMAL
            }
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
        assert_eq!(longest_word(&letters("one three\ntwo")), 50.0);
    }

    /// A font whose letters are all half as wide as they are high.
    fn font(letters: &str) -> FontData {
        let glyph = serde_json::json!({
            "w": 5.0, "h": 5.0, "bx": 0.0, "by": 5.0, "adv": 5.0,
            "rx": 0, "ry": 0, "rw": 0, "rh": 0, "scale": 1.0, "cscale": 1.0,
        });
        let chars = letters.chars().map(|letter| {
            let number = u32::from(letter).to_string();
            (number, glyph.clone())
        });
        let font = serde_json::json!({
            "point_size": 10, "line_height": 12.0, "ascent": 9.0, "descent": -3.0,
            "atlas_size": 16, "padding": 1,
            "chars": chars.collect::<serde_json::Map<_, _>>(),
        });
        serde_json::from_value(font).unwrap()
    }

    #[test]
    fn a_long_name_is_cut_alike_in_every_size() {
        let font = font("ab…");
        let fonts = Fonts {
            main: Letters {
                font: &font,
                atlas: &[],
            },
            others: None,
        };
        let count = |text: &str, size: f32| {
            let caption = Caption::new(text, 0.4, Color::WHITE).cut(1.1);
            let letters = set_letters(&fonts, &caption, size).unwrap();
            assert!(line_width(&letters) <= 1.1 * size / 0.4);
            letters.len()
        };
        // Five letters have room. The last one is the ellipsis if there are more.
        for size in [0.4, 1.0, 38.0, 128.0] {
            assert_eq!(count("abab", size), 4);
            assert_eq!(count("ababa", size), 5);
            assert_eq!(count("abababab", size), 5);
        }
    }

    #[test]
    fn spaces_at_the_end_have_no_width() {
        assert_eq!(line_width(&letters("ab  ")), 20.0);
        assert_eq!(line_width(&letters("  ")), 0.0);
        assert_eq!(line_width(&[]), 0.0);
    }
}
