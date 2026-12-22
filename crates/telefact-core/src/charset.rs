use serde::{Deserialize, Serialize};

/// National option subset applied at the variable positions of the Latin G0
/// set (ETSI EN 300 706 V1.2.1 §15.6.2, table 36).
///
/// `Primary` is the raw Latin G0 primary set (table 35); `English` is the UK
/// English national option subset used for the Telefact/Ceefax-style service.
/// Further national subsets can be added without changing the cell model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NationalOption {
    Primary,
    #[default]
    English,
}

/// Map a 7-bit Teletext G0 character code to the Unicode glyph it represents
/// for the selected national option subset.
pub fn latin_g0_char(code: u8, option: NationalOption) -> char {
    let code = code & 0x7f;
    if code < 0x20 {
        return ' ';
    }
    match option {
        NationalOption::Primary => match code {
            0x24 => '¤',
            0x7f => '■',
            _ => code as char,
        },
        NationalOption::English => match code {
            0x23 => '£',
            0x24 => '$',
            0x40 => '@',
            0x5b => '←',
            0x5c => '½',
            0x5d => '→',
            0x5e => '↑',
            0x5f => '#',
            0x60 => '–',
            0x7b => '¼',
            0x7c => '‖',
            0x7d => '¾',
            0x7e => '÷',
            0x7f => '■',
            _ => code as char,
        },
    }
}

/// Reverse of [`latin_g0_char`]: find the G0 code that displays `glyph`.
///
/// Returns `None` for characters that are not part of the selected subset.
pub fn encode_glyph(glyph: char, option: NationalOption) -> Option<u8> {
    (0x20..=0x7f).find(|&code| latin_g0_char(code, option) == glyph)
}

/// Encode arbitrary Unicode text into a string of 7-bit Teletext G0 codes.
///
/// Unsupported punctuation is transliterated (smart quotes to ASCII quotes,
/// dashes, ellipses, fractions, currency symbols) and common accented Latin
/// letters lose their diacritics. Combining marks are dropped. Anything still
/// unrepresentable becomes `?`, so the result is always safe for the 40-column
/// grid (one byte == one cell).
pub fn encode_text(text: &str, option: NationalOption) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if let Some(code) = encode_glyph(ch, option) {
            out.push(code as char);
            continue;
        }
        if ch.is_whitespace() {
            if let Some(code) = encode_glyph(' ', option) {
                out.push(code as char);
            }
            continue;
        }
        // Drop combining diacritical marks after base characters.
        if (0x0300..=0x036f).contains(&(ch as u32)) {
            continue;
        }
        if ch.is_ascii() {
            let fallback = match ch {
                '[' => '(',
                '\\' => '/',
                ']' => ')',
                '^' => '\'',
                '_' => '-',
                '`' => '\'',
                '{' => '(',
                '|' => '!',
                '}' => ')',
                '~' => '-',
                _ => '?',
            };
            let code = encode_glyph(fallback, option)
                .or_else(|| encode_glyph(fallback, NationalOption::English))
                .unwrap_or(b'?');
            out.push(code as char);
            continue;
        }
        for replacement in transliterate_char(ch).chars() {
            if let Some(code) = encode_glyph(replacement, option)
                .or_else(|| encode_glyph(replacement, NationalOption::English))
            {
                out.push(code as char);
            } else if replacement.is_ascii() {
                out.push(replacement);
            } else {
                out.push('?');
            }
        }
    }
    out
}

/// Best-effort ASCII transliteration for non-ASCII characters that are not
/// directly representable in the Teletext G0 set.
pub fn transliterate_char(ch: char) -> &'static str {
    match ch {
        '‘' | '’' | '‚' | '‛' | '′' | '´' => "'",
        '“' | '”' | '„' | '‟' | '″' | '«' | '»' => "\"",
        '–' | '—' | '―' | '−' | '‐' | '‑' => "-",
        '…' => "...",
        '•' | '∙' => "*",
        '·' | '‧' => ".",
        '€' => "EUR",
        '£' => "GBP",
        '¥' => "YEN",
        '¢' => "c",
        '©' => "(c)",
        '®' => "(R)",
        '™' => "(TM)",
        '°' => "o",
        '±' => "+/-",
        '×' => "x",
        '÷' => "/",
        'µ' => "u",
        '§' => "S",
        '¶' => "P",
        '½' => "1/2",
        '¼' => "1/4",
        '¾' => "3/4",
        '²' => "2",
        '³' => "3",
        '¹' => "1",
        '⁄' => "/",
        'À' | 'Á' | '\u{00C2}' | '\u{00C3}' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą' => "A",
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'Æ' => "AE",
        'æ' => "ae",
        'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => "C",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'Ð' | 'Ď' | 'Đ' => "D",
        'ð' | 'ď' | 'đ' => "d",
        'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => "E",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => "G",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'Ĥ' | 'Ħ' => "H",
        'ĥ' | 'ħ' => "h",
        'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => "I",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'Ĵ' => "J",
        'ĵ' => "j",
        'Ķ' => "K",
        'ķ' => "k",
        'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' | 'Ł' => "L",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'Ñ' | 'Ń' | 'Ņ' | 'Ň' => "N",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => "O",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'Œ' => "OE",
        'œ' => "oe",
        'Ŕ' | 'Ŗ' | 'Ř' => "R",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'Ś' | 'Ŝ' | 'Ş' | 'Š' => "S",
        'ś' | 'ŝ' | 'ş' | 'š' => "s",
        'ß' => "ss",
        'Ţ' | 'Ť' | 'Ŧ' => "T",
        'ţ' | 'ť' | 'ŧ' => "t",
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => "U",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'Ý' | 'Ŷ' | 'Ÿ' => "Y",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'Ź' | 'Ż' | 'Ž' => "Z",
        'ź' | 'ż' | 'ž' => "z",
        'Þ' => "TH",
        'þ' => "th",
        'Ĳ' => "IJ",
        'ĳ' => "ij",
        _ => "?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_subset_specials() {
        let specials = [
            (0x23, '£'),
            (0x24, '$'),
            (0x40, '@'),
            (0x5b, '←'),
            (0x5c, '½'),
            (0x5d, '→'),
            (0x5e, '↑'),
            (0x5f, '#'),
            (0x60, '–'),
            (0x7b, '¼'),
            (0x7c, '‖'),
            (0x7d, '¾'),
            (0x7e, '÷'),
            (0x7f, '■'),
        ];
        for (code, expected) in specials {
            assert_eq!(
                latin_g0_char(code, NationalOption::English),
                expected,
                "code 0x{code:02X}"
            );
            assert_eq!(
                encode_glyph(expected, NationalOption::English),
                Some(code),
                "glyph {expected}"
            );
        }
    }

    #[test]
    fn primary_subset_keeps_ascii_punctuation() {
        assert_eq!(latin_g0_char(0x23, NationalOption::Primary), '#');
        assert_eq!(latin_g0_char(0x24, NationalOption::Primary), '¤');
        assert_eq!(latin_g0_char(0x5b, NationalOption::Primary), '[');
        assert_eq!(latin_g0_char(0x60, NationalOption::Primary), '`');
        assert_eq!(latin_g0_char(0x7e, NationalOption::Primary), '~');
        assert_eq!(latin_g0_char(0x7f, NationalOption::Primary), '■');
        assert_eq!(encode_glyph('#', NationalOption::Primary), Some(0x23));
    }

    #[test]
    fn control_codes_render_as_space() {
        assert_eq!(latin_g0_char(0x00, NationalOption::English), ' ');
        assert_eq!(latin_g0_char(0x1f, NationalOption::English), ' ');
    }

    #[test]
    fn encode_text_handles_uk_glyphs_and_ascii() {
        let encoded = encode_text("Hello £5 #1", NationalOption::English);
        let bytes: Vec<u8> = encoded.bytes().collect();
        assert_eq!(bytes[6], 0x23, "£ maps to 0x23");
        assert_eq!(bytes[9], 0x5f, "# maps to 0x5F");
        assert!(encoded.is_ascii());
    }

    #[test]
    fn encode_text_normalises_unicode_punctuation_and_accents() {
        let encoded = encode_text("Café ‘quoted’ — £10…", NationalOption::English);
        assert!(encoded.is_ascii());
        assert!(encoded.contains("Cafe"));
        assert!(encoded.contains("'quoted'"));
        assert!(encoded.contains("-"));
        assert!(encoded.contains("..."));
        assert!(encoded.bytes().any(|b| b == 0x23));
    }

    #[test]
    fn encode_text_maps_unsupported_ascii_punctuation() {
        let encoded = encode_text("a~b|c[d]e", NationalOption::English);
        assert!(encoded.is_ascii());
        assert_eq!(encoded, "a-b!c(d)e");
    }

    #[test]
    fn encode_text_falls_back_to_question_mark_for_emoji() {
        let encoded = encode_text("Hi 😀", NationalOption::English);
        assert_eq!(encoded, "Hi ?");
    }

    #[test]
    fn encode_text_never_emits_non_ascii() {
        let sample = "ÀÉÎÕÜ ñ ç ß æ œ € © ™ × ÷ ½ ¾ ← → ↑ ■ \u{0301}";
        for option in [NationalOption::Primary, NationalOption::English] {
            let encoded = encode_text(sample, option);
            assert!(
                encoded.is_ascii(),
                "non-ASCII output for {option:?}: {encoded:?}"
            );
            assert!(!encoded.chars().any(|c| (c as u32) < 0x20));
        }
    }
}
