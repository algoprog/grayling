//! Sentences: splitting a stretch of typed text into them, and `clean`, the rules that drop what must never be kept (numbers, addresses,
//! links, tokens that look like keys or passwords). Pure functions; no text is ever written anywhere from here.

/// The fewest words a sentence has to be kept.
pub const MIN_WORDS: usize = 3;
/// The longest sentence kept, in characters (a longer one is not a sentence).
pub const MAX_CHARS: usize = 1000;
/// The longest word a kept sentence may hold, in characters.
pub const MAX_WORD: usize = 24;

/// Scripts written without spaces between words: their words are counted by pairs of characters, and a run of them is not one word.
fn unspaced(c: char) -> bool {
    matches!(c,
        '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{2FA1F}'
        | '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}'
        | '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}')
}

/// A letter, or a mark that belongs to one (accents, vowel signs, the joiners of Persian and Indic scripts).
fn letterish(c: char) -> bool {
    c.is_alphabetic()
        || matches!(c,
            '\u{0300}'..='\u{036F}' | '\u{0483}'..='\u{0489}' | '\u{064B}'..='\u{065F}' | '\u{0900}'..='\u{0903}'
            | '\u{093A}'..='\u{094F}' | '\u{0E31}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}' | '\u{200C}' | '\u{200D}'
            | '\u{3099}' | '\u{309A}')
}

/// How many words a text has: the pieces between spaces, and for the scripts without spaces one for each two characters.
pub fn word_count(s: &str) -> usize {
    s.split_whitespace()
        .map(|t| {
            let u = t.chars().filter(|&c| unspaced(c)).count();
            if u > 0 {
                u.div_ceil(2)
            } else if t.chars().any(|c| letterish(c) || c.is_numeric()) {
                1
            } else {
                0
            }
        })
        .sum()
}

/// The runs of a text that are words: between spaces, and between characters of the scripts without spaces.
fn runs(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| c.is_whitespace() || unspaced(c)).filter(|r| !r.is_empty())
}

/// The sentence as it is kept, or `None` when it must not be: it holds a run of four digits, an `@`, `://`, `www.`, a word over 24
/// characters, a word that mixes letters and digits, or more than a third of its characters are neither letters nor spaces.
pub fn clean(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s.contains('@') || s.contains("://") || s.to_lowercase().contains("www.") {
        return None;
    }
    let mut digits = 0;
    for c in s.chars() {
        if c.is_numeric() {
            digits += 1;
            if digits >= 4 {
                return None;
            }
        } else {
            digits = 0;
        }
    }
    for w in runs(s) {
        if w.chars().count() > MAX_WORD {
            return None;
        }
        if w.chars().any(letterish) && w.chars().any(char::is_numeric) {
            return None;
        }
    }
    let total = s.chars().count();
    let odd = s.chars().filter(|&c| !letterish(c) && !c.is_whitespace()).count();
    if odd * 3 > total {
        return None;
    }
    Some(s.to_string())
}

/// Ends a sentence when a space (or the end) follows.
fn ends_with_space(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…' | '।' | '॥' | '؟' | '։' | '።' | '‼' | '⁇' | '⁈' | '⁉' | '\u{37e}')
}

fn greek(c: char) -> bool {
    matches!(c, '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}')
}

/// Ends a sentence wherever it stands (scripts that put no space after it).
fn ends_anywhere(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '｡' | '။' | '។')
}

fn closer(c: char) -> bool {
    matches!(c, '"' | '\'' | ')' | ']' | '}' | '”' | '’' | '»' | '›' | '」' | '』' | '）' | '】')
}

fn hard_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The byte offsets where sentences end in `s` (after the closing marks that follow a full stop). A small splitter that works for scripts
/// written with `. ! ? …` and for `。！？ । ؟`: a full stop that has a letter or digit right after it ("3.5", "e.g.") does not end one.
pub fn boundaries(s: &str) -> Vec<usize> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (_, mut c) = chars[i];
        // The Greek question mark is typed as a semicolon.
        if c == ';' && i > 0 && greek(chars[i - 1].1) {
            c = '\u{37e}';
        }
        if hard_break(c) {
            out.push(chars[i].0);
            i += 1;
            continue;
        }
        if ends_with_space(c) || ends_anywhere(c) {
            let mut j = i;
            let mut any_space_kind = false;
            while j < chars.len() && (ends_with_space(chars[j].1) || ends_anywhere(chars[j].1) || (j == i && c == '\u{37e}')) {
                any_space_kind |= ends_with_space(chars[j].1) || c == '\u{37e}';
                j += 1;
            }
            let mut k = j;
            while k < chars.len() && closer(chars[k].1) {
                k += 1;
            }
            let at_end = k >= chars.len();
            let spaced = at_end || chars[k].1.is_whitespace();
            if spaced || !any_space_kind {
                out.push(if at_end { s.len() } else { chars[k].0 });
            }
            i = k.max(i + 1);
            continue;
        }
        i += 1;
    }
    out
}

/// The sentences of a stretch of typed text, trimmed, with the unfinished one at its end (a message that ends without a full stop is one).
/// Only those of [`MIN_WORDS`] words or more and at most [`MAX_CHARS`] characters.
pub fn split(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut cut = |piece: &str| {
        let t = piece.trim();
        if word_count(t) >= MIN_WORDS && t.chars().count() <= MAX_CHARS {
            out.push(t.to_string());
        }
    };
    for b in boundaries(s) {
        if b > from {
            cut(&s[from..b]);
            from = b;
        }
    }
    cut(&s[from..]);
    out
}

// ---- the text around a box

/// The most characters of the text around a box that are sent or kept (the engine is given at most as many of a request's texts).
pub const AROUND_MAX_CHARS: usize = grayling_typing::logic::MAX_CHARS;

/// Python's `str.isspace()`, as the engine's and the trainer's cut of words takes it.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// The text from the `n`-th word from its end to the end of its last word: the cut of the engine (`vocab::last_words`) and of the trainer
/// (`last_words`), so that what is kept and sent is read the same way. "" for `n` 0 or a text with no words.
pub fn last_words(text: &str, n: usize) -> &str {
    if n == 0 {
        return "";
    }
    let mut starts = Vec::new();
    let mut prev = true;
    for (i, c) in text.char_indices() {
        let ws = is_space(c);
        if prev && !ws {
            starts.push(i);
        }
        prev = ws;
    }
    let Some(&from) = starts.get(starts.len().saturating_sub(n)) else { return "" };
    &text[from..text.trim_end_matches(is_space).len()]
}

/// The text around a box as a request gives it to the models (`reply`): its last `words` words, and at most [`AROUND_MAX_CHARS`]
/// characters (a script with no spaces has few words). `None` when nothing is left.
pub fn around_to_ask(around: &str, words: usize) -> Option<String> {
    let cut = last_words(around, words);
    let cut = grayling_typing::logic::tail(cut, AROUND_MAX_CHARS).trim();
    (!cut.is_empty()).then(|| cut.to_string())
}

/// The text around a box as the bag keeps it: cut as [`around_to_ask`] cuts it, then every sentence that [`clean`] refuses (a number, an
/// address, a link, something that looks like a password) is left out, and the others go on in their order, one space between. `None` when
/// nothing is left.
pub fn around_to_keep(around: &str, words: usize) -> Option<String> {
    let cut = around_to_ask(around, words)?;
    let mut kept: Vec<String> = Vec::new();
    let mut from = 0;
    let mut piece = |p: &str| {
        if let Some(c) = clean(p) {
            kept.push(c);
        }
    };
    for b in boundaries(&cut) {
        if b > from {
            piece(&cut[from..b]);
            from = b;
        }
    }
    piece(&cut[from..]);
    (!kept.is_empty()).then(|| kept.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_table() {
        let keep = [
            "I will see you tomorrow at the cafe.",
            "Hello there, how are you doing today?",
            "It's not what I expected, but it's fine.",
            "Wait... what?! That can't be right.",
            "Καλημέρα σας, τι κάνετε σήμερα;",
            "今日は天気がいいですね、散歩に行きましょう。",
            "我们明天一起去公园玩吧，天气很好。",
            "Das ist ein ziemlich langer Satz mit Umlauten: für, über, Straße.",
            "आज मौसम बहुत अच्छा है, चलो बाहर चलें।",
            "هذا اليوم جميل جدا ونحن نحب الخروج",
            "Call me in 15 minutes or 123 seconds, please.",
            "ขอบคุณมากสำหรับความช่วยเหลือของคุณ",
        ];
        for s in keep {
            assert_eq!(clean(s).as_deref(), Some(s), "{s}");
        }
        let drop = [
            ("a year: 2024 was long", "four digits"),
            ("my card is 4111 1111 1111 1111 ok", "four digits"),
            ("pin 12345 is secret", "five digits"),
            ("call 555-1234 for me please", "digits after a dash"),
            ("write to me at someone@example.com now", "an @"),
            ("see https://example.com/page for more", "a link"),
            ("go to www.example.com please", "www."),
            ("go to WWW.Example.com please", "WWW."),
            ("my token is abcdefghijklmnopqrstuvwxyz ok", "a word over 24 characters"),
            ("the password is hunter2 for you", "letters and digits"),
            ("it is 5pm so we leave then", "letters and digits"),
            ("use Tr0ub4dor now please ok", "letters and digits"),
            ("x = (a + b) * [c / d] - {e} + 1", "non-letters"),
            ("$$$ !!! ??? ### @@@", "non-letters"),
            ("", "empty"),
            ("   ", "blank"),
            ("２０２４年の予定を考えましょう", "fullwidth digits"),
        ];
        for (s, why) in drop {
            assert_eq!(clean(s), None, "{why}: {s}");
        }
    }

    #[test]
    fn a_third_is_the_limit() {
        // 3 odd characters of 9 is a third, which stays; 4 of 9 goes.
        assert!(clean("ab, cd. e,").is_some());
        assert!(clean("a;b;c;d;e").is_none());
    }

    #[test]
    fn splitting() {
        assert_eq!(split("I went home. Then I slept well! Did you? Yes I did"), ["I went home.", "Then I slept well!", "Yes I did"]);
        // Fewer than three words are not a sentence.
        assert_eq!(split("Yes. No. I went to the shop today."), ["I went to the shop today."]);
        // A full stop inside a number or an abbreviation is not an end.
        assert_eq!(split("The price is 3.5 euros per kilo today."), ["The price is 3.5 euros per kilo today."]);
        assert_eq!(split("Wait... what is going on here?"), ["what is going on here?"]);
        assert_eq!(split("He said \"go home now.\" Then he left."), ["He said \"go home now.\"", "Then he left."]);
        assert_eq!(split("First line is here\nsecond line is here too"), ["First line is here", "second line is here too"]);
        // Scripts: no space after the stop.
        assert_eq!(
            split("今日は天気がいいですね。散歩に行きましょう。明日も晴れるといいな。"),
            ["今日は天気がいいですね。", "散歩に行きましょう。", "明日も晴れるといいな。"]
        );
        assert_eq!(split("आज मौसम बहुत अच्छा है। चलो बाहर चलें। क्या तुम आओगे?"), ["आज मौसम बहुत अच्छा है।", "चलो बाहर चलें।", "क्या तुम आओगे?"]);
        assert_eq!(split("هل تريد أن تأتي معنا؟ نعم أريد أن آتي."), ["هل تريد أن تأتي معنا؟", "نعم أريد أن آتي."]);
        assert_eq!(split("Τι κάνεις σήμερα; Είμαι πολύ καλά ευχαριστώ."), ["Τι κάνεις σήμερα;", "Είμαι πολύ καλά ευχαριστώ."]);
        assert_eq!(split("Wait… I was not done yet."), ["I was not done yet."]);
        assert!(split("").is_empty());
        // A very long run without an end is not a sentence.
        assert!(split(&"word ".repeat(400)).is_empty());
    }

    #[test]
    fn counting_words() {
        assert_eq!(word_count("one two  three"), 3);
        assert_eq!(word_count("今日は天気"), 3);
        assert_eq!(word_count("... !!!"), 0);
    }

    #[test]
    fn last_words_cuts_as_the_engine_and_the_trainer_do() {
        assert_eq!(last_words("  one two  three \n\n", 2), "two  three");
        assert_eq!(last_words("one two three", 3), "one two three");
        assert_eq!(last_words("one two three", 99), "one two three");
        assert_eq!(last_words("one two three", 0), "");
        assert_eq!(last_words("   \n ", 5), "");
        assert_eq!(last_words("", 5), "");
        assert_eq!(last_words("a\u{1c}b c", 2), "b c", "Python's isspace counts U+001C");
        let t: String = (0..130).map(|i| format!("w{i} ")).collect();
        let cut = last_words(&t, 100);
        assert_eq!(cut.split(' ').count(), 100);
        assert!(cut.starts_with("w30 ") && cut.ends_with("w129"));
    }

    #[test]
    fn the_text_around_is_cut_to_the_words_and_the_characters() {
        assert_eq!(around_to_ask("  Where shall we meet tomorrow?  ", 100).as_deref(), Some("Where shall we meet tomorrow?"));
        assert_eq!(around_to_ask("Where shall we meet tomorrow?", 2).as_deref(), Some("meet tomorrow?"));
        assert_eq!(around_to_ask("Where shall we meet tomorrow?", 0), None);
        assert_eq!(around_to_ask("  \n ", 100), None);
        // No spaces: few words, so the characters bound it.
        let long = "字".repeat(5000);
        assert_eq!(around_to_ask(&long, 100).unwrap().chars().count(), AROUND_MAX_CHARS);
    }

    #[test]
    fn the_text_around_that_is_kept_loses_what_clean_refuses_and_nothing_else() {
        let t = "Thanks for your note. My number is 5551234 if you need it. Are you free on Friday? Write to me at a@b.com. See https://x.org/y.";
        assert_eq!(around_to_keep(t, 100).as_deref(), Some("Thanks for your note. Are you free on Friday?"));
        // The cut comes first: the first sentence is only its last words then.
        assert_eq!(around_to_keep("Thanks for your note. Are you free on Friday?", 3).as_deref(), Some("free on Friday?"));
        assert_eq!(
            around_to_keep("Thanks for your note. Are you free on Friday?", 7).as_deref(),
            Some("your note. Are you free on Friday?")
        );
        // Everything refused, or nothing there: nothing.
        assert_eq!(around_to_keep("Call 555-1234 or write to me@x.org", 100), None);
        assert_eq!(around_to_keep("", 100), None);
        assert_eq!(around_to_keep("anything", 0), None);
        // A password-looking word and a mixed one go.
        assert_eq!(around_to_keep("Your code is hunter2x9 for now. Please reply soon.", 100).as_deref(), Some("Please reply soon."));
        // Short ones are kept: a question above a field is a few words.
        assert_eq!(around_to_keep("Your name", 100).as_deref(), Some("Your name"));
    }
}
