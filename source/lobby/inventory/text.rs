//! The marks of TextMesh Pro in the descriptions of things.

use super::super::goods::Span;
use crate::ui::caption::STAR;
use bevy::prelude::*;

/// The pieces of a text with their colours. `color` counts where the text does not name another
/// one. Words between `<i>` and `</i>` stand upright here. What is no mark stays as it is.
pub fn read(text: &str, color: Color) -> Vec<Span> {
    let mut colors = vec![color];
    let mut spans: Vec<Span> = Vec::new();
    let mut write = |text: &str, color: Color| match spans.last_mut() {
        Some((last, tint)) if *tint == color => last.push_str(text),
        _ if text.is_empty() => {}
        _ => spans.push((text.to_owned(), color)),
    };
    // One of the texts ends with a carriage return, which nobody sees.
    let text = text.replace('\r', "");
    let mut rest = &text[..];
    while let Some((before, mark, after)) = next_mark(rest) {
        let color = colors.last().copied().unwrap_or(color);
        write(before, color);
        match mark {
            Mark::Color(color) => colors.push(color),
            // The first one belongs to the text itself.
            Mark::ColorEnds if colors.len() > 1 => {
                colors.pop();
            }
            Mark::Break => write("\n", color),
            Mark::Star(own) => write(STAR.encode_utf8(&mut [0; 4]), own),
            Mark::ColorEnds | Mark::Slant => {}
        }
        rest = after;
    }
    write(rest, colors.last().copied().unwrap_or(color));
    spans
}

enum Mark {
    Color(Color),
    ColorEnds,
    Break,
    /// `<sprite=4>`, which has a colour of its own.
    Star(Color),
    /// `<i>` or `</i>`.
    Slant,
}

/// The next mark, and the text before and behind it.
fn next_mark(text: &str) -> Option<(&str, Mark, &str)> {
    let starts = text.match_indices('<');
    let mut marks = starts.filter_map(|(start, _)| {
        let (mark, after) = text[start + 1..].split_once('>')?;
        Some((&text[..start], read_mark(mark)?, after))
    });
    marks.next()
}

fn read_mark(mark: &str) -> Option<Mark> {
    match mark {
        "/color" => Some(Mark::ColorEnds),
        "br" => Some(Mark::Break),
        "i" | "/i" => Some(Mark::Slant),
        _ => {
            if let Some(color) = mark.strip_prefix("color=") {
                read_color(color).map(Mark::Color)
            } else {
                let color = mark.strip_prefix("sprite=4 color=")?;
                read_color(color).map(Mark::Star)
            }
        }
    }
}

fn read_color(color: &str) -> Option<Color> {
    let color = Srgba::hex(color.strip_prefix('#')?).ok()?;
    Some(color.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Color = Color::WHITE;

    fn color(hex: &str) -> Color {
        read_color(hex).unwrap()
    }

    fn span(text: &str, color: Color) -> Span {
        (text.to_owned(), color)
    }

    #[test]
    fn a_plain_text_has_one_colour() {
        let text = "I'm <3 years old > you";
        assert_eq!(read(text, PLAIN), [span(text, PLAIN)]);
        assert_eq!(read("", PLAIN), []);
        assert_eq!(
            read("one<br>two\nthree", PLAIN),
            [span("one\ntwo\nthree", PLAIN)]
        );
        // An unknown mark is no reason to lose anything.
        let odd = "<b>bold</b> <color=red>red <color=#12>and <br";
        assert_eq!(read(odd, PLAIN), [span(odd, PLAIN)]);
    }

    #[test]
    fn the_text_of_a_crate_has_the_colours_of_its_things() {
        let text = "Collection<br><color=#EAEAEA>Messy</color><br><color=#52ADFF>Scarf<br>\
                    <color=#FF3D39>Levi</color>?<br><color=#C6E2FF>\
                    <sprite=4 color=#FFEB39>Unique <i>colors</i></color>\"\r";
        let [grey, blue, red] = ["#EAEAEA", "#52ADFF", "#FF3D39"].map(color);
        let expected = [
            span("Collection\n", PLAIN),
            span("Messy", grey),
            span("\n", PLAIN),
            span("Scarf\n", blue),
            span("Levi", red),
            // The colour before is still open.
            span("?\n", blue),
            span(&STAR.to_string(), color("#FFEB39")),
            span("Unique colors", color("#C6E2FF")),
            span("\"", blue),
        ];
        assert_eq!(read(text, PLAIN), expected);
        assert_eq!(read("</color>a</color>", PLAIN), [span("a", PLAIN)]);
    }
}
