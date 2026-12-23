//! For tests: windows on a screen that nobody sees, and where their pieces come to stand there.

use super::{
    caption,
    menu::{FontData, MenuFonts},
};
use bevy::{
    audio::AudioPlugin,
    log::LogPlugin,
    prelude::*,
    render::{
        RenderPlugin,
        settings::{RenderCreation, WgpuSettings},
    },
    ui::widget::ImageNodeSize,
    window::WindowResolution,
    winit::WinitPlugin,
};

/// Places are rounded to whole pixels, so there are four in each unit of the original's canvas.
const PIXELS_PER_UNIT: u32 = 4;
/// Frames until everything that has been spawned stands in its place.
const FRAMES: usize = 4;
/// Both edges of a piece can be moved by half a pixel.
const NEARLY: f32 = 1.01 / PIXELS_PER_UNIT as f32;

pub struct Stage(App);

impl Stage {
    /// `install` adds what the windows of the test need.
    pub fn new(install: impl FnOnce(&mut App)) -> Self {
        let without_graphics = WgpuSettings {
            backends: None,
            ..default()
        };
        let drawing = RenderPlugin {
            render_creation: RenderCreation::Automatic(Box::new(without_graphics)),
            ..default()
        };
        let [width, height] = [1920, 1080].map(|side| side * PIXELS_PER_UNIT);
        let window = Window {
            resolution: WindowResolution::new(width, height).with_scale_factor_override(1.0),
            ..default()
        };
        let windows = WindowPlugin {
            primary_window: Some(window),
            ..default()
        };
        let plugins = DefaultPlugins
            .set(drawing)
            .set(windows)
            .disable::<WinitPlugin>()
            .disable::<AudioPlugin>()
            .disable::<LogPlugin>();
        let mut app = App::new();
        app.add_plugins(plugins).insert_resource(fonts());
        caption::install(&mut app);
        install(&mut app);
        app.world_mut().spawn(Camera2d);
        app.finish();
        app.cleanup();
        Self(app)
    }

    pub fn world(&mut self) -> &mut World {
        self.0.world_mut()
    }

    pub fn run(&mut self) {
        for _ in 0..FRAMES {
            self.0.update();
        }
    }

    /// The only entity that has exactly this.
    pub fn find<C: Component + PartialEq + std::fmt::Debug>(&mut self, wanted: &C) -> Entity {
        let world = self.world();
        let mut all = world.query::<(Entity, &C)>();
        let found = all
            .iter(world)
            .filter(|(_, component)| *component == wanted);
        let found: Vec<Entity> = found.map(|(entity, _)| entity).collect();
        assert_eq!(found.len(), 1, "of {wanted:?}");
        found[0]
    }

    /// The only text that says this.
    pub fn find_text(&mut self, wanted: &str) -> Entity {
        let world = self.world();
        let mut all = world.query::<(Entity, &caption::Caption)>();
        let found = all.iter(world).filter(|(_, caption)| {
            let texts = caption.spans.iter().map(|(text, _)| text.as_str());
            texts.collect::<String>() == wanted
        });
        let found: Vec<Entity> = found.map(|(entity, _)| entity).collect();
        assert_eq!(found.len(), 1, "of \"{wanted}\"");
        found[0]
    }

    /// Left, top, width and height of what shows, in units.
    pub fn place(&self, entity: Entity) -> [f32; 4] {
        let world = self.0.world();
        let mut size = world.get::<ComputedNode>(entity).unwrap().size;
        if let Some(image) = world.get::<ImageNode>(entity)
            && matches!(image.image_mode, NodeImageMode::Auto)
        {
            // Such a picture keeps its shape. The rest of its box stays empty.
            let picture = world.get::<ImageNodeSize>(entity).unwrap().size();
            let picture = picture.as_vec2().max(Vec2::ONE);
            size = picture * (size / picture).min_element();
        }
        let place = world.get::<UiGlobalTransform>(entity).unwrap();
        let corner = place.translation - 0.5 * size;
        [corner.x, corner.y, size.x, size.y].map(|side| side / PIXELS_PER_UNIT as f32)
    }

    /// What it lies on.
    pub fn below(&self, entity: Entity) -> Entity {
        self.0.world().get::<ChildOf>(entity).unwrap().parent()
    }

    /// The last thing that lies on it.
    pub fn top(&self, entity: Entity) -> Entity {
        let children = self.0.world().get::<Children>(entity).unwrap();
        *children.last().unwrap()
    }

    pub fn assert_place(&self, entity: Entity, expected: [f32; 4], name: &str) {
        let place = self.place(entity);
        let ways = place
            .iter()
            .zip(expected)
            .map(|(is, should)| (is - should).abs());
        let is_there = ways.fold(0.0, f32::max) <= NEARLY;
        assert!(is_there, "{name} is at {place:?} instead of {expected:?}");
    }
}

/// Lines are as high as in the original's fonts, but all letters are half as wide as they are
/// high.
fn font() -> FontData {
    let glyph = serde_json::json!({
        "w": 5.0, "h": 5.0, "bx": 0.0, "by": 5.0, "adv": 5.0,
        "rx": 4, "ry": 0, "rw": 5, "rh": 5, "scale": 1.0, "cscale": 1.0,
    });
    let chars = (32..127).map(|letter: u32| (letter.to_string(), glyph.clone()));
    let font = serde_json::json!({
        "point_size": 10, "line_height": 11.71875, "ascent": 9.277, "descent": -2.441,
        "atlas_size": 16, "padding": 1,
        "chars": chars.collect::<serde_json::Map<_, _>>(),
    });
    serde_json::from_value(font).unwrap()
}

fn fonts() -> MenuFonts {
    let atlas = vec![0; 4 * 16 * 16];
    MenuFonts {
        bold: font(),
        bold_atlas: atlas.clone(),
        italic: font(),
        italic_atlas: atlas,
    }
}
