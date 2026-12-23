//! What stands on canvases in a map and never changes: a few texts, like the sign of the saloon
//! (level9), and the black fields below both countdowns of the stage (level43). They come from
//! `importers/map_canvases.py`. What scripts write on the walls is in `lobby/signs.rs`.

use super::scene::MapAssets;
use crate::{
    light::lit,
    ui::{
        caption::{Caption, Face, Side},
        writing::Writing,
    },
};
use bevy::{
    light::{NotShadowCaster, NotShadowReceiver},
    prelude::*,
};
use fps_controller::online::level::OfMap;
use serde::Deserialize;

/// The section `canvases` of a map.
#[derive(Deserialize, Default)]
pub struct CanvasData {
    fields: Vec<FieldData>,
    texts: Vec<TextData>,
}

/// Where a rectangle stands: x to the right, y up, z towards the reader.
#[derive(Deserialize)]
struct Place {
    center: Vec3,
    rotation: Quat,
    /// In metres.
    size: Vec2,
}

/// A rectangle of one colour.
#[derive(Deserialize)]
struct FieldData {
    #[serde(flatten)]
    place: Place,
    color: [f32; 4],
}

/// Lines with letters of one size, in the middle of a rectangle.
#[derive(Deserialize)]
struct TextData {
    #[serde(flatten)]
    place: Place,
    text: String,
    face: Face,
    /// In metres. Lines that are longer than the rectangle is wide break.
    font_size: f32,
    color: [f32; 4],
}

impl Place {
    fn transform(&self) -> Transform {
        Transform::from_translation(self.center).with_rotation(self.rotation)
    }
}

impl TextData {
    fn writing(self) -> Writing {
        let caption = Caption::new(self.text, self.font_size, written(self.color))
            .face(self.face)
            .side(Side::Middle)
            .wrapped(self.place.size.x);
        Writing::new(caption)
    }
}

fn written([red, green, blue, alpha]: [f32; 4]) -> Color {
    Color::srgba(red, green, blue, alpha)
}

impl CanvasData {
    /// Neither light nor fog reaches any of it.
    pub fn spawn(self, commands: &mut Commands, assets: &mut MapAssets) {
        for field in self.fields {
            // On a canvas both sides can be seen, and these look at the wall behind them.
            let paint = lit(StandardMaterial {
                base_color: written(field.color),
                unlit: true,
                cull_mode: None,
                ..default()
            });
            commands.spawn((
                OfMap,
                Mesh3d(assets.meshes.add(Rectangle::from_size(field.place.size))),
                MeshMaterial3d(assets.paints.plain.add(paint)),
                NotShadowCaster,
                NotShadowReceiver,
                field.place.transform(),
            ));
        }
        for text in self.texts {
            let place = text.place.transform();
            commands.spawn((OfMap, text.writing(), place));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_stands_in_the_middle_of_its_canvas() {
        let written = r#"{"fields": [], "texts": [{"center": [1.0, 2.0, 3.0],
            "rotation": [0.0, 1.0, 0.0, 0.0], "size": [4.0, 1.0], "text": "SALOON",
            "face": "black", "font_size": 0.5, "color": [1.0, 0.5, 0.0, 0.25]}]}"#;
        let mut canvases: CanvasData = serde_json::from_str(written).unwrap();
        let text = canvases.texts.pop().unwrap();
        let place = text.place.transform();
        assert_eq!(place.translation, Vec3::new(1.0, 2.0, 3.0));
        // Its reader stands on the other side.
        assert!((place.rotation * Vec3::Z).abs_diff_eq(Vec3::NEG_Z, 1e-6));
        let caption = Caption::new("SALOON", 0.5, Color::srgba(1.0, 0.5, 0.0, 0.25))
            .face(Face::Black)
            .side(Side::Middle)
            .wrapped(4.0);
        let writing = text.writing();
        assert_eq!(writing, Writing::new(caption));
        assert_eq!(writing.anchor, Vec2::ZERO);
    }

    #[test]
    fn a_field_is_as_large_as_its_canvas() {
        let written = r#"{"texts": [], "fields": [{"center": [0.0, 19.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0], "size": [20.0, 12.0],
            "color": [0.0, 0.0, 0.0, 1.0]}]}"#;
        let canvases: CanvasData = serde_json::from_str(written).unwrap();
        let field = &canvases.fields[0];
        assert_eq!(field.place.size, Vec2::new(20.0, 12.0));
        assert_eq!(field.place.transform().translation, 19.0 * Vec3::Y);
        assert_eq!(super::written(field.color), Color::BLACK);
    }
}
