//! Text in the game's own letters (`TextMeshProUGUI`). Those fonts are pictures of the ASCII
//! letters. All others, for example in a player's name, come from a picture of Liberation
//! Sans, as in the original. A text with a letter that is missing there too uses a font of the
//! system.
//!
//! Here every letter gets its place. [`super::letters`] draws them.

pub use super::signs::{OTHER_PAGE, PAGE_HERE, STAR};

use super::{
    letters::{Pictures, Print, Shade, Style},
    menu::{FontData, GlyphInfo, MenuFonts, UNITS, unit},
    signs::{self, Sign},
};
use bevy::{
    asset::AssetEventSystems,
    picking::Pickable,
    prelude::*,
    text::{FontAtlasSet, FontSource, FontWeight, LineBreak, TextLayoutInfo},
    ui::UiSystems,
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

/// No text of the game comes near this. Whoever sends a longer one must not hold up the others.
const MOST_LETTERS: usize = 4000;
/// Arial's letters are wider than Roboto's.
const SYSTEM_FONT_SHARE: f32 = 0.94;
/// Takes the place of what does not fit into a line.
const ELLIPSIS: char = '…';
/// `<b>` in a font without bold letters of its own gives more room to each letter, in font sizes
/// (`boldSpacing` 7).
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
    /// How large a point of the picture is in a text with letters of this size.
    fn point(&self, glyph: &GlyphInfo, size: f32) -> f32 {
        size / self.font.point_size as f32 * glyph.scale * glyph.cscale
    }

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
        letter == '\n' || Sign::of(letter).is_some() || self.find(letter).is_some()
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
#[require(Node, Visibility, Opacity, Print, Pickable = Pickable::IGNORE)]
pub struct Caption {
    pub spans: Vec<(String, Color)>,
    /// The original's font size, in units of its 1080 lines high canvas.
    pub size: f32,
    pub(super) face: Face,
    side: Side,
    room: Room,
    pub(super) style: Style,
    /// Additional room between letters and between lines, in font sizes.
    spacing: Vec2,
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
            style: Style::default(),
            spacing: Vec2::ZERO,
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

    /// Its strokes get thicker than those of its font.
    pub fn strong(mut self, is_strong: bool) -> Self {
        self.style.is_strong = is_strong;
        self
    }

    /// Black letters lie behind it, to the right and below.
    pub fn shadowed(mut self) -> Self {
        self.style.shade = Shade::Shadow;
        self
    }

    /// Its letters have a dark rim.
    pub fn rimmed(mut self) -> Self {
        self.style.shade = Shade::Rim;
        self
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

    /// Additional room between two letters, in font sizes.
    fn letter_spacing(&self) -> f32 {
        let is_strong = self.style.is_strong;
        self.spacing.x + if is_strong { STRONG_SPACING } else { 0.0 }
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
    Sign(Sign),
    Nothing,
}

struct Letter<'a> {
    shape: Shape<'a>,
    /// Left end in its line.
    x: f32,
    advance: f32,
    color: Color,
    is_space: bool,
    ends_line: bool,
}

/// A letter in a size. `None` if no font has it.
fn letter<'a>(fonts: &Fonts<'a>, letter: char, size: f32, color: Color) -> Option<Letter<'a>> {
    let (shape, advance) = if letter == '\n' {
        (Shape::Nothing, 0.0)
    } else if let Some(sign) = Sign::of(letter) {
        (Shape::Sign(sign), sign.advance() * size)
    } else {
        let (glyph, letters) = fonts.find(letter)?;
        let point = letters.point(glyph, size);
        (Shape::Glyph(glyph, letters), glyph.adv * point)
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

/// Where the letters of a text stand. The origin is its top left corner, and y points down.
pub(super) struct Layout<'a> {
    /// Each letter, and the point on its line at which it begins.
    letters: Vec<(Letter<'a>, Vec2)>,
    letter_size: f32,
    pub size: Vec2,
    /// From one line to the next.
    pub step: f32,
}

/// The picture that a letter comes from.
#[derive(Clone, Copy)]
pub(super) enum Source<'a> {
    Font(Letters<'a>),
    Signs,
}

impl Source<'_> {
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Font(one), Self::Font(other)) => one.face == other.face,
            (Self::Signs, Self::Signs) => true,
            _ => false,
        }
    }
}

/// A piece of a picture with a letter, and where it belongs in a text.
pub(super) struct Stamp<'a> {
    pub from: Source<'a>,
    /// In points of the picture.
    pub piece: Rect,
    pub place: Rect,
    /// How large a point of the picture is in the text.
    pub point: f32,
    pub color: Color,
}

impl<'a> Layout<'a> {
    /// All letters that show. Those of a font take so many points around them along.
    pub fn stamps(&self, border: f32) -> Vec<Stamp<'a>> {
        let stamp = |(letter, start): &(Letter<'a>, Vec2)| {
            let (from, point, piece, place) = match letter.shape {
                Shape::Glyph(glyph, letters) => {
                    let point = letters.point(glyph, self.letter_size);
                    let (piece, place) = cut_out(glyph, letters.font, *start, point, border)?;
                    (Source::Font(letters), point, piece, place)
                }
                Shape::Sign(sign) => {
                    let point = self.letter_size / signs::POINTS;
                    let up = sign.height() * self.letter_size;
                    let middle = start + Vec2::new(0.5 * letter.advance, -up);
                    let piece = sign.source();
                    let place = Rect::from_center_size(middle, point * piece.size());
                    (Source::Signs, point, piece, place)
                }
                Shape::Nothing => return None,
            };
            Some(Stamp {
                from,
                piece,
                place,
                point,
                color: letter.color,
            })
        };
        self.letters.iter().filter_map(stamp).collect()
    }
}

/// The piece of a font's picture that shows a letter, and its place in a text if the letter begins at
/// `start` on its line. `None` for a letter without a picture, like a space.
///
/// The font has two sizes for a letter: its own, and that of its box in the picture, which is one or
/// two points larger. The original puts the one into the place of the other, so that every letter
/// gets a little smaller (`TMP_Text.SaveGlyphVertexInfo` `0x27D740`).
fn cut_out(
    glyph: &GlyphInfo,
    font: &FontData,
    start: Vec2,
    point: f32,
    border: f32,
) -> Option<(Rect, Rect)> {
    if glyph.rw <= 0 || glyph.rh <= 0 {
        return None;
    }
    let top = font.atlas_size as f32 - (glyph.ry + glyph.rh) as f32;
    let corner = Vec2::new(glyph.rx as f32, top);
    let size = Vec2::new(glyph.rw as f32, glyph.rh as f32);
    let piece = Rect::from_corners(corner, corner + size);
    let corner = start + point * Vec2::new(glyph.bx, -glyph.by);
    let size = point * Vec2::new(glyph.w, glyph.h);
    let place = Rect::from_corners(corner, corner + size);
    Some((piece.inflate(border), place.inflate(point * border)))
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

/// The same text in a font of the system, for one with a letter that all the pictures lack.
#[derive(Component)]
struct Substitute(Entity);

type Shown<'a> = (
    Entity,
    Ref<'a, Caption>,
    &'a mut Node,
    &'a mut Print,
    &'a Opacity,
    Option<&'a Substitute>,
);

fn draw_captions(
    mut commands: Commands,
    (menu, more): (Res<MenuFonts>, Res<MoreFonts>),
    mut pictures: ResMut<Pictures>,
    mut images: ResMut<Assets<Image>>,
    mut captions: Query<Shown>,
) {
    for (entity, caption, mut node, mut print, opacity, old) in &mut captions {
        if !caption.is_changed() && !more.is_changed() {
            continue;
        }
        if let Some(old) = old {
            commands.entity(old.0).try_despawn();
            commands.entity(entity).remove::<Substitute>();
        }
        node.flex_shrink = 0.0;
        let fonts = more.of(&menu, caption.face);
        let Some(layout) = lay_out(&fonts, &caption, 1.0) else {
            *print = Print::default();
            let widest = caption.longest_line();
            node.width = caption.width().map_or(auto(), unit);
            node.height = auto();
            node.max_width = widest.map_or(auto(), unit);
            node.overflow = widest.map_or(Overflow::visible(), |_| Overflow::clip_x());
            let text = spawn_system_text(&mut commands, &caption, opacity.0);
            let mut entity = commands.entity(entity);
            entity.add_child(text).insert(Substitute(text));
            continue;
        };
        *print = pictures.print(&layout, caption.style, &mut images);
        (node.width, node.height) = (unit(layout.size.x), unit(layout.size.y));
        (node.max_width, node.overflow) = (auto(), Overflow::visible());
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
        font_size: FontSize::Vh(100.0 * caption.system_size() / UNITS),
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
    if caption.style.shade == Shade::Shadow {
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

type Fading<'a> = (&'a Opacity, &'a Substitute, &'a Caption);

/// Changes how strong a text in a font of the system shows.
fn fade_substitutes(
    captions: Query<Fading, Changed<Opacity>>,
    mut texts: Query<&mut TextColor>,
    children: Query<&Children>,
) {
    for (opacity, Substitute(text), caption) in &captions {
        let spans = children.get(*text).into_iter().flatten();
        let pieces = std::iter::once(*text).chain(spans.copied());
        for (piece, (_, color)) in pieces.zip(&caption.spans) {
            if let Ok(mut text) = texts.get_mut(piece) {
                text.0 = color.with_alpha(color.alpha() * opacity.0);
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
        (draw_captions, fade_substitutes)
            .chain()
            .in_set(CaptionSystems)
            // Otherwise a new text would only be there one frame later: a node must know its
            // camera, and the graphics card must have the pictures of the fonts.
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
            "w": 4.0, "h": 5.0, "bx": 0.0, "by": 5.0, "adv": 5.0,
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
        let stamps = layout.stamps(1.0);
        // They take one point around them along, which is 2 large here. The first line is 18 below
        // the top.
        let place = |x: f32, line: f32| Rect::new(x - 2.0, line - 12.0, x + 10.0, line + 2.0);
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
        // Their pictures are a little wider. The rows of the font count from below.
        assert_eq!(stamps[0].piece, Rect::new(3.0, 10.0, 10.0, 17.0));
        assert_eq!(stamps[0].point, 2.0);
        let is_own = |stamp: &Stamp| stamp.from.is_same(&Source::Font(fonts.main));
        assert!(stamps.iter().all(is_own));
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
    fn a_star_stands_behind_a_name_that_has_room() {
        let font = font("ab…");
        let fonts = fonts(&font);
        assert!(fonts.has(STAR));
        let last_of = |name: &str| {
            let text = format!("{name}{STAR}");
            let caption = Caption::new(text, 20.0, Color::BLACK).cut(39.0);
            let layout = lay_out(&fonts, &caption, 1.0).unwrap();
            layout.stamps(1.0).pop().unwrap()
        };
        let star = last_of("ab");
        assert!(star.from.is_same(&Source::Signs));
        assert_eq!(star.piece, Sign::Star.source());
        // The letters are 20 wide, and their line is 18 below the top.
        let middle = Vec2::new(10.0 * Sign::Star.advance(), -20.0 * Sign::Star.height());
        let middle = Vec2::new(20.0, 18.0) + middle;
        assert!(star.place.center().abs_diff_eq(middle, 1e-4));
        assert!(!last_of("aba").from.is_same(&Source::Signs));
    }

    #[test]
    fn pages_stand_side_by_side() {
        let font = font("a");
        let fonts = fonts(&font);
        assert!(fonts.has(PAGE_HERE) && fonts.has(OTHER_PAGE));
        let text = String::from_iter([PAGE_HERE, OTHER_PAGE]);
        let caption = Caption::new(text, 40.0, Color::BLACK);
        let layout = lay_out(&fonts, &caption, 1.0).unwrap();
        let stamps = layout.stamps(1.0);
        let pieces = [Sign::PageHere, Sign::OtherPage].map(Sign::source);
        assert_eq!([stamps[0].piece, stamps[1].piece], pieces);
        // Points of their picture are 1 large in letters of 40.
        assert_eq!(stamps[1].place.size(), pieces[1].size());
        let step = stamps[1].place.min - stamps[0].place.min;
        assert!(step.abs_diff_eq(Vec2::new(40.0 * Sign::PageHere.advance(), 0.0), 1e-4));
    }

    #[test]
    fn nobody_can_send_a_text_without_an_end() {
        let font = font("a");
        let fonts = fonts(&font);
        let caption = Caption::new("a".repeat(MOST_LETTERS + 1000), 20.0, Color::WHITE);
        for caption in [caption.clone(), caption.wrapped(100.0)] {
            let layout = lay_out(&fonts, &caption, 1.0).unwrap();
            assert_eq!(layout.stamps(1.0).len(), MOST_LETTERS);
        }
    }

    #[test]
    fn spaces_at_the_end_have_no_width() {
        assert_eq!(line_width(&letters("ab  ")), 20.0);
        assert_eq!(line_width(&letters("  ")), 0.0);
        assert_eq!(line_width(&[]), 0.0);
    }
}
