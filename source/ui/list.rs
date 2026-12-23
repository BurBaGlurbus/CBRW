//! Writes where everything of the interface stands, next to every picture of a preview, if the
//! program is started with `--list-ui`. `importers/unity_canvas.py` writes such lists of the
//! original's windows.

use super::{
    caption::{self, Caption, MoreFonts},
    menu::MenuFonts,
};
use crate::lobby::art::Picture;
use bevy::{
    prelude::*, render::view::screenshot::Screenshot, ui::UiSystems, window::PrimaryWindow,
};
use serde_json::{Value, json};
use std::fs;

type Listed<'a> = (
    Entity,
    &'a ComputedNode,
    &'a UiGlobalTransform,
    &'a InheritedVisibility,
    Option<&'a ChildOf>,
    Option<&'a BackgroundColor>,
    Option<&'a ImageNode>,
    Option<&'a Picture>,
    Option<&'a Caption>,
    Option<&'a Text>,
);

fn color(color: Color) -> Value {
    let color = color.to_srgba();
    json!([color.to_hex(), (1000.0 * color.alpha).round() / 1000.0])
}

fn round(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

fn list(
    mut number: Local<u32>,
    window: Single<&Window, With<PrimaryWindow>>,
    nodes: Query<Listed>,
    (menu, more): (Res<MenuFonts>, Res<MoreFonts>),
) {
    *number += 1;
    let mut lines = Vec::new();
    let units = 1080.0 / window.physical_height() as f32;
    for (entity, node, place, visible, parent, ground, image, picture, caption, text) in &nodes {
        if !visible.get() || node.is_empty() {
            continue;
        }
        let size = node.size * units;
        let corner = place.translation * units - 0.5 * size;
        let mut line = json!({
            "id": entity.to_string(),
            "parent": parent.map(|parent| parent.parent().to_string()),
            "rect": ([corner.x, corner.y, size.x, size.y].map(round)),
        });
        if let Some(ground) = ground.filter(|ground| ground.0.alpha() > 0.0) {
            line["ground"] = color(ground.0);
        }
        if let Some(image) = image {
            line["picture"] = json!(picture.map(|picture| picture.0));
            line["tint"] = color(image.color);
        }
        if let Some(text) = text {
            line["text"] = json!(text.0);
        }
        if let Some(caption) = caption {
            let texts = caption.spans.iter().map(|(text, _)| text.as_str());
            line["text"] = json!(texts.collect::<String>());
            line["size"] = json!(caption.size);
            line["color"] = color(caption.main_color());
            let fonts = more.of(&menu, caption.face);
            if let Some(layout) = caption::lay_out(&fonts, caption, 1.0) {
                line["font"] = json!(format!("{:?}", fonts.main.face));
                let rows = layout.rows();
                let rows = rows.into_iter().map(|[x, base, width]| {
                    json!([round(corner.x + x), round(corner.y + base), round(width)])
                });
                line["lines"] = json!(rows.collect::<Vec<_>>());
                line["letters"] = json!(round(layout.letter_size()));
            }
        }
        lines.push(line.to_string());
    }
    let file = format!("target/ui-{:02}.json", *number);
    if let Err(error) = fs::write(&file, format!("[\n{}\n]\n", lines.join(",\n"))) {
        warn!("{file} cannot be written: {error}");
    }
}

pub fn install(app: &mut App) {
    if std::env::args_os().any(|arg| arg == "--list-ui") {
        let is_pictured = |pictures: Query<(), Added<Screenshot>>| !pictures.is_empty();
        let list = list.after(UiSystems::PostLayout).run_if(is_pictured);
        app.add_systems(PostUpdate, list);
    }
}
