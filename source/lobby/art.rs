//! The original's pictures, letters, texts and sounds for online play. A thread reads them
//! (`importers/import_online.py`) when somebody opens a window that needs them, and the
//! windows show them as soon as they are there.

use super::winner::PLAYGROUND;
use crate::{
    map::import::{ensure_map_imported, has_format, is_map_imported, python},
    sound::{PcmClip, decode_pcm_chunk},
    ui::{
        canvas::PICTURE_FORMAT,
        caption::{Face, MoreFonts},
        copies::with_smaller_copies,
        menu::FontData,
    },
};
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageSampler, ImageType},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension},
};
use fps_controller::net::{loot::Rarity, tables::MAPS, wardrobe::Kind};
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};

/// `FORMAT` in the importer.
const FORMAT: u32 = 9;

/// Pictures that the main menu uses as well: its name and size there, and ours.
const MENU_PICTURES: [(&str, [u32; 2], &str); 4] = [
    ("gradient_left", [1000, 1000], "long_fade_left"),
    ("vignette", [2048, 1024], "vignette"),
    ("square_shadow", [512, 512], "shadow"),
    ("logo", [2048, 2048], "logo"),
];

/// Pictures of which the original has smaller copies (`m_MipCount`). The edges of the others are a
/// little rough wherever they show far smaller than they are.
const WITH_COPIES: [&str; 11] = [
    "arrow",
    "cut",
    "dark_edge",
    "drop_down",
    "exit",
    "hole",
    "no_microphone",
    "plus",
    "shadow",
    "vignette",
    // The importer puts this sheet together, out of larger pictures.
    "thumbnails",
];

const FACES: [(&str, Face); 6] = [
    ("regular", Face::Regular),
    ("light", Face::Light),
    ("black", Face::Black),
    ("atkinson", Face::Item),
    ("mono", Face::Digits),
    ("others", Face::Others),
];

/// Shows a picture of the original. Until it has been read, nothing is there.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(ImageNode)]
pub struct Picture(pub &'static str);

/// Takes the place of a [`Picture`] until that has been read, which takes about 20 seconds when
/// the program is started for the first time.
#[derive(Component)]
pub struct StandIn(pub &'static str);

/// What a mode is called and how it is played, in the original's words.
#[derive(Deserialize, Debug, Clone)]
pub struct ModeText {
    pub name: String,
    pub description: String,
    /// `GameModeData.music`: which of the music groups plays.
    pub music: usize,
}

/// Something that players can own (`CosmeticItem`).
#[derive(Deserialize, Debug, Clone)]
pub struct Good {
    pub name: String,
    /// It has the marks of TextMesh Pro for colours in it.
    pub description: String,
    pub kind: Kind,
    pub rarity: Rarity,
    /// Its place on the sheet "goods" with the pictures of all this, if it has one.
    place: Option<u32>,
}

impl Good {
    #[cfg(test)]
    pub fn new(name: &str, rarity: Rarity) -> Self {
        Self::of_kind(Kind::Box, name, rarity)
    }

    #[cfg(test)]
    pub fn of_kind(kind: Kind, name: &str, rarity: Rarity) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            kind,
            rarity,
            place: None,
        }
    }

    /// Where its picture is on that sheet.
    pub fn picture(&self) -> ImageNode {
        const SIZE: f32 = 200.0;
        const COLUMNS: u32 = 10;
        let Some(place) = self.place else {
            return ImageNode {
                color: Color::NONE,
                ..default()
            };
        };
        let corner = SIZE * UVec2::new(place % COLUMNS, place / COLUMNS).as_vec2();
        ImageNode {
            rect: Some(Rect::from_corners(corner, corner + SIZE)),
            ..default()
        }
    }
}

#[derive(Deserialize)]
struct Contents {
    modes: Vec<ModeText>,
    items: Vec<String>,
    /// By the numbers that Steam gives them.
    goods: HashMap<i32, Good>,
    /// `Chatbox.profanityList`.
    chat_words: Vec<String>,
    fonts: HashMap<String, FontData>,
    sounds: Vec<String>,
    pictures: HashMap<String, [u32; 2]>,
}

/// Everything that the thread has read.
struct Read {
    contents: Contents,
    pictures: Vec<(String, Image)>,
    atlases: Vec<(Face, Vec<u8>)>,
    sounds: Vec<PcmClip>,
}

#[derive(Default)]
enum Reading {
    #[default]
    NotAsked,
    Running(JoinHandle<io::Result<Read>>),
    Over,
}

#[derive(Resource, Default)]
pub struct Art {
    reading: Reading,
    pictures: HashMap<String, Handle<Image>>,
    sounds: HashMap<String, Handle<PcmClip>>,
    modes: Vec<ModeText>,
    items: Vec<String>,
    goods: HashMap<i32, Good>,
    chat_words: Vec<String>,
    asked_for_maps: bool,
    maps: Arc<MapCount>,
}

/// How many of the maps can be loaded without reading the original's files first, and how
/// many cannot be read at all.
#[derive(Default)]
struct MapCount {
    ready: AtomicUsize,
    unreadable: AtomicUsize,
}

impl Art {
    /// Knows nothing but these things that players can own.
    #[cfg(test)]
    pub fn with_goods(goods: impl IntoIterator<Item = (i32, Good)>) -> Self {
        Self {
            goods: goods.into_iter().collect(),
            ..default()
        }
    }

    /// Starts to read the pictures, letters, texts and sounds, unless that has happened before.
    pub fn ask_for_pictures(&mut self) {
        if matches!(self.reading, Reading::NotAsked) {
            self.reading = Reading::Running(thread::spawn(read));
        }
    }

    /// The same for all that is needed in a lobby.
    pub fn ask(&mut self) {
        self.ask_for_pictures();
        if !self.asked_for_maps {
            self.asked_for_maps = true;
            let maps = self.maps.clone();
            thread::spawn(move || prepare_maps(&maps));
        }
    }

    pub fn picture(&self, name: &str) -> Option<&Handle<Image>> {
        self.pictures.get(name)
    }

    pub fn sound(&self, name: &str) -> Option<&Handle<PcmClip>> {
        self.sounds.get(name)
    }

    /// The mode with this network number.
    pub fn mode(&self, number: i32) -> Option<&ModeText> {
        self.modes.get(usize::try_from(number).ok()?)
    }

    pub fn item_name(&self, item: i32) -> Option<&str> {
        let name = self.items.get(usize::try_from(item).ok()?);
        name.map(String::as_str)
    }

    /// What Steam knows by this number. `None` if there is no such thing.
    pub fn good(&self, item: i32) -> Option<&Good> {
        self.goods.get(&item)
    }

    /// It is still being read.
    pub fn is_on_its_way(&self) -> bool {
        matches!(self.reading, Reading::Running(_))
    }

    /// Words that the original replaces in what its player writes.
    pub fn chat_words(&self) -> &[String] {
        &self.chat_words
    }

    /// A round starts late on maps that are not ready.
    pub fn missing_maps(&self) -> usize {
        let ready = self.maps.ready.load(Ordering::Relaxed);
        MAPS.len().saturating_sub(ready + self.unreadable_maps())
    }

    pub fn unreadable_maps(&self) -> usize {
        self.maps.unreadable.load(Ordering::Relaxed)
    }
}

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/online")
}

/// Runs the importer if that has not happened yet, and reads its files.
fn read() -> io::Result<Read> {
    let folder = folder();
    let list = folder.join("scene.json");
    if !has_format(&list, FORMAT) {
        let status = python("import_online.py")
            .arg(crate::effect::game_data())
            .arg(&folder)
            .status()?;
        if !status.success() {
            return Err(io::Error::other("import_online.py failed"));
        }
    }
    let contents: Contents = serde_json::from_slice(&fs::read(list)?)?;
    let mut pictures = Vec::new();
    for (name, size) in &contents.pictures {
        if !name.starts_with("font_") {
            pictures.push((name.clone(), read_picture(&folder, name, *size)?));
        }
    }
    let menu = folder.with_file_name("menu");
    for (file, size, name) in MENU_PICTURES {
        pictures.push((name.to_owned(), read_picture(&menu, file, size)?));
    }
    let mut atlases = Vec::new();
    for (name, face) in FACES {
        atlases.push((face, fs::read(folder.join(format!("font_{name}.rgba")))?));
    }
    let bytes = fs::read(folder.join("sounds.bin"))?;
    let mut rest = &bytes[..];
    let sounds = contents.sounds.iter();
    let sounds = sounds
        .map(|name| decode_pcm_chunk(&mut rest, name))
        .collect::<io::Result<_>>()?;
    Ok(Read {
        contents,
        pictures,
        atlases,
        sounds,
    })
}

/// Reads all maps from the original's files, one after the other. That takes a few minutes,
/// but only once.
fn prepare_maps(maps: &MapCount) {
    let missing: Vec<u32> = MAPS
        .iter()
        .map(|map| map.scene)
        .filter(|&scene| !is_map_imported(scene))
        .collect();
    maps.ready
        .store(MAPS.len() - missing.len(), Ordering::Relaxed);
    // A game that is nearly over can be joined, too.
    if let Err(error) = ensure_map_imported(PLAYGROUND) {
        warn!("The win screen cannot be prepared: {error}");
    }
    for scene in missing {
        let count = match ensure_map_imported(scene) {
            Ok(_) => &maps.ready,
            Err(error) => {
                warn!("level{scene} cannot be prepared: {error}");
                &maps.unreadable
            }
        };
        count.fetch_add(1, Ordering::Relaxed);
    }
}

fn read_picture(folder: &Path, name: &str, [width, height]: [u32; 2]) -> io::Result<Image> {
    let pixels = fs::read(folder.join(format!("{name}.rgba")))?;
    if pixels.len() != 4 * width as usize * height as usize {
        return Err(io::Error::other(format!("{name}.rgba has a wrong size")));
    }
    Ok(prepared(name, pixels, [width, height]))
}

/// The pictures of all items show hard pixels (`m_FilterMode` 0), except the one of the snowball.
fn has_hard_pixels(name: &str) -> bool {
    name.starts_with("item_") && name != "item_9"
}

fn prepared(name: &str, pixels: Vec<u8>, [width, height]: [u32; 2]) -> Image {
    if WITH_COPIES.contains(&name) {
        return with_smaller_copies(pixels, width, height);
    }
    let size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let usage = RenderAssetUsages::RENDER_WORLD;
    let mut image = Image::new(size, TextureDimension::D2, pixels, PICTURE_FORMAT, usage);
    image.sampler = if has_hard_pixels(name) {
        ImageSampler::nearest()
    } else {
        ImageSampler::linear()
    };
    image
}

/// The picture of a map that fills the screen while the map is loaded.
pub fn map_picture(map: i32) -> Option<Image> {
    let file = folder().join(format!("maps/{map}.png"));
    let bytes = fs::read(file).ok()?;
    let is_light = false;
    Image::from_buffer(
        &bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        is_light,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    )
    .ok()
}

/// Where a map is on the sheet of small map pictures.
pub fn thumbnail(map: usize) -> ImageNode {
    let size = Vec2::new(240.0, 135.0);
    let corner = Vec2::new((map % 8) as f32, (map / 8) as f32) * size;
    ImageNode {
        rect: Some(Rect::from_corners(corner, corner + size)),
        ..default()
    }
}

fn take_art(
    mut art: ResMut<Art>,
    mut fonts: ResMut<MoreFonts>,
    mut images: ResMut<Assets<Image>>,
    mut clips: ResMut<Assets<PcmClip>>,
) {
    if !matches!(&art.reading, Reading::Running(thread) if thread.is_finished()) {
        return;
    }
    let Reading::Running(thread) = std::mem::replace(&mut art.reading, Reading::Over) else {
        return;
    };
    let read = match thread.join() {
        Ok(Ok(read)) => read,
        Ok(Err(error)) => return error!("Online play has no pictures and sounds: {error}"),
        Err(_) => return error!("Online play has no pictures and sounds"),
    };
    let Contents {
        modes,
        items,
        goods,
        chat_words,
        fonts: mut letters,
        sounds,
        ..
    } = read.contents;
    (art.modes, art.items, art.chat_words) = (modes, items, chat_words);
    art.goods = goods;
    let pictures = read.pictures.into_iter();
    art.pictures = pictures
        .map(|(name, image)| (name, images.add(image)))
        .collect();
    let named = sounds.into_iter().zip(read.sounds);
    art.sounds = named.map(|(name, clip)| (name, clips.add(clip))).collect();
    for ((name, face), (_, atlas)) in FACES.into_iter().zip(read.atlases) {
        if let Some(font) = letters.remove(name) {
            fonts.0.insert(face, (font, atlas));
        }
    }
}

fn show_pictures(art: Res<Art>, mut pictures: Query<(Ref<Picture>, &mut ImageNode)>) {
    for (picture, mut node) in &mut pictures {
        if (picture.is_changed() || art.is_changed())
            && let Some(image) = art.picture(picture.0)
        {
            node.image = image.clone();
            // `RawImage` always takes the shape of its box.
            node.image_mode = NodeImageMode::Stretch;
        }
    }
}

fn show_stand_ins(art: Res<Art>, mut stand_ins: Query<(Ref<StandIn>, &mut Node)>) {
    for (stand_in, mut node) in &mut stand_ins {
        if stand_in.is_added() || art.is_changed() {
            node.display = match art.picture(stand_in.0) {
                Some(_) => Display::None,
                None => Display::Flex,
            };
        }
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<Art>()
        .add_systems(
            Update,
            take_art.run_if(|art: Res<Art>| matches!(art.reading, Reading::Running(_))),
        )
        .add_systems(
            PostUpdate,
            (show_pictures, show_stand_ins).before(bevy::ui::UiSystems::Content),
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::image::ImageFilterMode;

    #[test]
    fn a_letter_stands_in_for_a_picture_that_has_not_been_read() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Art>()
            .add_systems(Update, show_stand_ins);
        let hidden = Node {
            display: Display::None,
            ..default()
        };
        let show = |app: &mut App| {
            let letter = app.world_mut().spawn((StandIn("exit"), hidden.clone()));
            let letter = letter.id();
            app.update();
            letter
        };
        let look = |app: &App, letter| app.world().get::<Node>(letter).unwrap().display;
        let early = show(&mut app);
        assert_eq!(look(&app, early), Display::Flex);

        let mut art = app.world_mut().resource_mut::<Art>();
        art.pictures.insert("exit".into(), Handle::default());
        let late = show(&mut app);
        for letter in [early, late] {
            assert_eq!(look(&app, letter), Display::None);
        }
    }

    #[test]
    fn pictures_get_as_rough_as_in_the_original() {
        for (name, copies, filter) in [
            ("ring", 1, ImageFilterMode::Linear),
            ("exit", 4, ImageFilterMode::Linear),
            ("item_2", 1, ImageFilterMode::Nearest),
            ("item_9", 1, ImageFilterMode::Linear),
        ] {
            let image = prepared(name, vec![255; 4 * 8 * 8], [8, 8]);
            assert_eq!(image.texture_descriptor.mip_level_count, copies, "{name}");
            let ImageSampler::Descriptor(sampler) = image.sampler else {
                panic!("{name} has no sampler");
            };
            assert_eq!(sampler.mag_filter, filter, "{name}");
            assert_eq!(sampler.min_filter, filter, "{name}");
            // "Bilinear" looks into one of the copies, not between two of them.
            let is_bilinear = sampler.mipmap_filter == ImageFilterMode::Nearest;
            assert!(is_bilinear || copies == 1, "{name}");
        }
    }

    #[test]
    fn every_map_has_its_place_on_the_sheet() {
        let place = thumbnail(MAPS.len() - 1).rect.expect("a part of the sheet");
        assert!(place.max.x <= 1920.0 && place.max.y <= 1080.0);
    }
}
