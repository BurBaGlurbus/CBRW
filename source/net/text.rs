//! Changes to texts that players write: words and addresses disappear, whatever the size of
//! their letters.

/// Puts `replacement` in place of a word that is given in small letters.
pub(super) fn replace_word(text: &str, word: &str, replacement: &str) -> String {
    replace(text, replacement, |rest| after_word(rest, word))
}

/// Cuts out web addresses, as the original's regular expression finds them
/// (`LobbyListing.SetUI` `0x147BB70`).
pub(super) fn without_addresses(text: &str) -> String {
    replace(text, "", after_address)
}

/// Looks at every place of the text once. `end` returns what follows if something to replace
/// begins there.
fn replace(text: &str, replacement: &str, end: impl Fn(&str) -> Option<&str>) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        if let Some(after) = end(rest) {
            result.push_str(replacement);
            rest = after;
        } else {
            result.push(character);
            rest = &rest[character.len_utf8()..];
        }
    }
    result
}

fn after_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let mut letters = text.chars();
    for wanted in word.chars() {
        let letter = letters.next()?;
        if !letter.to_lowercase().eq([wanted]) {
            return None;
        }
    }
    Some(letters.as_str())
}

/// A protocol, a name with at least one dot in it, and a path that does not end with a dot,
/// comma or colon.
fn after_address(text: &str) -> Option<&str> {
    let name = ["http://", "https://", "ftp://"]
        .iter()
        .find_map(|protocol| after_word(text, protocol))?;
    let mut rest = after_label(name)?;
    let mut dots = 0;
    while let Some(after) = rest.strip_prefix('.').and_then(after_label) {
        rest = after;
        dots += 1;
    }
    if dots == 0 {
        return None;
    }
    let in_path = |c: char| is_in_label(c) || ".,@?^=%&;:/~+#".contains(c);
    let end = rest.find(|c| !in_path(c)).unwrap_or(rest.len());
    let path = rest[..end].trim_end_matches(['.', ',', ':']);
    Some(&rest[path.len()..])
}

fn after_label(text: &str) -> Option<&str> {
    let end = text.find(|c| !is_in_label(c)).unwrap_or(text.len());
    (end > 0).then(|| &text[end..])
}

fn is_in_label(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_replaced_wherever_they_are() {
        let muck = |text| replace_word(text, "pest", "muck");
        assert_eq!(muck("You PeSt!"), "You muck!");
        assert_eq!(muck("tempestuous"), "temmuckuous");
        assert_eq!(muck("pespest pes"), "pesmuck pes");
        assert_eq!(muck("é\u{1f980}Pest"), "é\u{1f980}muck");
    }

    #[test]
    fn only_the_address_itself_is_cut_out() {
        for (text, left) in [
            ("join https://example.com/a?b=c now", "join  now"),
            ("Fun:HTTP://a.bc, really.", "Fun:, really."),
            ("see ftp://files.example.org/x_1.", "see ."),
            (
                "http://localhost is no address",
                "http://localhost is no address",
            ),
            ("https:// nothing", "https:// nothing"),
            ("http://a..b", "http://a..b"),
            ("example.com stays", "example.com stays"),
        ] {
            assert_eq!(without_addresses(text), left, "{text}");
        }
    }
}
