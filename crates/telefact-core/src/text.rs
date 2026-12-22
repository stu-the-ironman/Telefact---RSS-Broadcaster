use crate::charset::{encode_text, NationalOption};

/// Decode common named and numeric HTML entities.
///
/// Unknown entities are left untouched. Numeric entities (`&#163;`,
/// `&#xA3;`) are decoded when they map to a valid Unicode scalar value.
pub fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let ch = input[i..].chars().next().expect("valid char boundary");
        if ch == '&' {
            if let Some(rel_end) = input[i + 1..].find(';') {
                let entity = &input[i + 1..i + 1 + rel_end];
                if !entity.is_empty()
                    && entity.len() <= 10
                    && !entity.contains('&')
                    && !entity.chars().any(char::is_whitespace)
                {
                    if let Some(decoded) = decode_entity(entity) {
                        out.push_str(&decoded);
                        i += 1 + rel_end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_entity(entity: &str) -> Option<String> {
    if let Some(number) = entity.strip_prefix('#') {
        let value = if let Some(hex) = number
            .strip_prefix('x')
            .or_else(|| number.strip_prefix('X'))
        {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            number.parse::<u32>().ok()?
        };
        let ch = char::from_u32(value)?;
        if ch == '\0' {
            return None;
        }
        return Some(ch.to_string());
    }

    let decoded = match entity {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" | "ensp" | "emsp" | "thinsp" => " ",
        "shy" | "zwnj" | "zwj" => "",
        "ndash" => "–",
        "mdash" => "—",
        "hellip" => "…",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "laquo" => "«",
        "raquo" => "»",
        "pound" => "£",
        "euro" => "€",
        "cent" => "¢",
        "yen" => "¥",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "deg" => "°",
        "plusmn" => "±",
        "times" => "×",
        "divide" => "÷",
        "micro" => "µ",
        "middot" => "·",
        "bull" => "•",
        "sect" => "§",
        "para" => "¶",
        "frac12" => "½",
        "frac14" => "¼",
        "frac34" => "¾",
        "sup2" => "²",
        "sup3" => "³",
        "aacute" => "á",
        "agrave" => "à",
        "acirc" => "â",
        "auml" => "ä",
        "aring" => "å",
        "atilde" => "ã",
        "aelig" => "æ",
        "ccedil" => "ç",
        "eacute" => "é",
        "egrave" => "è",
        "ecirc" => "ê",
        "euml" => "ë",
        "iacute" => "í",
        "igrave" => "ì",
        "icirc" => "î",
        "iuml" => "ï",
        "ntilde" => "ñ",
        "oacute" => "ó",
        "ograve" => "ò",
        "ocirc" => "ô",
        "otilde" => "õ",
        "ouml" => "ö",
        "oslash" => "ø",
        "uacute" => "ú",
        "ugrave" => "ù",
        "ucirc" => "û",
        "uuml" => "ü",
        "yacute" => "ý",
        "yuml" => "ÿ",
        "szlig" => "ß",
        "Aacute" => "Á",
        "Agrave" => "À",
        "Acirc" => "\u{00C2}",
        "Auml" => "Ä",
        "Aring" => "Å",
        "AElig" => "Æ",
        "Ccedil" => "Ç",
        "Eacute" => "É",
        "Egrave" => "È",
        "Ecirc" => "Ê",
        "Euml" => "Ë",
        "Iacute" => "Í",
        "Igrave" => "Ì",
        "Icirc" => "Î",
        "Iuml" => "Ï",
        "Ntilde" => "Ñ",
        "Oacute" => "Ó",
        "Ograve" => "Ò",
        "Ocirc" => "Ô",
        "Otilde" => "Õ",
        "Ouml" => "Ö",
        "Oslash" => "Ø",
        "Uacute" => "Ú",
        "Ugrave" => "Ù",
        "Ucirc" => "Û",
        "Uuml" => "Ü",
        "Yacute" => "Ý",
        _ => return None,
    };
    Some(decoded.to_owned())
}

/// Remove HTML/XML-style tags from text.
///
/// Only tag-like `<...>` spans are removed (starting with a letter, `/`, `!`
/// or `?`); comparison signs like `a < b` are preserved. Removed tags are
/// replaced with a space so adjacent block elements do not merge words.
pub fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let ch = input[i..].chars().next().expect("valid char boundary");
        if ch == '<' {
            let rest = &input[i + 1..];
            let first = rest.chars().next();
            let tag_like = matches!(
                first,
                Some(c) if c.is_ascii_alphabetic() || c == '/' || c == '!' || c == '?'
            );
            if tag_like {
                if let Some(rel) = rest.find('>') {
                    out.push(' ');
                    i += 1 + rel + 1;
                    continue;
                }
            }
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Collapse all runs of whitespace into single spaces and trim the ends.
pub fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Decode entities, strip HTML tags and collapse whitespace, returning clean
/// Unicode presentation text (one logical character per character, but still
/// requiring G0 encoding before it is placed on the 40-column grid).
pub fn clean_feed_text(input: &str) -> String {
    let decoded = decode_html_entities(input);
    let stripped = strip_html_tags(&decoded);
    // Some feeds double-encode markup (`&amp;lt;p&amp;gt;`), so decode once
    // more after tag removal.
    let decoded_again = decode_html_entities(&stripped);
    collapse_whitespace(&decoded_again)
}

/// Clean feed text (entities, HTML tags, whitespace) and encode it into 7-bit
/// Teletext G0 codes for the selected national option subset.
pub fn sanitize_feed_text(input: &str, option: NationalOption) -> String {
    encode_text(&clean_feed_text(input), option)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_named_and_numeric_entities() {
        assert_eq!(
            decode_html_entities("Fish &amp; Chips &pound;5 &#8211; &#x2019;ok&#x27;"),
            "Fish & Chips £5 – ’ok'"
        );
        assert_eq!(decode_html_entities("caf&eacute;"), "café");
        assert_eq!(decode_html_entities("&unknown; stays"), "&unknown; stays");
        assert_eq!(decode_html_entities("100% & more"), "100% & more");
    }

    #[test]
    fn strips_tags_but_keeps_comparisons() {
        assert_eq!(
            strip_html_tags("<p>Hello <b>World</b></p><br/>Next"),
            " Hello  World   Next"
        );
        assert_eq!(strip_html_tags("a < b and c > d"), "a < b and c > d");
        assert_eq!(strip_html_tags("<!-- comment -->Text"), " Text");
        assert_eq!(strip_html_tags("unterminated <tag"), "unterminated <tag");
    }

    #[test]
    fn sanitize_removes_markup_and_encodes_unicode() {
        let cleaned = sanitize_feed_text(
            "<p>It&#8217;s &pound;5 &amp; caf&eacute; &mdash; <b>great</b></p>",
            NationalOption::English,
        );
        assert!(cleaned.is_ascii());
        assert!(cleaned.contains("It's"));
        assert!(cleaned.contains("cafe"));
        assert!(cleaned.contains("great"));
        assert!(cleaned.bytes().any(|b| b == 0x23), "pound sign code");
        assert!(!cleaned.contains('<'));
        assert!(!cleaned.contains("&amp;"));
        assert!(cleaned.contains(" & "));
    }

    #[test]
    fn sanitize_handles_double_encoded_markup() {
        let cleaned = sanitize_feed_text(
            "&lt;p&gt;Hello &amp;amp; goodbye&lt;/p&gt;",
            NationalOption::English,
        );
        assert_eq!(cleaned, "Hello & goodbye");
    }

    #[test]
    fn sanitize_collapses_whitespace() {
        let cleaned = sanitize_feed_text("  one\n\t two   three  ", NationalOption::English);
        assert_eq!(cleaned, "one two three");
    }

    #[test]
    fn clean_feed_text_keeps_unicode_for_later_encoding() {
        assert_eq!(clean_feed_text("<p>Caf&eacute; &pound;5</p>"), "Café £5");
    }
}
