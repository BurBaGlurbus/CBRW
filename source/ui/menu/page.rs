//! What stands in front of the scene in the main menu: "Main Menu" #142 of `level0` with what lies
//! behind it, and the frames of two windows. All places are in units of the original's canvas.

use super::{ActiveOverlay, MainMenuRoot, MenuAction, MenuEntity, OverlayRoot};
use crate::{
    lobby::{
        art::Picture,
        kit::{
            BLUE, GAP, WINDOW, black, centered, close_button, column, covering, placed, plate, rgb,
            screen, sized, spawn_shade, word,
        },
    },
    ui::{
        caption::{Caption, Face},
        menu::unit,
    },
};
use bevy::{
    ecs::hierarchy::ChildSpawnerCommands,
    picking::{Pickable, hover::Hovered},
    prelude::*,
};

/// How dark the edges of the screen and its left side are.
const EDGES: f32 = 0.251;
const LEFT_SIDE: f32 = 0.894;

const VERSION: [f32; 2] = [10.0, 10.0];
const VERSION_LETTERS: f32 = 28.0;
const LOGO: [f32; 4] = [100.0, 60.0, 300.0, 300.0];

/// Each with the corner of its box.
const WORDS: [(&str, MenuAction, [f32; 2]); 7] = [
    ("Start Game", MenuAction::StartGame, [41.8, 402.3]),
    ("Find Game", MenuAction::FindGame, [34.65, 472.3]),
    ("Inventory", MenuAction::Inventory, [18.37, 568.3]),
    ("Crafting", MenuAction::Crafting, [2.13, 638.3]),
    ("Settings", MenuAction::Settings, [4.76, 734.3]),
    ("About", MenuAction::About, [-24.44, 804.3]),
    ("Exit", MenuAction::Exit, [-53.12, 874.3]),
];

/// What the cards at the right side have in common: their distance from the edge of the screen,
/// their title, and the dark field below it.
const RIGHT: f32 = 10.0;
const TITLE: [f32; 4] = [20.0, 10.0, 200.0, 40.0];
const TITLE_LETTERS: f32 = 28.0;
const FIELD_TOP: f32 = 60.0;
const FIELD_SHADE: f32 = 0.2;
/// The letters of a quest.
const NOTE_LETTERS: f32 = 18.0;

struct Card {
    top: f32,
    size: [f32; 2],
    /// Measured from the corner of the card.
    shadow: [f32; 4],
    darkness: f32,
    title: &'static str,
    field_height: f32,
    note: &'static str,
}

/// `ItemStore` #317. Steam's shop needs the original.
const SHOP: Card = Card {
    top: 10.0,
    size: [330.0, 330.0],
    shadow: [-30.1, -22.9, 380.0, 380.0],
    darkness: 0.808,
    title: "Featured Items",
    field_height: 220.0,
    note: "Offline Sandbox",
};
/// `DailyQuestUI` #123.
const QUEST: Card = Card {
    top: 374.0,
    size: [398.1, 150.36],
    shadow: [-45.0, -22.9, 463.0, 208.8],
    darkness: 0.624,
    title: "Daily Quest",
    field_height: 80.36,
    note: "Steam quests unavailable offline",
};

/// The buttons of the shop: name, colour, left end and width. They do nothing here.
const SHOP_BUTTONS: [(&str, Color, f32, f32); 2] = [
    ("Buy Item", BLUE, 13.0, 100.0),
    ("All Items", rgb(0x4FC336), 128.0, 97.0),
];
const SHOP_BUTTON_TOP: f32 = 290.0;
const SHOP_BUTTON_HEIGHT: f32 = 30.0;
const SHOP_LETTERS: f32 = 18.75;

/// Above the menu, like all of its windows.
const WINDOW_LAYER: i32 = 30;

pub(super) fn spawn(commands: &mut Commands, version: &str) {
    let canvas = (MenuEntity, Pickable::IGNORE, covering());
    commands.spawn(canvas).with_children(|canvas| {
        // They stay when a window takes the place of the menu.
        spawn_shade(canvas, "vignette", EDGES);
        spawn_shade(canvas, "long_fade_left", LEFT_SIDE);
        let menu = (MainMenuRoot, Pickable::IGNORE, covering());
        canvas.spawn(menu).with_children(|menu| {
            let [left, top, width, height] = LOGO;
            menu.spawn((
                Picture("logo"),
                Pickable::IGNORE,
                placed(left, top, width, height),
            ));
            for (text, action, corner) in WORDS {
                menu.spawn(word(action, text, corner));
            }
            spawn_card(menu, SHOP, spawn_shop_buttons);
            spawn_card(menu, QUEST, |_| {});
        });
        let [left, top] = VERSION;
        let version = Caption::new(version, VERSION_LETTERS, Color::WHITE);
        let place = Node {
            position_type: PositionType::Absolute,
            left: unit(left),
            top: unit(top),
            ..default()
        };
        canvas.spawn((
            Pickable::IGNORE,
            place,
            children![version.face(Face::Italic)],
        ));
    });
}

fn spawn_card(
    menu: &mut ChildSpawnerCommands,
    card: Card,
    fill: impl FnOnce(&mut ChildSpawnerCommands),
) {
    let [width, height] = card.size;
    let place = Node {
        left: auto(),
        right: unit(RIGHT),
        ..placed(0.0, card.top, width, height)
    };
    // Whoever turns the figure with the mouse does not begin on a card.
    menu.spawn((Hovered::default(), place))
        .with_children(|around| {
            let [left, top, wide, high] = card.shadow;
            around
                .spawn((Pickable::IGNORE, placed(left, top, wide, high)))
                .with_children(|shadow| spawn_shade(shadow, "shadow", card.darkness));
            around
                .spawn((covering(), BackgroundColor(WINDOW)))
                .with_children(|inside| {
                    let [left, top, wide, high] = TITLE;
                    let title = Caption::new(card.title, TITLE_LETTERS, Color::WHITE);
                    inside.spawn((placed(left, top, wide, high), children![title]));
                    let field = Node {
                        justify_content: JustifyContent::Center,
                        ..placed(GAP, FIELD_TOP, width - 2.0 * GAP, card.field_height)
                    };
                    let note = Caption::new(card.note, NOTE_LETTERS, Color::WHITE);
                    inside.spawn((
                        field,
                        BackgroundColor(black(FIELD_SHADE)),
                        children![note.face(Face::Regular)],
                    ));
                    fill(inside);
                });
        });
}

fn spawn_shop_buttons(card: &mut ChildSpawnerCommands) {
    for (text, color, left, width) in SHOP_BUTTONS {
        let button = plate(text, [width, SHOP_BUTTON_HEIGHT], SHOP_LETTERS);
        card.spawn((
            placed(left, SHOP_BUTTON_TOP, width, SHOP_BUTTON_HEIGHT),
            BackgroundColor(color),
            children![button],
        ));
    }
}

/// A window of the original that has other content here.
struct Frame {
    size: [f32; 2],
    page: [f32; 2],
    title: &'static str,
    lines: &'static [&'static str],
}

/// `Crafting` #55.
const CRAFTING: Frame = Frame {
    size: [938.0, 837.8],
    page: [918.0, 652.8],
    title: "Crafting",
    lines: &["Steam Inventory crafting is offline in this local sandbox."],
};
/// `CreditsWindow` #696.
const ABOUT: Frame = Frame {
    size: [960.0, 800.0],
    page: [940.0, 690.0],
    title: "About CBRW",
    lines: &[
        "CBRW - Crab Game Rust Rewrite (Bevy 0.20 + Avian 0.8)",
        "Measured against Crab Game 1.362 via Il2CppDumper, Ghidra and UnityPy.",
        "Start Game opens your own lobby, Find Game lists the open ones.",
        "Without a lobby: --dorm or --map. Esc closes windows.",
    ],
};
const FRAME_TITLE: [f32; 2] = [260.0, 80.0];
const FRAME_TITLE_LETTERS: f32 = 32.0;
const FRAME_PAGE_TOP: f32 = 100.0;
/// The room around the text of the credits, and its letters.
const FRAME_MARGIN: [f32; 2] = [40.0, 15.0];
const FRAME_LETTERS: f32 = 32.0;

pub(super) fn spawn_overlay(commands: &mut Commands, kind: ActiveOverlay) {
    let frame = match kind {
        ActiveOverlay::None => return,
        ActiveOverlay::Crafting => CRAFTING,
        ActiveOverlay::About => ABOUT,
    };
    let [width, height] = frame.size;
    commands
        .spawn((MenuEntity, OverlayRoot, screen(WINDOW_LAYER)))
        .with_children(|screen| {
            let window = (sized(width, height), BackgroundColor(WINDOW));
            screen
                .spawn(window)
                .with_children(|window| fill_frame(window, frame));
        });
}

fn fill_frame(window: &mut ChildSpawnerCommands, frame: Frame) {
    let shade = BackgroundColor(black(FIELD_SHADE));
    let [wide, high] = FRAME_TITLE;
    let title = Caption::new(frame.title, FRAME_TITLE_LETTERS, Color::WHITE);
    window.spawn((
        placed(GAP, GAP, wide, high),
        children![(centered(wide, high), shade, children![title])],
    ));
    let cross = placed(frame.size[0] - 50.0, 15.0, 35.0, 35.0);
    window.spawn((cross, children![close_button(MenuAction::CloseOverlay)]));
    let [width, height] = frame.page;
    let [beside, above] = FRAME_MARGIN;
    let page = placed(GAP, FRAME_PAGE_TOP, width, height);
    window.spawn((page, shade)).with_children(|page| {
        let list = Node {
            position_type: PositionType::Absolute,
            left: unit(beside),
            top: unit(above),
            ..column(width - 2.0 * beside, height - 2.0 * above, GAP)
        };
        page.spawn(list).with_children(|list| {
            for line in frame.lines {
                let line = Caption::new(*line, FRAME_LETTERS, Color::WHITE).face(Face::Regular);
                list.spawn(line.wrapped(width - 2.0 * beside));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        lobby::{art::Art, kit},
        sound::UiSfxCooldown,
        ui::{hover, measure::Stage},
    };
    use fps_controller::settings::GameSettings;

    fn stage() -> Stage {
        Stage::new(|app| {
            app.insert_resource(GameSettings {
                is_automatic: true,
                ..default()
            })
            .insert_resource(Art::with_goods([]))
            .init_resource::<UiSfxCooldown>()
            .add_systems(Startup, |mut commands: Commands| spawn(&mut commands, "1"));
            hover::install(app);
            kit::install(app);
        })
    }

    #[test]
    fn the_menu_stands_where_the_original_puts_it() {
        let mut stage = stage();
        stage.run();
        let logo = stage.find(&Picture("logo"));
        stage.assert_place(logo, [100.0, 60.0, 300.0, 300.0], "the logo");
        for (text, left, top) in [
            ("Start Game", 41.8, 402.3),
            ("Find Game", 34.65, 472.3),
            ("Inventory", 18.37, 568.3),
            ("Crafting", 2.13, 638.3),
            ("Settings", 4.76, 734.3),
            ("About", -24.44, 804.3),
            ("Exit", -53.12, 874.3),
        ] {
            let text_entity = stage.find_text(text);
            let word = stage.below(text_entity);
            stage.assert_place(word, [left, top, 400.0, 60.0], text);
        }
        for (title, card) in [
            ("Featured Items", [1580.0, 10.0, 330.0, 330.0]),
            ("Daily Quest", [1511.9, 374.0, 398.1, 150.36]),
        ] {
            let title_entity = stage.find_text(title);
            let place = stage.below(title_entity);
            let inside = stage.below(place);
            stage.assert_place(inside, card, title);
        }
        for (text, button) in [
            ("Buy Item", [1593.0, 300.0, 100.0, 30.0]),
            ("All Items", [1708.0, 300.0, 97.0, 30.0]),
        ] {
            let text_entity = stage.find_text(text);
            let plate = stage.below(text_entity);
            stage.assert_place(plate, button, text);
        }
        for (note, field) in [
            (SHOP.note, [1590.0, 70.0, 310.0, 220.0]),
            (QUEST.note, [1521.9, 434.0, 378.1, 80.36]),
        ] {
            let text = stage.find_text(note);
            let below = stage.below(text);
            stage.assert_place(below, field, note);
        }
    }
}
