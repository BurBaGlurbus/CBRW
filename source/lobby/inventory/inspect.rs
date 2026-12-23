//! The window in which one thing is looked at from all sides: `MenuUiRecycleItemDisplay` on
//! "InspectItemDisplay" (#382 of `level0`), which the original takes along into every scene.
//!
//! The thing hangs in a small room far away from the world. A camera of its own looks into it, and
//! its picture fills most of the window. The room has no light of its own but gets that of the
//! scene, through walls that only have an inner side.

use super::{
    super::{
        WindowInput,
        art::Good,
        figures::{self, Dyes, Workshop},
        goods::{Extra, extras, title},
        kit::{
            GAP, Presses, WAITING, WINDOW, black, centered, close_button, covering, everywhere,
            over, placed, shown,
        },
        waiting::waiting_mark,
    },
    page::{self, Page},
};
use crate::{
    effect::picture::{self, Lens},
    ui::{
        caption::{Caption, Face},
        fade::Wait,
        menu::unit,
        shaders::Missing,
    },
};
use bevy::{
    camera::{RenderTarget, visibility::RenderLayers},
    ecs::{hierarchy::ChildSpawnerCommands, system::SystemParam},
    picking::{
        Pickable,
        events::PointerPress,
        pointer::{PointerId, PointerLocation},
    },
    prelude::*,
    render::render_resource::TextureFormat,
    window::PrimaryWindow,
};
use fps_controller::net::{
    loot::Loot,
    outfit::{Look, Worn},
    wardrobe::Stack,
};

/// Above the page and all that comes up on it.
const LAYER: i32 = 45;
/// How dark everything else gets.
const DARKNESS: f32 = 0.651;

const SIZE: [f32; 2] = [1000.0, 800.0];
/// Where the window begins: to the left of the middle of the screen, and below its upper edge.
const LEFT: f32 = -500.0;
const TOP: f32 = 140.0;
const HEADING: [f32; 2] = [231.6, 80.0];
/// How dark the ground of the heading and of the picture is.
const GROUND: f32 = 0.2;
const VIEW: [f32; 2] = [980.0, 643.7];

/// "ItemText" (#17). Its letters are 53.6 units high, those of "Color:" and the like three
/// quarters of that (`<size=75%>`), and those behind them half of it.
const TEXT_TOP: f32 = 19.6;
const TEXT: [f32; 2] = [930.0, 160.5];
const LETTERS: f32 = 53.6;
/// Between the lowest point of a letter and the line on which it stands, and the width of a space,
/// for letters of the size 1.
const DESCENT: f32 = 0.24414;
const SPACE: f32 = 0.24758;

/// The texture "CrateOpening" (`sharedassets0.assets` #601), which is stretched over the view.
const PICTURE: [u32; 2] = [900, 600];

/// "InspectRoom" (#106). It belongs to a canvas and is as large as that on a screen with 1080
/// lines.
const ROOM: Vec3 = Vec3::new(-2000.0, -2000.0, 2000.0);
const SCALE: f32 = 1.3576;
/// Its camera (#219, #296).
const EYE: Vec3 = Vec3::new(8.82, 3.36, 2.1);
const EYE_TURN: Quat = Quat::from_xyzw(-0.036_133_41, 0.0, 0.0, 0.999_347);
const DEGREES: f32 = 34.8;
const NEAR: f32 = 0.3;
/// Where the thing hangs, and how it is turned at first ("Item3DPivot" #202).
const STAND: Vec3 = Vec3::new(8.76454, 1.9, -8.66);
const STAND_TURN: Quat = Quat::from_xyzw(-0.270_598_53, -0.653_281_3, 0.653_281_33, -0.270_598_5);

/// Whatever is in the room has this layer, and its camera sees nothing else
/// (`Camera.cullingMask` 128).
const ASIDE: usize = 7;

/// The window, and what is looked at in it.
#[derive(Component)]
struct Inspection(Worn);

/// The mouse turns the thing while it is held down here.
#[derive(Component, Default)]
struct View {
    /// Where the mouse was in the last frame, in pixels from the left, if it holds the thing.
    held_at: Option<f32>,
}

/// The picture of the camera, and what turns in its place until it is complete.
#[derive(Component)]
struct Photo;
#[derive(Component)]
struct Awaited;

#[derive(Component, Clone, Copy)]
struct Close;

/// The room with everything in it.
#[derive(Component, Default)]
struct Showroom {
    wait: Wait,
    is_complete: bool,
}

/// Turns something that the mouse has pulled at (`MenuUiRecycleItemDisplaySpin`).
#[derive(Component, Debug, Default, Clone, Copy, PartialEq)]
struct Spin {
    /// Degrees that are still to come.
    left: f32,
}

impl Spin {
    /// No pull makes it turn farther than this.
    const FARTHEST: f32 = 300.0;
    /// Degrees per second for each degree that is left, and their limits.
    const HASTE: f32 = 4.0;
    const SPEEDS: [f32; 2] = [40.0, 1500.0];

    /// The mouse has moved by so many pixels of the screen. Each of them is a degree.
    fn pull(&mut self, pixels: f32) {
        self.left = (self.left - pixels).clamp(-Self::FARTHEST, Self::FARTHEST);
    }

    /// The degrees of this frame (`Update` `0x1807140`). After a pull to the right it goes a
    /// little too far and back again, because the original compares what is left with a step that
    /// is negative then.
    fn step(&mut self, seconds: f32) -> f32 {
        if self.left == 0.0 {
            return 0.0;
        }
        let [least, most] = Self::SPEEDS;
        let speed = (Self::HASTE * self.left.abs()).clamp(least, most);
        let step = seconds * speed * self.left.signum();
        self.left -= step;
        if self.left.abs() <= step {
            self.left = 0.0;
        }
        step
    }
}

/// Opens it over the page (`Inspect` `0x145FC90`). It goes together with that: in the original,
/// Escape closes both.
pub fn open(commands: &mut Commands, page: (Entity, Page), stack: &Stack, good: &Good) {
    let (page, scene) = page;
    let [width, height] = SIZE;
    let place = placed(LEFT - scene.left(), TOP - page::TOP, width, height);
    let thing = Worn {
        item: stack.item,
        look: Look::read(&stack.tags),
    };
    let loot = Loot::read(stack.item, &stack.tags);
    commands
        .spawn((Inspection(thing), GlobalZIndex(LAYER), place, ChildOf(page)))
        .with_children(|window| {
            window.spawn((everywhere(), BackgroundColor(black(DARKNESS))));
            window.spawn((covering(), BackgroundColor(WINDOW)));
            spawn_heading(window);
            window.spawn((
                placed(950.0, 15.0, 35.0, 35.0),
                children![close_button(Close)],
            ));
            let [width, height] = VIEW;
            let ground = BackgroundColor(over(WINDOW, Color::BLACK, GROUND));
            window
                .spawn((View::default(), placed(GAP, 100.0, width, height), ground))
                .with_children(|view| fill(view, good, &loot));
        });
}

fn spawn_heading(window: &mut ChildSpawnerCommands) {
    let [width, height] = HEADING;
    let place = Node {
        justify_content: JustifyContent::Center,
        ..placed(GAP, GAP, width, height)
    };
    let text = Caption::new("Inspect Item", 32.0, Color::WHITE).fitting(width - 20.0, 18.0);
    let ground = BackgroundColor(over(WINDOW, Color::BLACK, GROUND));
    window.spawn((Pickable::IGNORE, place, ground, children![text]));
}

fn fill(view: &mut ChildSpawnerCommands, good: &Good, loot: &Loot) {
    let [width, height] = VIEW;
    // The original stretches it as well.
    let photo = ImageNode::default().with_mode(NodeImageMode::Stretch);
    view.spawn((Photo, photo, shown(false), Pickable::IGNORE, covering()));
    view.spawn((
        Awaited,
        Pickable::IGNORE,
        centered(width, height),
        children![waiting_mark(50.0, WAITING)],
    ));
    let [text_width, text_height] = TEXT;
    let text = Node {
        flex_direction: FlexDirection::Column,
        ..placed(
            0.5 * (width - text_width),
            TEXT_TOP,
            text_width,
            text_height,
        )
    };
    view.spawn((Pickable::IGNORE, text)).with_children(|text| {
        let title = Caption::spans(title(good), LETTERS).shadowed();
        text.spawn(title.fitting(text_width, 18.0));
        for extra in extras(loot) {
            spawn_extra(text, extra);
        }
    });
}

/// A line with letters of two sizes that stand on the same height.
fn spawn_extra(text: &mut ChildSpawnerCommands, extra: Extra) {
    let [size, small] = [0.75 * LETTERS, 0.5 * LETTERS];
    let behind = Node {
        margin: UiRect {
            left: unit(SPACE * size),
            bottom: unit(DESCENT * (size - small)),
            ..default()
        },
        ..default()
    };
    let line = Node {
        align_items: AlignItems::FlexEnd,
        flex_shrink: 0.0,
        ..default()
    };
    let caption = |spans, size| Caption::spans(spans, size).face(Face::Regular);
    text.spawn((
        Pickable::IGNORE,
        line,
        children![
            caption(extra.text.into(), size),
            (
                Pickable::IGNORE,
                behind,
                children![caption(vec![extra.rarity], small)]
            ),
        ],
    ));
}

/// Builds the room as soon as the models have been read.
fn furnish(
    mut commands: Commands,
    workshop: Res<Workshop>,
    (mut dyes, mut images): (ResMut<Dyes>, ResMut<Assets<Image>>),
    windows: Query<&Inspection>,
    mut photos: Query<&mut ImageNode, With<Photo>>,
) {
    let (Some(Inspection(thing)), Some(models)) = (windows.iter().next(), workshop.models()) else {
        return;
    };
    let place = Transform::from_translation(ROOM);
    let room = (Showroom::default(), place, Visibility::default());
    let room = commands.spawn(room).id();
    let place = Transform::from_scale(Vec3::splat(SCALE));
    let walls = (place, Visibility::default(), ChildOf(room));
    let walls = commands.spawn(walls).id();
    let place = Transform::from_translation(STAND).with_rotation(STAND_TURN);
    let stand = (Spin::default(), place, Visibility::default());
    let stand = commands.spawn((stand, ChildOf(walls))).id();
    let mut meshes = models.hang(&models.showroom, &mut commands, walls);
    let thing = figures::exhibit(*thing, models, &mut commands, stand, &mut dyes);
    meshes.extend(thing);
    for mesh in meshes {
        commands.entity(mesh).insert(RenderLayers::layer(ASIDE));
    }

    let [width, height] = PICTURE;
    let format = TextureFormat::Rgba8UnormSrgb;
    let picture = images.add(Image::new_target_texture(width, height, format, None));
    for mut photo in &mut photos {
        photo.image = picture.clone();
    }
    commands.spawn((
        ChildOf(room),
        picture::camera(Lens::Showcase),
        Camera {
            // Before the one that draws the window.
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.1922, 0.3020, 0.4745)),
            ..default()
        },
        RenderTarget::Image(picture.into()),
        RenderLayers::layer(ASIDE),
        Projection::from(PerspectiveProjection {
            fov: DEGREES.to_radians(),
            near: NEAR,
            far: 1000.0,
            ..default()
        }),
        // That of the scene shows here, too.
        DistanceFog {
            color: Color::NONE,
            ..default()
        },
        Transform::from_translation(SCALE * EYE).with_rotation(EYE_TURN),
    ));
}

type OnlyForTheWorld = (With<DirectionalLight>, Without<RenderLayers>);

/// The sun of the scene also shines into the room.
fn let_light_in(mut commands: Commands, suns: Query<Entity, OnlyForTheWorld>) {
    for sun in &suns {
        let layers = RenderLayers::from_layers(&[0, ASIDE]);
        commands.entity(sun).insert(layers);
    }
}

/// The mouse, in pixels of the screen from its left edge.
#[derive(SystemParam)]
struct Mouse<'w, 's> {
    buttons: Res<'w, ButtonInput<MouseButton>>,
    pointers: Query<'w, 's, (&'static PointerId, &'static PointerLocation)>,
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
}

impl Mouse<'_, '_> {
    fn place(&self) -> Option<f32> {
        let mut pointers = self.pointers.iter().filter(|(id, _)| id.is_mouse());
        let place = pointers.find_map(|(_, place)| place.location())?;
        let scale = self.windows.iter().next().map_or(1.0, Window::scale_factor);
        Some(place.position.x * scale)
    }

    /// Any of the buttons will do.
    fn is_held(&self) -> bool {
        self.buttons.get_pressed().next().is_some()
    }
}

/// Everything turns with the mouse that holds it, and a little longer.
fn turn(
    (time, mouse): (Res<Time>, Mouse),
    mut presses: MessageReader<PointerPress>,
    parents: Query<&ChildOf>,
    mut views: Query<(Entity, &mut View)>,
    mut things: Query<(&mut Spin, &mut Transform)>,
) {
    let pressed: Vec<Entity> = presses
        .read()
        .flat_map(|press| std::iter::once(press.entity).chain(parents.iter_ancestors(press.entity)))
        .collect();
    let place = mouse.place();
    let mut way = 0.0;
    for (entity, mut view) in &mut views {
        if pressed.contains(&entity) {
            view.held_at = place;
        }
        let before = view.held_at.filter(|_| mouse.is_held());
        way += before.zip(place).map_or(0.0, |(before, now)| now - before);
        view.held_at = before.and(place);
    }
    for (mut spin, mut place) in &mut things {
        spin.pull(way);
        let degrees = spin.step(time.delta_secs());
        if degrees != 0.0 {
            // Unity counts the other way around.
            place.rotate_y(-degrees.to_radians());
        }
    }
}

/// The picture shows up when nothing is missing in it any more.
fn reveal(
    (time, missing, workshop): (Res<Time<Real>>, Res<Missing>, Res<Workshop>),
    mut rooms: Query<&mut Showroom>,
    mut photos: Query<&mut Visibility, With<Photo>>,
    mut marks: Query<&mut Visibility, (With<Awaited>, Without<Photo>)>,
) {
    let mut is_complete = false;
    for mut room in &mut rooms {
        let has_ended = room.wait.ends(time.delta_secs(), missing.count());
        room.is_complete |= has_ended;
        is_complete |= room.is_complete;
    }
    // Without the original's files there is nothing to wait for.
    let is_awaited = !is_complete && (workshop.is_busy() || workshop.models().is_some());
    for mut photo in &mut photos {
        photo.set_if_neq(shown(is_complete));
    }
    for mut mark in &mut marks {
        mark.set_if_neq(shown(is_awaited));
    }
}

fn act(
    mut commands: Commands,
    mut presses: Presses<Close>,
    windows: Query<Entity, With<Inspection>>,
) {
    if !presses.read().is_empty() {
        for window in &windows {
            commands.entity(window).despawn();
        }
    }
}

/// Nobody looks into the room any more.
fn clear(
    mut commands: Commands,
    rooms: Query<Entity, With<Showroom>>,
    suns: Query<Entity, (With<DirectionalLight>, With<RenderLayers>)>,
) {
    for room in &rooms {
        commands.entity(room).despawn();
    }
    for sun in &suns {
        commands.entity(sun).remove::<RenderLayers>();
    }
}

pub fn install(app: &mut App) {
    let is_open = any_with_component::<Inspection>;
    let has_room = any_with_component::<Showroom>;
    app.add_systems(PreUpdate, act.in_set(WindowInput::Windows).run_if(is_open))
        .add_systems(
            Update,
            (
                furnish.run_if(not(has_room)),
                let_light_in.run_if(has_room),
                turn,
                reveal,
            )
                .chain()
                .run_if(is_open),
        )
        .add_systems(Update, clear.run_if(has_room.and_then(not(is_open))));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{
        camera::NormalizedRenderTarget,
        ecs::system::RunSystemOnce,
        picking::{
            backend::HitData,
            events::Pointer,
            pointer::{Location, PointerButton, PointerMap},
        },
        time::{TimePlugin, TimeUpdateStrategy},
    };
    use fps_controller::net::{loot::Rarity, wardrobe::Kind};
    use std::time::Duration;

    const FRAME: f32 = 1.0 / 60.0;

    /// All steps after a pull by so many pixels.
    fn steps(pixels: f32) -> Vec<f32> {
        let mut spin = Spin::default();
        spin.pull(pixels);
        let mut steps = Vec::new();
        while spin.left != 0.0 {
            steps.push(spin.step(FRAME));
            assert!(steps.len() < 1000, "it never stops after {pixels}");
        }
        steps
    }

    #[test]
    fn a_thing_turns_one_degree_for_every_pixel() {
        for (pixels, way) in [(-90.0, 90.0), (-7.0, 7.0), (12.0, -12.0), (5000.0, -300.0)] {
            let sum: f32 = steps(pixels).iter().sum();
            // The last step is as long as those before it.
            assert!((sum - way).abs() <= 40.0 * FRAME, "{pixels}: {sum}");
        }
        assert!(steps(0.0).is_empty());
    }

    #[test]
    fn it_gets_slower_but_never_too_slow() {
        for (pixels, speed) in [
            (-5000.0, 1200.0),
            (-50.0, 200.0),
            (-1.0, 40.0),
            (50.0, -200.0),
        ] {
            let first = steps(pixels)[0] / FRAME;
            assert!((first - speed).abs() < 0.01, "{pixels}: {first}");
        }
        let speeds = steps(-200.0);
        assert!(speeds.windows(2).all(|pair| pair[1] <= pair[0]));
        assert!(speeds.iter().all(|step| *step >= 39.9 * FRAME));
    }

    /// Only a pull to the right ends with a step back.
    #[test]
    fn it_stops_like_the_original() {
        let backwards = |pixels: f32| {
            let steps = steps(pixels).into_iter();
            steps.filter(|step| step * pixels > 0.0).count()
        };
        assert_eq!([-90.3, -7.2].map(backwards), [0, 0]);
        assert_eq!([90.3, 7.2].map(backwards), [1, 1]);
    }

    /// A thing, a view of it, and a mouse that can be moved and pressed.
    struct Turning {
        app: App,
        mouse: Entity,
        picture: Entity,
    }

    impl Turning {
        fn new() -> Self {
            let mut app = App::new();
            let frame = Duration::from_secs_f32(FRAME);
            app.add_plugins(TimePlugin)
                .insert_resource(TimeUpdateStrategy::ManualDuration(frame))
                .init_resource::<ButtonInput<MouseButton>>()
                .init_resource::<PointerMap>()
                .add_message::<PointerPress>()
                .add_systems(Update, turn);
            let world = app.world_mut();
            world.spawn((Spin::default(), Transform::default()));
            let mouse = world.spawn(PointerId::Mouse).id();
            let view = world.spawn(View::default()).id();
            let picture = world.spawn(ChildOf(view)).id();
            let mut turning = Self {
                app,
                mouse,
                picture,
            };
            turning.point_at(400.0);
            turning
        }

        fn location(x: f32) -> Location {
            let target = NormalizedRenderTarget::None {
                width: 1920,
                height: 1080,
            };
            let position = Vec2::new(x, 500.0);
            Location { target, position }
        }

        fn point_at(&mut self, x: f32) {
            let place = PointerLocation::new(Self::location(x));
            self.app.world_mut().entity_mut(self.mouse).insert(place);
            self.app.update();
        }

        fn press(&mut self, entity: Entity) {
            let world = self.app.world_mut();
            let mut buttons = world.resource_mut::<ButtonInput<MouseButton>>();
            buttons.press(MouseButton::Left);
            world.write_message(PointerPress {
                entity,
                pointer: Pointer::new(PointerId::Mouse, Self::location(400.0)),
                button: PointerButton::Primary,
                hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
                count: 1,
            });
            self.app.update();
        }

        /// Where the side is now that was in front, after it has come to rest.
        fn front(&mut self) -> Vec3 {
            for _ in 0..200 {
                self.app.update();
            }
            let world = self.app.world_mut();
            let mut things = world.query::<(&Spin, &Transform)>();
            let (spin, place) = things.single(world).unwrap();
            assert_eq!(spin.left, 0.0);
            place.rotation * Vec3::Z
        }
    }

    #[test]
    fn what_is_in_front_follows_the_mouse() {
        let mut turning = Turning::new();
        turning.point_at(490.0);
        assert_eq!(turning.front(), Vec3::Z, "nobody holds it");

        turning.point_at(400.0);
        turning.press(turning.picture);
        assert_eq!(turning.front(), Vec3::Z, "nobody pulls at it");
        turning.point_at(460.0);
        let front = turning.front();
        let expected = Quat::from_rotation_y(60_f32.to_radians()) * Vec3::Z;
        assert!(front.x > 0.8 && front.distance(expected) < 0.02, "{front}");

        let mut buttons = turning
            .app
            .world_mut()
            .resource_mut::<ButtonInput<MouseButton>>();
        buttons.release_all();
        turning.point_at(700.0);
        assert_eq!(turning.front(), front, "it is free again");
        let beside = turning.app.world_mut().spawn_empty().id();
        turning.press(beside);
        turning.point_at(500.0);
        assert_eq!(turning.front(), front, "the mouse is pressed elsewhere");
    }

    #[test]
    fn the_window_says_what_it_shows_and_goes_with_its_page() {
        let hat = Good::of_kind(Kind::Hat, "Cap", Rarity::Rare);
        let stack = Stack {
            item: 200,
            tags: "color:red;shiny:0.6".into(),
            ..default()
        };
        let mut world = World::new();
        let page = world.spawn((Page::Game, Node::default())).id();
        open(&mut world.commands(), (page, Page::Game), &stack, &hat);
        world.flush();
        let mut captions = world.query::<&Caption>();
        let texts = captions.iter(&world).map(|caption| {
            let texts = caption.spans.iter().map(|(text, _)| text.as_str());
            texts.collect::<String>()
        });
        let texts: Vec<String> = texts.collect();
        for text in ["Color: red", "(Uncommon)", "Shiny: 60%", "(Legendary)"] {
            assert!(texts.iter().any(|own| own == text), "{text}: {texts:?}");
        }
        let mut windows = world.query::<&Inspection>();
        assert_eq!(windows.single(&world).unwrap().0.item, 200);
        world.despawn(page);
        assert_eq!(windows.iter(&world).count(), 0);
    }

    #[test]
    fn the_sun_shines_into_the_room_as_long_as_there_is_one() {
        let mut world = World::new();
        let sun = world.spawn(DirectionalLight::default()).id();
        let room = world.spawn(Showroom::default()).id();
        world.run_system_once(let_light_in).unwrap();
        let layers = world.get::<RenderLayers>(sun).unwrap();
        for own in [0, ASIDE] {
            assert!(layers.intersects(&RenderLayers::layer(own)));
        }
        world.run_system_once(clear).unwrap();
        assert!(world.get::<RenderLayers>(sun).is_none());
        assert!(world.get_entity(room).is_err());
    }
}
