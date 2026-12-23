//! Text in the game's own letters (`TextMeshProUGUI`). Those fonts are pictures of the ASCII
//! letters. All others, for example in a player's name, come from a picture of Liberation
//! Sans, as in the original. A text with a letter that is missing there too uses a font of the
//! system.

use super::menu::{FontData, GlyphInfo, MenuFonts, sample_sdf, unit};
use bevy::{
    asset::{AssetEventSystems, RenderAssetUsages},
    picking::Pickable,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    text::{FontAtlasSet, FontSource, FontWeight, LineBreak, TextLayoutInfo},
    ui::UiSystems,
    window::PrimaryWindow,
};
use std::{
    collections::{HashMap, HashSet},
    f32::consts::PI,
    ops::Range,
};

/// Pixels around the letters of a picture, for the shadow and soft edges.
const BORDER: f32 = 8.0;
/// Graphics cards refuse larger pictures, and that would end the program. No text of the game
/// comes near these limits.
const LARGEST_PICTURE: f32 = 8192.0;
const MOST_LETTERS: usize = 4000;
/// Arial's letters are wider than Roboto's.
const SYSTEM_FONT_SHARE: f32 = 0.94;
/// The descriptions of the modes are lists. The sign in front of each line comes from a font
/// that has no picture, so it is drawn as a disc: its step, radius and height, in font sizes.
const BULLET: char = '•';
const BULLET_ADVANCE: f32 = 0.34;
const BULLET_RADIUS: f32 = 0.105;
const BULLET_HEIGHT: f32 = 0.3;
/// Stands for the star that the original writes behind the names of items: `<sprite=4>` of the
/// sheet "EmojiOne". It is as high as the capital letters of Roboto and takes a square.
pub const STAR: char = '\u{e004}';
/// Its step, its height above the line and the distances of its points and of the corners between
/// them from its middle, in font sizes.
const STAR_ADVANCE: f32 = 0.927;
const STAR_HEIGHT: f32 = 0.341;
const STAR_POINTS: f32 = 0.3015;
const STAR_CORNERS: f32 = 0.1519;
/// Two more signs of that sheet, a disc for the page that shows and a ring for every other one:
/// `<sprite=3>` and `<sprite=7>`. The original only writes them in Liberation Sans.
pub const PAGE_HERE: char = '\u{e003}';
pub const OTHER_PAGE: char = '\u{e007}';
/// Their step, their height above the line, their radius and that of the hole, in font sizes.
const PAGE_ADVANCE: f32 = 0.906;
const PAGE_HEIGHT: f32 = 0.366;
const PAGE_RADIUS: f32 = 0.428;
const PAGE_HOLE: f32 = 0.3015;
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
pub(super) struct Letters<'a> {
    /// The font itself, which may be another one than somebody has asked for.
    pub face: Face,
    font: &'a FontData,
    /// Four bytes for each point, top row first. The last one tells how far the edge of a
    /// letter is.
    atlas: &'a [u8],
}

impl Letters<'_> {
    /// Width and height of the picture.
    pub fn size(&self) -> usize {
        self.font.atlas_size
    }

    /// The distances in the picture.
    pub fn distances(&self) -> Vec<u8> {
        self.atlas.iter().skip(3).step_by(4).copied().collect()
    }
}

/// The letters for one text.
#[derive(Clone, Copy)]
pub(super) struct Fonts<'a> {
    pub main: Letters<'a>,
    pub others: Option<Letters<'a>>,
}

impl<'a> Fonts<'a> {
    pub fn has(&self, letter: char) -> bool {
        matches!(letter, '\n' | BULLET | STAR | PAGE_HERE | OTHER_PAGE)
            || self.find(letter).is_some()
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
            Some(Letters { face, font, atlas })
        };
        let bold = Letters {
            face: Face::Bold,
            font: &menu.bold,
            atlas: &menu.bold_atlas,
        };
        let italic = Letters {
            face: Face::Italic,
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
    /// A longer line gets smaller letters, down to this size. If that is not enough, it ends
    /// with an ellipsis.
    Fit { width: f32, smallest: f32 },
    /// Longer lines break, and too many lines get smaller letters.
    Block { box_size: Vec2, smallest: f32 },
    /// A longer line ends with an ellipsis.
    Cut { width: f32 },
}

/// About how wide a text is, in font sizes. Most letters that the game's fonts lack are as wide
/// as they are high.
fn rough_width(text: &str) -> f32 {
    let widths = text
        .chars()
        .map(|letter| if letter.is_ascii() { 0.6 } else { 1.0 });
    widths.sum()
}

/// One or more lines of text of the interface. Its node takes the size of the text.
#[derive(Component, Debug, Clone, PartialEq)]
#[require(Node, Visibility, Opacity, Tint, Pickable = Pickable::IGNORE)]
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

/// The colours of a text are multiplied with this one, which is that of its button.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Tint(pub Color);

impl Default for Tint {
    fn default() -> Self {
        Self(Color::WHITE)
    }
}

impl Tint {
    fn over(self, color: Color) -> Color {
        let shade = self.0.to_srgba().to_vec4();
        Srgba::from_vec4(shade * color.to_srgba().to_vec4()).into()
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

    /// The width that its only line must not leave.
    fn longest_line(&self) -> Option<f32> {
        match self.room {
            Room::Fit { width, .. } | Room::Cut { width } => Some(width),
            Room::Free | Room::Lines { .. } | Room::Block { .. } => None,
        }
    }

    /// The size of its letters in a font of the system, whose widths are only known later. Texts
    /// that are made smaller get whole sizes, because all of one size share a picture of their
    /// letters.
    fn system_size(&self) -> f32 {
        let size = self.size * SYSTEM_FONT_SHARE;
        let Room::Fit { width, smallest } = self.room else {
            return size;
        };
        let texts = self.spans.iter().map(|(text, _)| rough_width(text));
        let fitting = width / texts.sum::<f32>().max(f32::EPSILON);
        let smallest = smallest * SYSTEM_FONT_SHARE;
        fitting.floor().max(smallest).min(size)
    }

    /// The distance in the picture of a font at which a letter ends.
    pub(super) fn edge(&self) -> f32 {
        if self.is_strong { STRONG_EDGE } else { 0.5 }
    }

    /// Additional room between two letters, in font sizes.
    fn letter_spacing(&self) -> f32 {
        self.spacing.x + if self.is_strong { STRONG_SPACING } else { 0.0 }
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

enum Shape<'a> {
    Glyph(&'a GlyphInfo, Letters<'a>),
    Bullet,
    Star,
    /// The sign for a page, as a disc or a ring.
    Page {
        is_here: bool,
    },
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
        STAR => (Shape::Star, STAR_ADVANCE * size),
        PAGE_HERE => (Shape::Page { is_here: true }, PAGE_ADVANCE * size),
        OTHER_PAGE => (Shape::Page { is_here: false }, PAGE_ADVANCE * size),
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
    let spans = caption.spans.iter();
    let signs = spans.flat_map(|(span, color)| span.chars().map(|sign| (sign, *color)));
    for (sign, color) in signs.take(MOST_LETTERS) {
        let letter = letter(fonts, sign, size, color)?;
        let next = pen + letter.advance + if letter.ends_line { 0.0 } else { spacing };
        letters.push(Letter { x: pen, ..letter });
        pen = next;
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
fn fitting_size(fonts: &Fonts, caption: &Caption) -> Option<f32> {
    /// Rounding must not make a text smaller that just fits.
    const NEARLY: f32 = 1.0001;
    let mut size = caption.size;
    let letters = set_letters(fonts, caption, size)?;
    match caption.room {
        Room::Free | Room::Lines { .. } | Room::Cut { .. } => {}
        Room::Fit { width, smallest } => {
            let share = width / line_width(&letters).max(f32::EPSILON);
            size *= share.max(smallest / size).min(1.0);
        }
        Room::Block { box_size, smallest } => {
            let fits = |size: f32| {
                let letters = set_letters(fonts, caption, size)?;
                let lines = break_lines(&letters, Some(box_size.x)).len();
                let (height, step) = line_heights(fonts, caption, size);
                // Only a word in the smallest letters may break.
                let is_low = height + step * (lines - 1) as f32 <= NEARLY * box_size.y;
                Some(is_low && longest_word(&letters) <= NEARLY * box_size.x)
            };
            if !fits(size)? {
                size = largest_size(smallest, size, |size| fits(size) == Some(true));
            }
        }
    }
    Some(size)
}

/// The largest size below `too_large` for which `fits` holds, or the smallest one. TextMesh Pro
/// also halves the way again and again.
fn largest_size(smallest: f32, too_large: f32, fits: impl Fn(f32) -> bool) -> f32 {
    /// Smaller steps are not seen. Of the size, because some texts are measured in metres.
    const CLOSEST: f32 = 0.002;
    let (mut fitting, mut too_large) = (smallest, too_large);
    while too_large - fitting > CLOSEST * too_large {
        let middle = 0.5 * (fitting + too_large);
        if fits(middle) {
            fitting = middle;
        } else {
            too_large = middle;
        }
    }
    fitting
}

/// Where the letters of a text stand. The origin is its top left corner, and y points down.
pub(super) struct Layout<'a> {
    /// Each letter, and the point on its line at which it begins.
    letters: Vec<(Letter<'a>, Vec2)>,
    letter_size: f32,
    pub size: Vec2,
    /// From one line to the next.
    pub step: f32,
}

/// A piece of the picture of a font with a letter, and where it belongs in a text.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Stamp {
    pub place: Rect,
    /// In shares of the picture.
    pub source: Rect,
    /// It is in the picture with the letters that the font itself lacks.
    pub is_other: bool,
    pub color: Color,
}

impl Layout<'_> {
    /// Where each line begins, how high it stands, and how long it is.
    pub fn rows(&self) -> Vec<[f32; 3]> {
        let rows = self.letters.chunk_by(|(_, one), (_, next)| one.y == next.y);
        let rows = rows.map(|row| {
            let (_, start) = &row[0];
            let last = row.iter().rfind(|(letter, _)| !letter.is_space);
            let end = last.map_or(start.x, |(letter, place)| place.x + letter.advance);
            [start.x, start.y, end - start.x]
        });
        rows.collect()
    }

    /// The size of its letters, which can be smaller than somebody has asked for.
    pub fn letter_size(&self) -> f32 {
        self.letter_size
    }

    /// All letters that come from the pictures of the fonts.
    pub fn stamps(&self, fonts: &Fonts) -> Vec<Stamp> {
        let stamp = |(letter, start): &(Letter, Vec2)| {
            let Shape::Glyph(glyph, letters) = letter.shape else {
                return None;
            };
            let cell = Cell::new(glyph, letters.font, self.letter_size, *start)?;
            let whole = letters.size() as f32;
            Some(Stamp {
                place: Rect::from_corners(cell.corner, cell.corner + cell.size * cell.scale),
                source: Rect::from_corners(cell.source / whole, (cell.source + cell.size) / whole),
                is_other: letters.face != fonts.main.face,
                color: letter.color,
            })
        };
        self.letters.iter().filter_map(stamp).collect()
    }
}

/// The piece of the picture of a font that shows a letter.
struct Cell {
    /// Its top left corner in the text.
    corner: Vec2,
    /// Its top left corner in the picture, and its size there.
    source: Vec2,
    size: Vec2,
    /// So large is a point of the picture in the text.
    scale: f32,
}

impl Cell {
    /// `None` for a letter without a picture, like a space.
    fn new(glyph: &GlyphInfo, font: &FontData, letter_size: f32, start: Vec2) -> Option<Self> {
        if glyph.rw <= 0 || glyph.rh <= 0 {
            return None;
        }
        let scale = letter_size / font.point_size as f32 * glyph.scale * glyph.cscale;
        let padding = font.padding as f32;
        let top = font.atlas_size as f32 - (glyph.ry + glyph.rh) as f32;
        Some(Self {
            corner: start + Vec2::new(glyph.bx - padding, -glyph.by - padding) * scale,
            source: Vec2::new(glyph.rx as f32, top) - padding,
            size: Vec2::new(glyph.rw as f32, glyph.rh as f32) + 2.0 * padding,
            scale,
        })
    }
}

/// Places the letters of a text whose units are `scale` large. `None` if one of them is missing.
pub(super) fn lay_out<'a>(fonts: &Fonts<'a>, caption: &Caption, scale: f32) -> Option<Layout<'a>> {
    // A line that has been made to fit is as wide as its room, and rounding must not cost it a
    // letter.
    const NEARLY: f32 = 1.001;
    let letter_size = fitting_size(fonts, caption)? * scale;
    let mut letters = set_letters(fonts, caption, letter_size)?;
    if let Some(width) = caption.longest_line().map(|width| NEARLY * width * scale)
        && line_width(&letters) > width
    {
        let dots = letter(fonts, ELLIPSIS, letter_size, Color::WHITE);
        let spacing = caption.letter_spacing() * letter_size;
        cut(&mut letters, dots, spacing, width);
    }
    let widest = caption.width().map(|width| width * scale);
    let lines = break_lines(&letters, widest);
    let width = widest.unwrap_or_else(|| {
        let widths = lines.iter().map(|line| line_width(&letters[line.clone()]));
        widths.fold(0.0, f32::max)
    });
    let (line_height, step) = line_heights(fonts, caption, letter_size);
    let font = fonts.main.font;
    let point = letter_size / font.point_size as f32;
    let margin = 0.5 * (line_height - (font.ascent - font.descent) * point);
    let first_line = margin + font.ascent * point;
    // What is between two lines gets no place.
    let mut starts = vec![None; letters.len()];
    for (number, line) in lines.iter().enumerate() {
        let of_line = &letters[line.clone()];
        let room = width - line_width(of_line);
        let left = match caption.side {
            Side::Left => 0.0,
            Side::Middle => 0.5 * room,
            Side::Right => room,
        };
        for (letter, start) in of_line.iter().zip(&mut starts[line.clone()]) {
            let x = left + letter.x - of_line[0].x;
            *start = Some(Vec2::new(x, first_line + step * number as f32));
        }
    }
    let letters = letters.into_iter().zip(starts);
    Some(Layout {
        letters: letters
            .filter_map(|(letter, start)| Some((letter, start?)))
            .collect(),
        letter_size,
        size: Vec2::new(width, line_height + step * (lines.len() - 1) as f32),
        step,
    })
}

/// Draws a text, with a border around it.
fn draw(layout: &Layout, caption: &Caption) -> Canvas {
    let size = (layout.size + 2.0 * BORDER).min(Vec2::splat(LARGEST_PICTURE));
    let mut canvas = Canvas::new(size, caption.main_color());
    let pen = Pen {
        size: layout.letter_size,
        shadow: caption.shadow,
        edge: caption.edge(),
    };
    for (letter, start) in &layout.letters {
        canvas.draw(&pen, letter, start + BORDER);
    }
    canvas
}

/// The radius of a hole that does not reach the middle of any pixel, with its soft edge.
const NO_HOLE: f32 = -1.0;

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

    /// Draws a letter that begins at the point `start` on its line.
    fn draw(&mut self, pen: &Pen, letter: &Letter, start: Vec2) {
        match letter.shape {
            Shape::Glyph(glyph, letters) => {
                if let Some(cell) = Cell::new(glyph, letters.font, pen.size, start) {
                    self.draw_cell(pen, &cell, letters, letter.color);
                }
            }
            Shape::Bullet => {
                let middle = start + Vec2::new(0.5 * letter.advance, -BULLET_HEIGHT * pen.size);
                self.draw_ring(middle, [NO_HOLE, BULLET_RADIUS * pen.size], letter.color);
            }
            Shape::Page { is_here } => {
                let middle = start + Vec2::new(0.5 * letter.advance, -PAGE_HEIGHT * pen.size);
                let hole = if is_here {
                    NO_HOLE
                } else {
                    PAGE_HOLE * pen.size
                };
                self.draw_ring(middle, [hole, PAGE_RADIUS * pen.size], letter.color);
            }
            Shape::Star => {
                let middle = start + Vec2::new(0.5 * letter.advance, -STAR_HEIGHT * pen.size);
                self.draw_star(middle, pen.size, letter.color);
            }
            Shape::Nothing => {}
        }
    }

    /// The same drawing as [`render_sdf_text`](super::menu::render_sdf_text).
    fn draw_cell(&mut self, pen: &Pen, cell: &Cell, letters: Letters, color: Color) {
        let Cell {
            corner,
            source,
            size,
            scale,
        } = *cell;
        let edge = (0.08 / scale.max(0.25)).clamp(0.03, 0.14);
        // `_UnderlayOffsetX` 0.7 and `_UnderlayOffsetY` -0.7 of the material.
        let offset = 0.7 * letters.font.padding as f32;
        let alpha = color.alpha();
        self.fill(corner, size * scale, color, |x, y| {
            let (x, y) = (x / scale, y / scale);
            if x < -2.0 || y < -2.0 || x > size.x + 2.0 || y > size.y + 2.0 {
                return (0.0, 0.0);
            }
            let cover = |x, y, edge: f32| {
                let (x, y) = (source.x + x, source.y + y);
                let distance = sample_sdf(letters.atlas, letters.size(), x, y);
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

    /// A disc with a round hole in its middle.
    fn draw_ring(&mut self, middle: Vec2, [hole, radius]: [f32; 2], color: Color) {
        let alpha = color.alpha();
        self.fill(middle - radius, Vec2::splat(2.0 * radius), color, |x, y| {
            let distance = Vec2::new(x - radius, y - radius).length();
            let inside = (radius - distance).min(distance - hole);
            ((inside + 0.5).clamp(0.0, 1.0) * alpha, 0.0)
        });
    }

    /// A star that stands upright, for a text of this size.
    fn draw_star(&mut self, middle: Vec2, size: f32, color: Color) {
        /// Between the ways from the middle to a point and to the next corner.
        const STEP: f32 = PI / 5.0;
        let alpha = color.alpha();
        let radius = STAR_POINTS * size;
        // Everywhere is like the way from a point to one of its corners.
        let point = Vec2::new(radius, 0.0);
        let edge = STAR_CORNERS * size * Vec2::from_angle(STEP) - point;
        self.fill(middle - radius, Vec2::splat(2.0 * radius), color, |x, y| {
            let place = Vec2::new(radius - y, x - radius);
            let turn = (place.to_angle() + STEP).rem_euclid(2.0 * STEP) - STEP;
            let place = place.length() * Vec2::from_angle(turn.abs());
            let inside = edge.perp_dot(place - point) / edge.length();
            ((inside + 0.5).clamp(0.0, 1.0) * alpha, 0.0)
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
    /// It is not a text in a font of the system.
    is_picture: bool,
}

type Shown<'a> = (
    Entity,
    Ref<'a, Caption>,
    &'a mut Node,
    (&'a Opacity, &'a Tint),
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
    for (entity, caption, mut node, (opacity, tint), drawn) in &mut captions {
        let is_current = drawn.is_some_and(|drawn| drawn.pixels_per_unit == pixels_per_unit);
        if is_current && !caption.is_changed() && !more.is_changed() {
            continue;
        }
        let fonts = more.of(&menu, caption.face);
        node.flex_shrink = 0.0;
        let layout = lay_out(&fonts, &caption, pixels_per_unit);
        let is_picture = layout.is_some();
        // A picture only changes, because a new child would be missing for a moment.
        let old = drawn.filter(|drawn| drawn.is_picture && is_picture);
        if let Some(drawn) = drawn.filter(|_| old.is_none()) {
            commands.entity(drawn.child).try_despawn();
        }
        let cut_at = caption.longest_line().filter(|_| !is_picture);
        node.max_width = cut_at.map_or(auto(), unit);
        node.overflow = match cut_at {
            Some(_) => Overflow::clip_x(),
            None => Overflow::visible(),
        };
        let child = match layout {
            Some(layout) => {
                let units = |pixels: f32| unit(pixels / pixels_per_unit);
                node.width = units(layout.size.x);
                node.height = units(layout.size.y);
                let canvas = draw(&layout, &caption);
                let node = Node {
                    position_type: PositionType::Absolute,
                    left: units(-BORDER),
                    top: units(-BORDER),
                    width: units(canvas.width as f32),
                    height: units(canvas.height as f32),
                    ..default()
                };
                let image = ImageNode {
                    color: tint.0.with_alpha(opacity.0),
                    ..ImageNode::new(images.add(canvas.into_image()))
                };
                let picture = (Pickable::IGNORE, image, node);
                match old {
                    Some(old) => commands.entity(old.child).insert(picture).id(),
                    None => commands.spawn(picture).id(),
                }
            }
            None => {
                node.width = caption.width().map_or(auto(), unit);
                node.height = auto();
                spawn_system_text(&mut commands, &caption, *tint, opacity.0)
            }
        };
        let mut entity = commands.entity(entity);
        entity.insert(Drawn {
            child,
            pixels_per_unit,
            is_picture,
        });
        if old.is_none() {
            entity.add_child(child);
        }
    }
}

fn spawn_system_text(
    commands: &mut Commands,
    caption: &Caption,
    tint: Tint,
    opacity: f32,
) -> Entity {
    let font = TextFont {
        font: FontSource::Family("Arial".into()),
        weight: match caption.face {
            Face::Regular | Face::Italic | Face::Light | Face::Digits | Face::Others => {
                FontWeight::NORMAL
            }
            Face::Bold | Face::Black | Face::Item => FontWeight::BOLD,
        },
        font_size: FontSize::Vh(caption.system_size() / 10.8),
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
    let paint = |color: Color| TextColor(faded(tint.over(color), opacity));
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

fn faded(color: Color, opacity: f32) -> Color {
    color.with_alpha(color.alpha() * opacity)
}

type Fading<'a> = (&'a Opacity, &'a Tint, &'a Drawn, &'a Caption);

/// Changes how strong and in which colour a text shows without drawing it again.
fn fade_captions(
    captions: Query<Fading, Or<(Changed<Opacity>, Changed<Tint>)>>,
    mut pictures: Query<&mut ImageNode>,
    mut texts: Query<&mut TextColor>,
    children: Query<&Children>,
) {
    for (opacity, tint, drawn, caption) in &captions {
        if let Ok(mut picture) = pictures.get_mut(drawn.child) {
            picture.color = tint.0.with_alpha(opacity.0);
            continue;
        }
        let spans = children.get(drawn.child).into_iter().flatten();
        let pieces = std::iter::once(drawn.child).chain(spans.copied());
        for (piece, (_, color)) in pieces.zip(&caption.spans) {
            if let Ok(mut text) = texts.get_mut(piece) {
                text.0 = faded(tint.over(*color), opacity.0);
            }
        }
    }
}

/// Bevy keeps the letters of every font and size for ever, in pictures of at least 1 MiB. It
/// also takes a font of the system for another one when no new text has needed it for two
/// frames, so each such text would leave new pictures behind. Only what a text still shows may
/// stay.
fn forget_unused_letters(mut fonts: ResMut<FontAtlasSet>, texts: Query<&TextLayoutInfo>) {
    let letters = texts.iter().flat_map(|text| &text.glyphs);
    let used: HashSet<_> = letters.map(|letter| letter.atlas_info.texture).collect();
    let fonts = fonts.bypass_change_detection();
    fonts.retain(|_, pictures| {
        let mut pictures = pictures.iter();
        pictures.any(|picture| used.contains(&picture.texture.id()))
    });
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
            // Otherwise a new picture would only be there one frame later: a node must know
            // its camera, and the graphics card must have the picture.
            .before(UiSystems::Prepare)
            .before(AssetEventSystems),
    );
    app.add_systems(
        Last,
        forget_unused_letters.run_if(resource_exists_and_changed::<FontAtlasSet>),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::text::{
        FontAtlas, FontAtlasKey, FontHinting, FontSmoothing, GlyphAtlasInfo, PositionedGlyph,
    };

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

    #[test]
    fn names_in_other_alphabets_get_smaller_letters() {
        let size = |text: &str, smallest| {
            let caption = Caption::new(text, 20.0, Color::WHITE).fitting(100.0, smallest);
            caption.system_size()
        };
        let full = 20.0 * SYSTEM_FONT_SHARE;
        assert_eq!(size("", 5.0), full);
        assert_eq!(size("\u{87f9}\u{87f9}", 5.0), full);
        assert_eq!(size(&"\u{87f9}".repeat(7), 5.0), 14.0);
        let ten = "\u{87f9}".repeat(10);
        assert_eq!(size(&ten, 5.0), 10.0);
        assert_eq!(size(&ten, 16.0), 16.0 * SYSTEM_FONT_SHARE);
        // Nothing else is made smaller, but a line that is cut ends at its width.
        let cut = Caption::new(ten, 20.0, Color::WHITE).cut(100.0);
        assert_eq!((cut.system_size(), cut.longest_line()), (full, Some(100.0)));
    }

    #[test]
    fn only_letters_that_show_are_kept() {
        let mut app = App::new();
        app.init_resource::<Assets<Image>>()
            .init_resource::<FontAtlasSet>();
        install(&mut app);
        let world = app.world_mut();
        let pictures = [0, 1].map(|id| {
            let mut images = world.resource_mut::<Assets<Image>>();
            let font = FontAtlas::new(&mut images, UVec2::splat(8), FontSmoothing::AntiAliased);
            let picture = font.texture.id();
            let key = FontAtlasKey {
                id,
                index: 0,
                font_size_bits: 20.0_f32.to_bits(),
                variations_hash: 0,
                hinting: FontHinting::Disabled,
                font_smoothing: FontSmoothing::AntiAliased,
            };
            let mut fonts = world.resource_mut::<FontAtlasSet>();
            fonts.insert(key, vec![font]);
            picture
        });
        let letter = PositionedGlyph {
            position: Vec2::ZERO,
            atlas_info: GlyphAtlasInfo {
                texture: pictures[1],
                rect: Rect::default(),
                offset: Vec2::ZERO,
                is_alpha_mask: true,
            },
            section_index: 0,
            line_index: 0,
        };
        let glyphs = vec![letter];
        let text = TextLayoutInfo {
            glyphs,
            ..default()
        };
        let text = world.spawn(text).id();
        let kept = |world: &mut World| -> Vec<u32> {
            world.run_schedule(Last);
            let fonts = world.resource::<FontAtlasSet>();
            fonts.keys().map(|key| key.id).collect()
        };
        assert_eq!(kept(world), [1]);
        // The next text that is written lets the others go.
        world.despawn(text);
        assert_eq!(kept(world), [1]);
        world.resource_mut::<FontAtlasSet>().set_changed();
        assert_eq!(kept(world), Vec::<u32>::new());
    }

    /// A font whose letters are all half as wide as they are high. All of them share one piece
    /// of its picture.
    fn font(letters: &str) -> FontData {
        let glyph = serde_json::json!({
            "w": 5.0, "h": 5.0, "bx": 0.0, "by": 5.0, "adv": 5.0,
            "rx": 4, "ry": 0, "rw": 5, "rh": 5, "scale": 1.0, "cscale": 1.0,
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

    fn fonts(font: &FontData) -> Fonts<'_> {
        Fonts {
            main: Letters {
                face: Face::Regular,
                font,
                atlas: &[],
            },
            others: None,
        }
    }

    #[test]
    fn letters_stand_on_their_lines() {
        let font = font("abc");
        let fonts = fonts(&font);
        let caption = Caption::new("abca\nb", 10.0, Color::WHITE).side(Side::Right);
        let layout = lay_out(&fonts, &caption, 2.0).unwrap();
        assert_eq!(layout.size, Vec2::new(40.0, 48.0));
        assert_eq!(layout.step, 24.0);
        let stamps = layout.stamps(&fonts);
        // Each picture has a border of one point, which is 2 large here. The first line is 18
        // below the top.
        let place = |x: f32, line: f32| Rect::new(x - 2.0, line - 12.0, x + 12.0, line + 2.0);
        let places: Vec<Rect> = stamps.iter().map(|stamp| stamp.place).collect();
        assert_eq!(
            places,
            [
                place(0.0, 18.0),
                place(10.0, 18.0),
                place(20.0, 18.0),
                place(30.0, 18.0),
                place(30.0, 42.0),
            ]
        );
        // The rows of the font count from below.
        assert_eq!(
            stamps[0].source,
            Rect::new(3.0 / 16.0, 10.0 / 16.0, 10.0 / 16.0, 17.0 / 16.0)
        );
        assert!(stamps.iter().all(|stamp| !stamp.is_other));
    }

    #[test]
    fn a_long_name_is_cut_alike_in_every_size() {
        let font = font("ab…");
        let fonts = fonts(&font);
        let count = |text: &str, size: f32| {
            let caption = Caption::new(text, 0.4, Color::WHITE).cut(1.1);
            let layout = lay_out(&fonts, &caption, size / 0.4).unwrap();
            assert!(layout.size.x <= 1.1 * size / 0.4);
            layout.letters.len()
        };
        // Five letters have room. The last one is the ellipsis if there are more.
        for size in [0.4, 1.0, 38.0, 128.0] {
            assert_eq!(count("abab", size), 4);
            assert_eq!(count("ababa", size), 5);
            assert_eq!(count("abababab", size), 5);
        }
    }

    #[test]
    fn a_line_whose_letters_cannot_get_smaller_is_cut() {
        let font = font("ab…");
        let fonts = fonts(&font);
        for scale in [0.71, 1.0, 1.333] {
            for (number, size, left) in [
                (10, 20.0, 10),
                (13, 15.385, 13),
                (20, 10.0, 20),
                // The last one is the ellipsis.
                (21, 10.0, 20),
                (32, 10.0, 20),
            ] {
                let caption = Caption::new("a".repeat(number), 20.0, Color::WHITE);
                let layout = lay_out(&fonts, &caption.fitting(100.0, 10.0), scale).unwrap();
                assert_eq!(layout.letters.len(), left, "{number} letters");
                assert!((layout.letter_size / scale - size).abs() < 0.001);
                assert!((layout.size.x / scale - 100.0).abs() < 0.01);
            }
        }
    }

    #[test]
    fn a_block_gets_the_largest_letters_that_fit() {
        let font = font("ab ");
        let fonts = fonts(&font);
        let size = |text: &str, letters, width, height| {
            let caption = Caption::new(text, letters, Color::WHITE);
            fitting_size(&fonts, &caption.within(width, height, 0.1 * letters)).unwrap()
        };
        // A letter is half as wide as the text is high, and a line 1.2 times as high.
        assert_eq!(size("aa bb", 10.0, 25.0, 12.0), 10.0);
        // Two lines, and only the height is too small.
        assert!((size("aa bb", 10.0, 11.0, 12.0) - 5.0).abs() < 0.02);
        // Only its longest word is too long.
        assert!((size("aaaa bb", 10.0, 10.0, 100.0) - 5.0).abs() < 0.02);
        // Whatever the unit is.
        assert!((size("aaaa bb", 0.1, 0.1, 1.0) - 0.05).abs() < 0.0002);
        assert_eq!(size("aaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 10.0, 1.0, 1.0), 1.0);
    }

    #[test]
    fn a_star_stands_behind_a_name_that_has_room() {
        let font = font("ab…");
        let mut fonts = fonts(&font);
        let clear = [0; 16 * 16 * 4];
        fonts.main.atlas = &clear;
        assert!(fonts.has(STAR));
        let lay_out = |name: &str| {
            let text = format!("{name}{STAR}");
            let caption = Caption::new(text, 20.0, Color::BLACK).cut(39.0);
            let layout = lay_out(&fonts, &caption, 1.0).unwrap();
            let canvas = draw(&layout, &caption);
            let last = layout.letters.last().unwrap();
            (matches!(last.0.shape, Shape::Star), last.1, canvas)
        };
        let (is_star, start, canvas) = lay_out("ab");
        assert!(is_star);
        assert_eq!(start.x, 20.0);
        let is_painted = |x: f32, y: f32| {
            let [x, y] = [start.x + x, start.y + y].map(|at| (at + BORDER) as usize);
            canvas.pixels[y * canvas.width + x][3] > 0.5
        };
        // Its middle, the point at the top, and the room beside that and between its feet.
        let [x, y] = [0.5 * STAR_ADVANCE, -STAR_HEIGHT].map(|share| 20.0 * share);
        assert!(is_painted(x, y) && is_painted(x, y - 4.5));
        assert!(!is_painted(x - 4.0, y - 4.5) && !is_painted(x, y + 4.5));
        // It goes before a letter does.
        assert!(!lay_out("aba").0);
    }

    #[test]
    fn pages_are_a_disc_and_rings() {
        let font = font("a");
        let fonts = fonts(&font);
        assert!(fonts.has(PAGE_HERE) && fonts.has(OTHER_PAGE));
        let text = String::from_iter([PAGE_HERE, OTHER_PAGE]);
        let caption = Caption::new(text, 40.0, Color::BLACK);
        let layout = lay_out(&fonts, &caption, 1.0).unwrap();
        let canvas = draw(&layout, &caption);
        for (sign, is_filled) in [(0, true), (1, false)] {
            let start = layout.letters[sign].1;
            assert_eq!(start.x, 40.0 * PAGE_ADVANCE * sign as f32);
            let middle = start + 40.0 * Vec2::new(0.5 * PAGE_ADVANCE, -PAGE_HEIGHT);
            let is_painted = |right: f32| {
                let [x, y] = [middle.x + 40.0 * right, middle.y].map(|at| (at + BORDER) as usize);
                canvas.pixels[y * canvas.width + x][3] > 0.5
            };
            assert_eq!(is_painted(0.0), is_filled);
            assert!(is_painted(0.5 * (PAGE_HOLE + PAGE_RADIUS)));
        }
    }

    #[test]
    fn no_picture_is_too_large_for_the_graphics_card() {
        let layout = Layout {
            letters: Vec::new(),
            letter_size: 20.0,
            size: Vec2::new(40.0, 300_000.0),
            step: 20.0,
        };
        let canvas = draw(&layout, &Caption::new("", 20.0, Color::WHITE));
        assert_eq!((canvas.width, canvas.height), (56, 8192));
    }

    #[test]
    fn spaces_at_the_end_have_no_width() {
        assert_eq!(line_width(&letters("ab  ")), 20.0);
        assert_eq!(line_width(&letters("  ")), 0.0);
        assert_eq!(line_width(&[]), 0.0);
    }
}
