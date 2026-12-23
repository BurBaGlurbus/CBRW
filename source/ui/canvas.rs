//! How the interface gets into the picture.
//!
//! The original mixes its windows with what is behind them as colours are written on the screen
//! (`m_ActiveColorSpace` is gamma). So does this: the interface is drawn when all other steps are
//! done but the picture still holds written colours (`crate::effect::picture`), and only then Bevy's
//! last pass turns all of it into light for the screen. Bevy's own shader of the interface would mix
//! light, so another one takes its place.
//!
//! That one draws all boxes, borders, pictures and letters, and wants pictures whose colours are not
//! turned into light either ([`PICTURE_FORMAT`]). Bevy has further shaders for gradients, shadows of
//! boxes, pictures with stretched corners and materials. They know nothing of this, so nobody may use
//! them; a test watches over it.
//!
//! Nothing is moved to whole pixels, as in the original (`m_PixelPerfect` of all canvases is 0).

use super::letters;
use bevy::{
    asset::{AssetEventSystems, embedded_asset},
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp, RenderStartup, render_resource::TextureFormat,
        sync_world::MainEntityHashSet,
    },
    text::FontAtlasSet,
    ui::{LayoutConfig, UiSystems},
    ui_render::{
        ExtractedUiItem, ExtractedUiNodes, NodeType, RenderUiSystems, UiPipeline, init_ui_pipeline,
    },
};

/// The graphics card takes the colours of such a picture as they are written.
pub const PICTURE_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// Flags of the shader. Those of Bevy (`shader_flags`) end below them.
const DIAL: u32 = 1 << 16;
pub(super) const LETTER: u32 = 1 << 17;

/// Only this share of a picture shows: a sector from the top against the clock (`Image` with the
/// type "Filled", `Radial360`, `fillOrigin` 2 and `fillClockwise` 0). Its edges are hard.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[require(ImageNode)]
pub struct Dial(pub f32);

/// Bevy only looks at its own components to find out what has to be drawn anew.
fn notice_dials(mut dials: Query<&mut ImageNode, Changed<Dial>>) {
    for mut picture in &mut dials {
        picture.set_changed();
    }
}

/// Makes sectors out of the pictures that Bevy has just taken over.
fn extract_dials(mut nodes: ResMut<ExtractedUiNodes>, dials: Extract<Query<&Dial>>) {
    let ExtractedUiNodes { uinodes, changed } = &mut *nodes;
    let changed: &MainEntityHashSet = changed;
    for entity in changed {
        let (Ok(dial), Some((_, parts))) = (dials.get(entity.entity()), uinodes.get_mut(entity))
        else {
            continue;
        };
        for part in parts.values_mut() {
            if let ExtractedUiItem::Node {
                border, node_type, ..
            } = &mut part.item
            {
                *node_type = NodeType::Border(DIAL);
                border.min_inset.x = dial.0;
            }
        }
    }
}

fn take_own_shader(mut pipeline: ResMut<UiPipeline>, files: Res<AssetServer>) {
    pipeline.shader = files.load("embedded://CBRW/ui/canvas.wesl");
}

/// Letters that the original's fonts lack come from Bevy, which draws them into pictures of its own.
/// Those of little coloured signs have colours.
fn keep_colours_of_signs(fonts: Res<FontAtlasSet>, mut images: ResMut<Assets<Image>>) {
    let is_light = |image: &Image| image.texture_descriptor.format == TextureFormat::Rgba8UnormSrgb;
    for sheet in fonts.values().flatten() {
        if images.get(&sheet.texture).is_some_and(is_light)
            && let Some(mut image) = images.get_mut(&sheet.texture)
        {
            image.texture_descriptor.format = PICTURE_FORMAT;
        }
    }
}

pub fn install(app: &mut App) {
    embedded_asset!(app, "source", "canvas.wesl");
    letters::install(app);
    app.register_required_components_with::<Node, _>(|| LayoutConfig {
        use_rounding: false,
    });
    app.add_systems(
        PostUpdate,
        (
            notice_dials,
            keep_colours_of_signs
                .run_if(resource_exists_and_changed::<FontAtlasSet>)
                .after(UiSystems::PostLayout)
                .before(AssetEventSystems),
        ),
    );
    if let Some(drawing) = app.get_sub_app_mut(RenderApp) {
        drawing
            .add_systems(RenderStartup, take_own_shader.after(init_ui_pipeline))
            .add_systems(
                ExtractSchedule,
                extract_dials
                    .after(RenderUiSystems::ExtractImages)
                    .before(RenderUiSystems::ExtractTextureSlice),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        effect::picture::studio::{Pixel, Studio},
        lobby::kit::{black, covering, glass, rgb, white},
    };
    use bevy::{
        asset::RenderAssetUsages,
        image::ImageSampler,
        render::render_resource::{Extent3d, TextureDimension},
    };

    const SIZE: [u32; 2] = [48, 32];
    /// What is behind the interface, as the 8 bits of the screen have it.
    const BEHIND: [f32; 3] = [102.0, 26.0, 51.0];

    fn studio() -> Studio {
        let mut studio = Studio::new(SIZE, default());
        let [red, green, blue] = BEHIND.map(|part| part / 255.0);
        studio.hang(&[[red, green, blue, 1.0]; (SIZE[0] * SIZE[1]) as usize]);
        studio
    }

    /// The colour of a pixel, from 0 to 255.
    fn at(picture: &[Pixel], [x, y]: [u32; 2]) -> [f32; 3] {
        let [red, green, blue, alpha] = picture[(y * SIZE[0] + x) as usize];
        assert_eq!(alpha, 1.0);
        [red, green, blue].map(|part| 255.0 * part)
    }

    #[track_caller]
    fn near(found: [f32; 3], expected: [f32; 3]) {
        let is_near = |(found, expected): (f32, f32)| (found - expected).abs() < 0.15;
        let are_near = found.into_iter().zip(expected).all(is_near);
        assert!(are_near, "{found:?} should be {expected:?}");
    }

    /// A colour's part in the byte that the original has for it.
    fn in_byte(part: f32) -> f32 {
        (255.0 * part).round() / 255.0
    }

    fn mixed(behind: [f32; 3], color: [f32; 3], share: f32) -> [f32; 3] {
        std::array::from_fn(|part| behind[part] + share * (color[part] - behind[part]))
    }

    /// A picture with these pixels in one row.
    fn row(pixels: &[[u8; 4]]) -> Image {
        let size = Extent3d {
            width: pixels.len() as u32,
            height: 1,
            depth_or_array_layers: 1,
        };
        let usage = RenderAssetUsages::RENDER_WORLD;
        let data = pixels.concat();
        let mut image = Image::new(size, TextureDimension::D2, data, PICTURE_FORMAT, usage);
        image.sampler = ImageSampler::linear();
        image
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn windows_are_mixed_with_written_colours() {
        let mut studio = studio();
        for (color, alpha) in [
            (Color::BLACK, 0.5),
            (Color::WHITE, 0.25),
            (rgb(0xE6B31A), 0.8),
            (rgb(0x3D3D52), 1.0),
            (rgb(0x730000), 0.0),
        ] {
            let window = studio.cover((covering(), BackgroundColor(glass(color, alpha))));
            let [red, green, blue, _] = color.to_srgba().to_f32_array().map(|part| 255.0 * part);
            let expected = mixed(BEHIND, [red, green, blue], in_byte(alpha));
            for pixel in [[0, 0], [20, 10], [47, 31]] {
                near(at(&studio.look(), pixel), expected);
            }
            studio.remove(window);
        }
        // One over the other.
        studio.cover((covering(), BackgroundColor(black(0.502))));
        studio.cover((covering(), BackgroundColor(white(0.2)), GlobalZIndex(1)));
        let expected = mixed(mixed(BEHIND, [0.0; 3], in_byte(0.502)), [255.0; 3], 0.2);
        near(at(&studio.look(), [20, 10]), expected);
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn pictures_keep_the_colours_that_are_written_in_them() {
        let mut studio = studio();
        let pixels = [[200, 100, 0, 255], [0, 60, 40, 255], [90, 90, 90, 102]];
        let image = studio.keep(row(&pixels));
        let whole = ImageNode::new(image).with_mode(NodeImageMode::Stretch);
        let picture = studio.cover((covering(), whole.clone()));
        let seen = studio.look();
        // Each of them is 16 pixels wide, and its colour is in the middle.
        near(at(&seen, [0, 5]), [200.0, 100.0, 0.0]);
        let between = |share: f32| mixed([200.0, 100.0, 0.0], [0.0, 60.0, 40.0], share);
        near(at(&seen, [15, 5]), between(7.5 / 16.0));
        near(at(&seen, [47, 5]), mixed(BEHIND, [90.0; 3], 0.4));
        let color = Color::srgba(0.5, 1.0, 1.0, 0.6);
        studio.change(picture, whole.with_color(color));
        let tinted = mixed(BEHIND, [200.0 * in_byte(0.5), 100.0, 0.0], 0.6);
        near(at(&studio.look(), [0, 5]), tinted);
    }

    /// Before a black wall.
    fn dark_studio() -> Studio {
        let mut studio = Studio::new(SIZE, default());
        studio.hang(&[[0.0, 0.0, 0.0, 1.0]; (SIZE[0] * SIZE[1]) as usize]);
        studio
    }

    /// How many pixels something white covers there.
    fn area(seen: &[Pixel]) -> f32 {
        seen.iter().map(|pixel| pixel[1]).sum()
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn round_shapes_are_as_large_as_they_should_be() {
        let mut studio = dark_studio();
        let disc = Node {
            position_type: PositionType::Absolute,
            left: px(5),
            top: px(4),
            width: px(20),
            height: px(20),
            border_radius: BorderRadius::MAX,
            ..default()
        };
        studio.cover((disc, BackgroundColor(Color::WHITE)));
        let area = area(&studio.look());
        // Mixed as light, half covered pixels would be far too bright.
        let expected = std::f32::consts::PI * 100.0;
        assert!((area / expected - 1.0).abs() < 0.01, "{area}, {expected}");
    }

    /// It reaches from 5.3 to 15.7 and from 4.6 to 13.4.
    const BOX: Rect = Rect {
        min: Vec2::new(5.3, 4.6),
        max: Vec2::new(15.7, 13.4),
    };

    fn node_at(place: Rect) -> Node {
        Node {
            position_type: PositionType::Absolute,
            left: px(place.min.x),
            top: px(place.min.y),
            width: px(place.width()),
            height: px(place.height()),
            ..default()
        }
    }

    #[track_caller]
    fn only_white(seen: &[Pixel], is_white: impl Fn(Vec2) -> bool) {
        for pixel in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| [x, y])) {
            let middle = Vec2::from(pixel.map(|at| at as f32 + 0.5));
            let expected = if is_white(middle) { 255.0 } else { 0.0 };
            let [found, _, _] = at(seen, pixel);
            assert_eq!(found, expected, "{middle}");
        }
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn a_pixel_belongs_to_a_box_if_its_middle_does() {
        let mut studio = dark_studio();
        let filled = studio.cover((node_at(BOX), BackgroundColor(Color::WHITE)));
        only_white(&studio.look(), |middle| BOX.contains(middle));
        studio.remove(filled);
        // Bevy only has borders of whole pixels.
        let frame = Node {
            border: px(2).all(),
            ..node_at(BOX)
        };
        studio.cover((frame, BorderColor::all(Color::WHITE)));
        let hole = BOX.inflate(-2.0);
        only_white(&studio.look(), |middle| {
            BOX.contains(middle) && !hole.contains(middle)
        });
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn only_the_corners_of_a_round_box_are_soft() {
        let mut studio = dark_studio();
        let node = Node {
            border_radius: BorderRadius::all(px(4)),
            ..node_at(BOX)
        };
        studio.cover((node, BackgroundColor(Color::WHITE)));
        let seen = studio.look();
        for (pixel, expected) in [
            ([4, 9], 0.0),
            ([5, 9], 255.0),
            ([15, 9], 255.0),
            ([16, 9], 0.0),
            ([10, 4], 0.0),
            ([10, 5], 255.0),
            ([10, 12], 255.0),
            ([10, 13], 0.0),
            ([5, 5], 0.0),
        ] {
            near(at(&seen, pixel), [expected; 3]);
        }
        let [corner, _, _] = at(&seen, [6, 5]);
        assert!((50.0..200.0).contains(&corner), "{corner}");
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn a_dial_shows_a_sector_from_the_top_against_the_clock() {
        let mut studio = dark_studio();
        let image = studio.keep(row(&[[255; 4]]));
        let square = Node {
            width: px(32),
            height: px(32),
            ..default()
        };
        let dial = studio.cover((square, ImageNode::new(image), Dial(0.0)));
        let corners = [[8, 8], [8, 24], [24, 24], [24, 8]];
        for (share, lit) in [(0.0, 0), (0.25, 1), (0.5, 2), (0.75, 3), (1.0, 4)] {
            studio.change(dial, Dial(share));
            let seen = studio.look();
            let area = area(&seen);
            assert!((area - share * 1024.0).abs() < 0.1, "{share}: {area}");
            for (number, corner) in corners.into_iter().enumerate() {
                let expected = if number < lit { 255.0 } else { 0.0 };
                near(at(&seen, corner), [expected; 3]);
            }
        }
    }
}
