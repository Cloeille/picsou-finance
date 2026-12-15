//! Names as they are shown: LPB decorates its project names and wallet labels with emoji
//! ("Le Cabas 🎄", "Résidence Sapin 🏗️"); picsou shows them without.

use unicode_normalization::UnicodeNormalization;

/// The name without its emoji and pictographs, nor what only shapes them (variation selectors,
/// zero-width joiners, skin-tone modifiers, keycap and tag marks), with single spaces and no space
/// at either end. Letters, digits, accents, punctuation and other symbols (€, &, °) are kept.
/// Accents are composed first (NFC), so a combining accent stays on its letter. A name made of
/// emoji only comes out empty: the caller picks what to show instead.
pub fn display_name(name: &str) -> String {
    let chars: Vec<char> = name.nfc().collect();
    chars
        .iter()
        .enumerate()
        .filter(|&(i, &c)| !is_emoji_part(c) && !shown_as_emoji(c, chars.get(i + 1)))
        .map(|(_, &c)| c)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A text symbol drawn as an emoji (▶️, ©️): one followed by the emoji variation selector. A
/// keycap's digit, `#` or `*` stays ("1️⃣" → "1").
fn shown_as_emoji(c: char, next: Option<&char>) -> bool {
    next == Some(&'\u{FE0F}') && !(c.is_ascii_digit() || c == '#' || c == '*')
}

/// A character that is an emoji or pictograph, or only shapes one.
fn is_emoji_part(c: char) -> bool {
    matches!(
        u32::from(c),
        0x200D                // zero-width joiner
        | 0x20E3              // combining enclosing keycap
        // Miscellaneous technical: only its emoji (⌚, ⌨, ⏩, ⏰, ⏳, ⏸), not ⌀ or ⌘.
        | 0x231A..=0x231B
        | 0x2328
        | 0x23CF
        | 0x23E9..=0x23F3
        | 0x23F8..=0x23FA
        | 0x25FD..=0x25FE     // ◽ ◾, emoji by default
        // Miscellaneous symbols and dingbats (☀, ✨, ❤), but not the dingbat digits ❶–➓.
        | 0x2600..=0x2775
        | 0x2794..=0x27BF
        // Arrows and stars: only its emoji (⬅, ⬆, ⬇, ⬛, ⬜, ⭐, ⭕), not the other arrows.
        | 0x2B05..=0x2B07
        | 0x2B1B..=0x2B1C
        | 0x2B50
        | 0x2B55
        | 0xFE00..=0xFE0F     // variation selectors
        | 0x1F000..=0x1F0FF   // mahjong, dominoes, cards
        // Enclosed alphanumerics: only the emoji (🆎, 🆑–🆚) and the flags' regional
        // indicators, not the enclosed letters and digits (🄰, 🅐, 🄁).
        | 0x1F18E
        | 0x1F191..=0x1F19A
        | 0x1F1E6..=0x1F1FF
        | 0x1F200..=0x1FAFF   // pictographs, emoticons, skin tones (🎄, 🏗, 🏻)
        | 0xE0020..=0xE007F // tag characters (subdivision flags)
    )
}

/// The name as shown, or `fallback` when nothing is left of it.
pub(super) fn display_name_or(name: &str, fallback: &str) -> String {
    let shown = display_name(name);
    if shown.is_empty() {
        fallback.to_owned()
    } else {
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::display_name;

    #[test]
    fn emoji_and_what_shapes_them_go_and_the_spaces_close_up() {
        assert_eq!(display_name("Le Cabas 🎄"), "Le Cabas");
        assert_eq!(
            display_name("Résidence  Sapin \u{1F3D7}\u{FE0F}"),
            "Résidence Sapin"
        );
        // Stuck to the word, a sequence joined by ZWJ with a skin tone, a flag, a keycap.
        assert_eq!(
            display_name("Souscription au projet Le Cabas🎄"),
            "Souscription au projet Le Cabas"
        );
        assert_eq!(
            display_name("Villa 👩\u{1F3FD}\u{200D}🔧 Nice 🇫🇷"),
            "Villa Nice"
        );
        assert_eq!(display_name("Lot 1\u{FE0F}\u{20E3}"), "Lot 1");
        assert_eq!(display_name("✨ Les Lilas ✨"), "Les Lilas");
        // Emoji by default even without a selector, alone or in a name.
        assert_eq!(display_name("◽"), "");
        assert_eq!(display_name("Lot ◾ Nord◽"), "Lot Nord");
        assert_eq!(display_name("⏳ Bientôt ⭐"), "Bientôt");
        // A text symbol drawn as an emoji goes too; the same symbol as text stays.
        assert_eq!(
            display_name("Résidence \u{25B6}\u{FE0F} Les Lilas"),
            "Résidence Les Lilas"
        );
        assert_eq!(display_name("Lot \u{A9}\u{FE0F} \u{A9} 2"), "Lot © 2");
    }

    #[test]
    fn letters_digits_accents_and_punctuation_stay() {
        assert_eq!(
            display_name("Remboursement mensualité nº3 liée au projet L'Îlot (Lyon) – 2/2"),
            "Remboursement mensualité nº3 liée au projet L'Îlot (Lyon) – 2/2"
        );
        assert_eq!(display_name("Bonus 5 € & 2°"), "Bonus 5 € & 2°");
        // Symbols of the same blocks that are not emoji stay, and so do enclosed digits and
        // letters: "Lot ❶" and "Lot ❷" stay two names.
        assert_eq!(display_name("Résidence ⌀ 2 ⬈ ⯑"), "Résidence ⌀ 2 ⬈ ⯑");
        assert_eq!(display_name("Lot ❶ 🏗️"), "Lot ❶");
        assert_eq!(display_name("Lot 🄰 🅐 🆎"), "Lot 🄰 🅐");
        // A combining accent is composed onto its letter, not dropped.
        assert_eq!(display_name("Cafe\u{301}"), "Café");
        // Nothing but emoji: empty, for the caller to replace.
        assert_eq!(display_name(" 🎄 "), "");
    }
}
