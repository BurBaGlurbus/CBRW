//! Positions use the reference recording's 1440p canvas, anchored to edges or center.
use super::*;
use crate::lobby::kit::black;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

#[derive(Component)]
pub(super) struct Bar;
#[derive(Component)]
pub(super) struct Item;

fn unit(n: f32) -> Val {
    vh(n / 14.4)
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: unit(x),
        top: unit(y),
        width: unit(w),
        height: unit(h),
        ..default()
    }
}

fn rgba(images: &mut Assets<Image>, width: u32, height: u32, data: Vec<u8>) -> Handle<Image> {
    images.add(Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ))
}

// Sample the original TMP distance field around its 50% contour, with a
// two-texel antialiased margin. Bounds are for the supported winter atlases.
fn glyph(images: &mut Assets<Image>, atlas: &[u8], [x, y, w, h]: [usize; 4]) -> Handle<Image> {
    let mut data = Vec::new();
    for row in y - 2..y + h + 2 {
        for col in x - 2..x + w + 2 {
            let sdf = atlas[(row * 512 + col) * 4 + 3];
            let alpha = ((sdf as i32 - 108) * 7).clamp(0, 255) as u8;
            data.extend([255, 255, 255, alpha]);
        }
    }
    rgba(images, (w + 4) as u32, (h + 4) as u32, data)
}

pub(super) fn spawn(mut commands: Commands, dorm: Res<Dorm>, mut images: ResMut<Assets<Image>>) {
    let read = |name: &str| {
        fs::read(dorm.0.join(format!("{name}.rgba"))).expect("Missing imported HUD texture")
    };
    let portrait = rgba(&mut images, 512, 512, read("portrait"));
    let snow = rgba(&mut images, 512, 512, read("snowball"));
    let face = read("atkinson");
    // Atkinson regular: S, n, o, w, b, a, l. Both l's share the same handle.
    let letters = [
        [83, 307, 38, 51],
        [403, 80, 30, 37],
        [437, 273, 35, 38],
        [441, 420, 48, 37],
        [168, 184, 34, 50],
        [366, 16, 32, 38],
        [35, 223, 6, 61],
    ]
    .map(|bounds| glyph(&mut images, &face, bounds));
    let mono = read("mono");
    let zero = glyph(&mut images, &mono, [219, 380, 29, 57]);
    let one = glyph(&mut images, &mono, [380, 52, 28, 57]);
    let digits = [
        [81, 392, 40, 51],
        [486, 360, 20, 49],
        [121, 182, 35, 50],
        [143, 455, 35, 51],
        [238, 395, 40, 49],
    ]
    .map(|r| glyph(&mut images, &face, r));
    // Behind an item it is half as bright, and the lower quarter of that box fades away.
    let shade = |row: i32| {
        let strength = ((63.5 - row as f32) / 16.).min(1.);
        (black(0.502 * strength).alpha() * 255.).round() as u8
    };
    let fade = rgba(
        &mut images,
        1,
        64,
        (0..64).flat_map(|row| [0, 0, 0, shade(row)]).collect(),
    );

    commands
        .spawn((
            DormEntity,
            Node {
                width: percent(100),
                height: percent(100),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|p| {
            for (x, y, w, h) in [
                (0., -14.5, 5., 13.),
                (0., 14.5, 5., 13.),
                (-14.5, 0., 13., 5.),
                (14.5, 0., 13., 5.),
            ] {
                p.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        width: unit(w),
                        height: unit(h),
                        ..default()
                    },
                    UiTransform::from_translation(Val2::new(unit(x), unit(y))),
                    BackgroundColor(Color::WHITE),
                ));
            }
        });
    commands
        .spawn((
            DormEntity,
            Node {
                right: unit(0.),
                top: unit(0.),
                position_type: PositionType::Absolute,
                width: unit(200.),
                height: unit(110.),
                ..default()
            },
        ))
        .with_children(|p| {
            p.spawn((rect(107., 13., 66., 66.), ImageNode::new(portrait)));
            for (tex, x, y) in [(zero, 75., 37.), (one, 131., 65.)] {
                p.spawn((
                    rect(x + 2., y + 2., 17., 32.),
                    ImageNode {
                        color: Color::srgba(0., 0., 0., 0.6),
                        ..ImageNode::new(tex.clone())
                    },
                ));
                p.spawn((rect(x, y, 17., 32.), ImageNode::new(tex)));
            }
        });
    commands
        .spawn((
            DormEntity,
            Node {
                position_type: PositionType::Absolute,
                right: unit(0.),
                bottom: unit(0.),
                width: unit(240.),
                height: unit(240.),
                ..default()
            },
        ))
        .with_children(|p| {
            p.spawn((
                Node {
                    border: UiRect::all(unit(11.5)),
                    border_radius: BorderRadius::MAX,
                    ..rect(90., 90., 113., 113.)
                },
                BorderColor::all(Color::srgb_u8(64, 255, 0)),
            ));
            for (d, x, w) in [(1, 111., 14.), (0, 129., 25.), (0, 157., 25.)] {
                p.spawn((rect(x, 131., w, 31.), ImageNode::new(digits[d].clone())));
            }
        });
    commands
        .spawn((
            DormEntity,
            Bar,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                top: unit(33.),
                width: percent(100.),
                height: unit(154.),
                column_gap: unit(22.5),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .with_children(|p| {
            for i in 1..=4 {
                let selected = i == 1 || i == 4;
                let mut slot = p.spawn(Node {
                    width: unit(154.),
                    height: unit(154.),
                    ..default()
                });
                if selected {
                    slot.insert(ImageNode {
                        image_mode: bevy::ui::widget::NodeImageMode::Stretch,
                        ..ImageNode::new(fade.clone())
                    });
                }
                slot.with_children(|s| {
                    let w = [0., 10., 16., 16., 18.][i];
                    s.spawn((
                        rect(137. - w, 10., w, 21.),
                        ImageNode {
                            // Half of white over the colours of the wall, mixed as light.
                            color: Color::srgba(1., 1., 1., if selected { 1. } else { 0.4 }),
                            ..ImageNode::new(digits[i].clone())
                        },
                    ));
                    if i == 4 {
                        s.spawn((Item, rect(0., 0., 154., 154.)))
                            .with_children(|item| {
                                item.spawn((
                                    rect(12., 0., 130., 130.),
                                    ImageNode::new(snow.clone()),
                                ));
                                for (index, (x, w, h)) in [
                                    (31., 13., 17.),
                                    (45., 11., 13.),
                                    (57., 12., 13.),
                                    (70., 16., 13.),
                                    (87., 12., 17.),
                                    (100., 11., 13.),
                                    (113., 3., 17.),
                                    (119., 3., 17.),
                                ]
                                .into_iter()
                                .enumerate()
                                {
                                    item.spawn((
                                        rect(x, 136. - h, w, h),
                                        ImageNode::new(letters[index.min(6)].clone()),
                                    ));
                                }
                            });
                    }
                });
            }
        });
}

pub(super) fn update(
    props: Res<Props>,
    time: Res<Time>,
    mut linger: Local<f32>,
    mut bar: Single<&mut Visibility, With<Bar>>,
    mut item: Single<&mut Visibility, (With<Item>, Without<Bar>)>,
) {
    *linger = if props.carrying {
        2.6
    } else {
        (*linger - time.delta_secs()).max(0.)
    };
    **bar = if *linger > 0. {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    **item = if props.carrying {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
}
