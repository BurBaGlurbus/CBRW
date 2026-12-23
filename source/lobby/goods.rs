//! How the original writes about the things that players can own (`CosmeticItemUtils`): in which
//! colours, and what a copy has that others lack.

use super::{art::Good, kit::rgb};
use crate::ui::caption::STAR;
use bevy::prelude::*;
use fps_controller::net::{
    loot::{Loot, Rarity, color_rarity},
    outfit,
};

/// A piece of a text and its colour.
pub type Span = (String, Color);

const PLAIN: Color = rgb(0xEAEAEA);
const BLUE: Color = rgb(0x52ADFF);
const RED: Color = rgb(0xFF3D39);
const PINK: Color = rgb(0xFF62D1);
const YELLOW: Color = rgb(0xFFEB39);
const GREEN: Color = rgb(0x75C32C);

/// `CosmeticItemUtils.RarityToColor` `0x17AA720`.
pub fn rarity_color(rarity: Rarity) -> Color {
    match rarity {
        Rarity::Common => PLAIN,
        Rarity::Uncommon => BLUE,
        Rarity::Rare => RED,
        Rarity::Extraordinary => PINK,
        Rarity::Legendary | Rarity::Original => YELLOW,
        Rarity::Unique => GREEN,
    }
}

/// `CosmeticItemUtils.RarenessToColorString` `0x17AA5D0`, for [`Loot::score`].
fn score_color(score: i32) -> Color {
    match score {
        ..3 => PLAIN,
        3 => BLUE,
        4 => RED,
        5 => PINK,
        6.. => YELLOW,
    }
}

/// Everything that is written about a thing beside the page with all of them, with the words that
/// Steam uses (`GeneralUiInventoryItemHover.SetItem` `0x15DFC40`, `SetAttributes` `0xD945C0`).
pub fn attributes(good: &Good, item: i32, tags: &str) -> Vec<Span> {
    const NAME: Color = rgb(0xCACACA);
    /// Every name takes the room of so many letters.
    const COLUMN: usize = 10;
    let score = Loot::read(item, tags).score(good.rarity);
    let rarity = [("rarity", format!("{:?}", good.rarity))];
    let tags = tags.split(';').filter_map(|tag| tag.split_once(':'));
    let tags = tags.map(|(name, value)| (name, value.to_owned()));
    let lines = rarity.into_iter().chain(tags);
    let lines = lines.chain([("Rareness", score.to_string())]);
    let lines = lines.filter(|(_, value)| !value.is_empty()).enumerate();
    let spans = lines.flat_map(|(number, (name, value))| {
        let line_break = if number > 0 { "\n" } else { "" };
        let color = match name {
            "rarity" => rarity_color(good.rarity),
            "color" => paint(&value, 2.0),
            "shiny" | "brand" => YELLOW,
            _ => Color::WHITE,
        };
        let name = format!("{name}:");
        // Even the longest name has a space behind it.
        let gap = COLUMN.saturating_sub(name.len()).max(1);
        [
            (format!("{line_break}{name}"), NAME),
            (format!("{:gap$}{value}", ""), color),
        ]
    });
    spans.collect()
}

fn paint(color: &str, brightness: f32) -> Color {
    let [red, green, blue] = outfit::paint(color).map(|part| (brightness * part).min(1.0));
    Color::srgb(red, green, blue)
}

/// The line in the chat when somebody has opened a crate (`SteamInventory.PlayerChatDrop`
/// `0xD8E940`). There is no space between "Shiny" and its number.
pub fn unboxed(player: &str, good: &Good, loot: &Loot) -> Vec<Span> {
    let color = score_color(loot.score(good.rarity));
    let shine = loot.shine.as_ref().map(|shine| format!("Shiny{shine} "));
    let brand = loot.brand.as_ref().map(|brand| format!("Brand {brand} "));
    let [shine, brand] = [shine, brand].map(Option::unwrap_or_default);
    let mut line = vec![(
        format!("{player} unboxed [{shine}{brand}{}", good.name),
        color,
    )];
    if let Some(name) = &loot.color {
        line.push((format!("({name})"), paint(name, 1.0)));
    }
    line.push(("]".into(), color));
    line
}

/// What stands below the picture of a thing, one line for everything that is special
/// (`MenuUiItemsDisplayDetails.SetItem` `0x13E6140`).
pub fn specials(loot: &Loot) -> Vec<Span> {
    let color = loot.color.as_ref();
    // `CosmeticItemUtils.GetHairColorBrighter` `0x17A99A0`.
    let color = color.map(|name| ("Color", name.clone(), paint(name, 2.0)));
    let brand = loot.brand.as_ref();
    let brand = brand.map(|brand| ("Brand", brand.clone(), YELLOW));
    let shine = loot.shine.as_deref().and_then(hundredfold);
    let shine = shine.map(|shine| ("Shiny", format!("({shine})"), YELLOW));
    let lines = [color, brand, shine].into_iter().flatten().enumerate();
    let spans = lines.flat_map(|(number, (what, value, color))| {
        let line_break = if number > 0 { "\n" } else { "" };
        [
            (format!("{line_break}{what}: "), Color::WHITE),
            (value, color),
        ]
    });
    spans.collect()
}

/// The name of a thing where it is looked at from all sides
/// (`MenuUiRecycleItemDisplay.SetItem` `0xEB0D90`).
pub fn title(good: &Good) -> Vec<Span> {
    let rarity = format!("{STAR}({:?})", good.rarity);
    vec![
        (good.name.clone(), Color::WHITE),
        (rarity, rarity_color(good.rarity)),
    ]
}

/// Something that not every copy of a thing has, and in smaller letters how rare that is.
pub struct Extra {
    pub text: [Span; 2],
    pub rarity: Span,
}

/// What stands below the [`title`], one line for each.
pub fn extras(loot: &Loot) -> Vec<Extra> {
    let color = loot.color.as_ref().map(|name| {
        let rarity = color_rarity(name);
        let rarity = (format!("({rarity:?})"), rarity_color(rarity));
        ("Color:", (name.clone(), paint(name, 1.0)), rarity)
    });
    let brand = loot.brand.as_ref().map(|brand| {
        let rarity = ("(rare)".into(), YELLOW);
        ("Brand:", (brand.clone(), YELLOW), rarity)
    });
    let shine = loot.shine.as_deref().and_then(hundredfold);
    let shine = shine.map(|shine| {
        let rarity = ("(Legendary)".into(), YELLOW);
        ("Shiny:", (format!("{shine}%"), YELLOW), rarity)
    });
    let extras = [color, brand, shine].into_iter().flatten();
    extras
        .map(|(what, (value, color), rarity)| Extra {
            text: [(what.into(), Color::WHITE), (format!(" {value}"), color)],
            rarity,
        })
        .collect()
}

/// A shine in hundredths, with as many digits as .NET writes. `None` for what is no number,
/// which the original cannot bear.
fn hundredfold(shine: &str) -> Option<String> {
    let shine: f32 = shine.trim().parse().ok()?;
    let hundredths = Some(100.0 * shine).filter(|hundredths| hundredths.is_finite())?;
    let digits = format!("{hundredths:.5}");
    let digits = digits.trim_end_matches('0').trim_end_matches('.');
    Some(digits.into())
}

#[cfg(test)]
mod tests {
    use super::super::{
        art::Art,
        chat, drops,
        effects::Sources,
        field::{Submitted, Typing},
        pause::Pause,
        service::Service,
        winner::Ceremony,
    };
    use super::*;
    use crate::{
        AppMode,
        sound::{PcmClip, placed::Track},
        ui::caption::Caption,
    };
    use bevy::{state::app::StatesPlugin, time::TimeUpdateStrategy};
    use fps_controller::{
        net::{
            packet::{CHANNEL_FROM_HOST, HostPacket, PlayerId},
            transport::{Link, MemoryLink, MemoryLobby, signed},
            wire::Blob,
        },
        online::{Online, OnlineNews},
        settings::GameSettings,
    };
    use std::time::Duration;

    const HOST: PlayerId = 1;
    const ME: PlayerId = 2;
    const ANN: PlayerId = 3;

    fn text(spans: &[Span]) -> String {
        spans.iter().map(|(text, _)| text.as_str()).collect()
    }

    /// The win screen of a small lobby.
    struct WinScreen {
        app: App,
        host: MemoryLink,
    }

    impl WinScreen {
        fn new() -> Self {
            let lobby = MemoryLobby::new();
            let host = lobby.join(HOST, "Host");
            let link = lobby.join(ME, "Me");
            lobby.join(ANN, "Ann with a long name");
            let goods = [
                (200, Good::new("Cap", Rarity::Common)),
                (1000, Good::new("Crab Box 1", Rarity::Common)),
            ];
            let step = Duration::from_millis(100);
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, StatesPlugin, AssetPlugin::default()))
                .insert_resource(TimeUpdateStrategy::ManualDuration(step))
                .init_asset::<PcmClip>()
                .init_asset::<Track>()
                .init_state::<AppMode>()
                .insert_resource(Online::join(0.0, Box::new(link), false))
                .add_message::<OnlineNews>()
                .add_message::<Submitted>()
                .insert_resource(Art::with_goods(goods))
                .insert_resource(GameSettings::default())
                .insert_resource(Ceremony::begun())
                .init_resource::<Sources>()
                .init_resource::<ButtonInput<KeyCode>>()
                .init_resource::<Typing>()
                .init_resource::<Pause>()
                .init_resource::<Service>();
            chat::install(&mut app);
            drops::install(&mut app);
            let mut next = app.world_mut().resource_mut::<NextState<AppMode>>();
            next.set(AppMode::WinScreen);
            app.update();
            let mut screen = Self { app, host };
            let (winner, prize) = (ANN, 1);
            screen.hear(&HostPacket::ShowWinner { winner, prize });
            screen
        }

        /// The host sends this, and a frame of a tenth of a second passes.
        fn hear(&mut self, packet: &HostPacket) {
            let bytes = packet.encode();
            let delivery = packet.delivery();
            self.host.send(ME, CHANNEL_FROM_HOST, delivery, &bytes);
            let world = self.app.world_mut();
            let mut online = world.resource_mut::<Online>();
            let news = online.act(|client, link| {
                let incoming = link.receive();
                client.update(0.0, link, &incoming, None)
            });
            world.write_message_batch(news.into_iter().map(OnlineNews));
            self.app.update();
        }

        fn give(&mut self, player: PlayerId, item_definition: i32) {
            self.hear(&HostPacket::PlayerReceivedDrop {
                player,
                item_definition,
                attributes: Vec::new(),
            });
        }

        /// How often a text with these words is shown.
        fn count(&mut self, words: &str) -> usize {
            let world = self.app.world_mut();
            let mut captions = world.query::<&Caption>();
            let texts = captions.iter(world).map(|caption| text(&caption.spans));
            texts.filter(|text| text.contains(words)).count()
        }
    }

    #[test]
    fn a_crate_comes_from_the_wire_into_the_chat() {
        let mut screen = WinScreen::new();
        let mut open = |items: &[(i32, &str)]| {
            let drop = Blob(signed(ANN, items));
            let player = ANN;
            screen.hear(&HostPacket::SerializedDrop { player, drop });
            screen.count("unboxed")
        };
        assert_eq!(open(&[(1000, ""), (200, "color:red")]), 1);
        // The original ignores what it does not know.
        assert_eq!(open(&[(1000, ""), (123_456, "color:red")]), 1);
        assert_eq!(open(&[(1000, "")]), 1);
        let line = "Ann with a long name unboxed [Cap(red)]";
        assert_eq!(screen.count(line), 1);
    }

    #[test]
    fn presents_come_from_the_wire_into_the_list_one_by_one() {
        let mut screen = WinScreen::new();
        screen.give(ANN, 1000);
        let shown = |screen: &mut WinScreen| screen.count("received a drop!");
        assert_eq!(shown(&mut screen), 1);
        screen.give(ME, 123_456);
        screen.give(ME, 200);
        assert_eq!(shown(&mut screen), 1, "it is too early for the next one");
        for _ in 0..5 {
            screen.app.update();
        }
        assert_eq!(shown(&mut screen), 2);
        assert_eq!(screen.count("Ann with a l received a drop!"), 1);
        assert_eq!(screen.count("Me received a drop!"), 1);
        for name in ["Crab Box 1", "Cap"] {
            assert_eq!(screen.count(&format!("{name}{STAR}")), 1);
        }

        // A changed host does not fill the memory, and nothing is left for the next time.
        for _ in 0..500 {
            screen.give(ANN, 1000);
        }
        let set = |screen: &mut WinScreen, mode| {
            let world = screen.app.world_mut();
            world.resource_mut::<NextState<AppMode>>().set(mode);
            screen.app.update();
        };
        assert!(shown(&mut screen) < 200);
        set(&mut screen, AppMode::Loading);
        assert_eq!(shown(&mut screen), 0);
        set(&mut screen, AppMode::WinScreen);
        screen.app.update();
        assert_eq!(shown(&mut screen), 0);
    }

    #[test]
    fn a_crate_makes_a_line_with_the_colours_of_the_original() {
        let hat = Good::new("Cap", Rarity::Common);
        let line = |tags| unboxed("Ann", &hat, &Loot::read(200, tags));
        let plain = line("");
        assert_eq!(text(&plain), "Ann unboxed [Cap]");
        assert!(plain.iter().all(|(_, color)| *color == PLAIN));

        let red = line("color:red");
        assert_eq!(text(&red), "Ann unboxed [Cap(red)]");
        let colors: Vec<Color> = red.iter().map(|(_, color)| *color).collect();
        assert_eq!(colors, [BLUE, rgb(0xD21917), BLUE]);

        let all = line("color:black;shiny:0.5;brand:yike");
        assert_eq!(text(&all), "Ann unboxed [Shiny0.5 Brand yike Cap(black)]");
        assert_eq!(all[0].1, YELLOW);
    }

    #[test]
    fn everything_special_has_a_line_of_its_own() {
        let specials = |tags| specials(&Loot::read(200, tags));
        assert_eq!(specials("rarity:rare"), []);
        let all = specials("shiny:0.6;brand:yike;color:red");
        assert_eq!(text(&all), "Color: red\nBrand: yike\nShiny: (60)");
        // Twice as bright as the colour itself, and no brighter than white.
        assert_eq!(all[1].1, Color::srgb(1.0, 50.0 / 255.0, 46.0 / 255.0));
        assert_eq!(text(&specials("shiny:0.55")), "Shiny: (55)");
        assert_eq!(text(&specials("shiny:very")), "");
        assert_eq!(text(&specials("shiny:1e38")), "");
    }

    #[test]
    fn a_thing_that_is_looked_at_says_how_rare_everything_is() {
        let title = title(&Good::new("Cap", Rarity::Rare));
        assert_eq!(text(&title), format!("Cap{STAR}(Rare)"));
        assert_eq!([title[0].1, title[1].1], [Color::WHITE, RED]);

        let extras = |tags| extras(&Loot::read(200, tags));
        assert!(extras("rarity:rare;color:;shiny:very").is_empty());
        let all = extras("shiny:0.6;brand:yike;color:orange");
        let lines = all.iter().map(|it| (text(&it.text), it.rarity.0.as_str()));
        let expected = [
            ("Color: orange", "(Rare)"),
            ("Brand: yike", "(rare)"),
            ("Shiny: 60%", "(Legendary)"),
        ];
        assert!(lines.eq(expected.map(|(line, rarity)| (line.to_owned(), rarity))));
        // The colour itself is not made brighter here.
        let colors = all.iter().map(|it| [it.text[1].1, it.rarity.1]);
        assert!(colors.eq([[rgb(0xFF6900), RED], [YELLOW; 2], [YELLOW; 2]]));
    }

    #[test]
    fn the_box_beside_a_thing_has_all_that_steam_says() {
        let hat = Good::new("Cap", Rarity::Rare);
        let lines = |tags| attributes(&hat, 200, tags);
        let all = lines("color:red;shiny:0.6;brand:yike;odd;empty:");
        let expected = "rarity:   Rare\ncolor:    red\nshiny:    0.6\nbrand:    yike\nRareness: 20";
        assert_eq!(text(&all), expected);
        let values = all.iter().skip(1).step_by(2);
        let colors: Vec<Color> = values.map(|(_, color)| *color).collect();
        let bright_red = Color::srgb(1.0, 50.0 / 255.0, 46.0 / 255.0);
        assert_eq!(colors, [RED, bright_red, YELLOW, YELLOW, Color::WHITE]);
        // A name that is too long for its column still has a space behind it.
        let odd = "rarity:   Rare\nsomething new: 1\nRareness: 3";
        assert_eq!(text(&lines("something new:1")), odd);
    }

    #[test]
    fn shines_are_written_as_dot_net_does() {
        for (shine, hundredths) in [("0", "0"), ("1", "100"), ("0.123456", "12.3456")] {
            assert_eq!(hundredfold(shine).as_deref(), Some(hundredths));
        }
    }
}
