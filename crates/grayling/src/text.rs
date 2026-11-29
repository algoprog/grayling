//! Python's string rules that the port relies on, so that the Rust code decides the same as the Python engine.

use unicode_general_category::{GeneralCategory as G, get_general_category};
use unicode_normalization::UnicodeNormalization;

/// Python's `str.isspace()` of one character: Unicode White_Space, plus the four separators U+001C..U+001F that Python counts.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.rstrip()`.
pub fn rstrip(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `str.lstrip()`.
pub fn lstrip(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

/// `unicodedata.normalize('NFC', s)`.
pub fn nfc(s: &str) -> String {
    s.nfc().collect()
}

/// Whether `nfc(s) == s`.
pub fn is_nfc(s: &str) -> bool {
    unicode_normalization::is_nfc(s)
}

/// Category L*.
pub fn is_letter(c: char) -> bool {
    matches!(get_general_category(c), G::UppercaseLetter | G::LowercaseLetter | G::TitlecaseLetter | G::ModifierLetter | G::OtherLetter)
}

/// Category M*.
pub fn is_mark(c: char) -> bool {
    matches!(get_general_category(c), G::NonspacingMark | G::SpacingMark | G::EnclosingMark)
}

/// Category N*.
pub fn is_number(c: char) -> bool {
    matches!(get_general_category(c), G::DecimalNumber | G::LetterNumber | G::OtherNumber)
}

/// `str.isalnum()` of one character (a letter or a number; marks and the underscore are not): `\w` without the underscore.
pub fn is_alnum(c: char) -> bool {
    is_letter(c) || is_number(c)
}

/// The length of the text in UTF-16 code units.
pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `c.lower()[:1]`: the first character of the lower case of one character (some have two: "İ" is "i" and a dot).
pub fn lower_first(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_as_python_has_them() {
        for c in ['\u{1c}', '\u{1f}', ' ', '\t', '\u{85}', '\u{a0}', '\u{2003}', '\u{3000}', '\u{2028}'] {
            assert!(is_space(c), "{c:?}");
        }
        for c in ['a', '\u{200b}', '\u{feff}', '\u{180e}', '\u{2060}', '_'] {
            assert!(!is_space(c), "{c:?}");
        }
        assert_eq!(rstrip("ab \u{a0}\n"), "ab");
        assert_eq!(lstrip("\u{1f} ab "), "ab ");
    }

    #[test]
    fn categories() {
        assert!(is_letter('é') && is_letter('中') && is_letter('ʰ') && !is_letter('1') && !is_letter('\u{301}'));
        assert!(is_mark('\u{301}') && is_mark('\u{903}') && !is_mark('a'));
        assert!(is_number('٣') && is_number('½') && is_number('Ⅷ') && !is_number('a'));
        assert!(is_alnum('a') && is_alnum('5') && is_alnum('中') && !is_alnum('_') && !is_alnum('\u{301}') && !is_alnum('-'));
    }

    #[test]
    fn normal_form_and_lengths() {
        assert_eq!(nfc("e\u{301}"), "\u{e9}");
        assert!(is_nfc("\u{e9}") && !is_nfc("e\u{301}"));
        assert_eq!(utf16_len("a😀é"), 4);
        assert_eq!(lower_first('Σ'), 'σ');
        assert_eq!(lower_first('İ'), 'i');
        assert_eq!(lower_first('1'), '1');
    }
}
