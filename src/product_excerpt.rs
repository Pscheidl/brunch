const MAX_CHARS: usize = 120;

/// A first-sentence preview with a Unicode-safe, word-boundary length limit.
pub(crate) fn excerpt(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = text.char_indices().find_map(|(index, ch)| {
        if !matches!(ch, '.' | '!' | '?') {
            return None;
        }
        if ch == '.' {
            let word = text[..index]
                .split_whitespace()
                .next_back()
                .unwrap_or_default()
                .to_lowercase();
            if matches!(word.as_str(), "např" | "tj" | "tzn" | "tzv" | "cca" | "č") {
                return None;
            }
        }
        let end = index + ch.len_utf8();
        let rest = text[end..].trim_start_matches(['"', '\'', '”', '“', '»', ')', ']']);
        if rest.is_empty() || rest.starts_with(char::is_whitespace) {
            Some(text.len() - rest.len())
        } else {
            None
        }
    });
    let sentence = &text[..end.unwrap_or(text.len())];
    if sentence.len() == text.len() && sentence.chars().count() <= MAX_CHARS {
        return sentence.to_owned();
    }
    let sentence = sentence.trim_end_matches(['.', '…']);
    if sentence.chars().count() <= MAX_CHARS - 3 {
        return format!("{sentence}...");
    }
    let end = sentence.char_indices().nth(MAX_CHARS - 3).unwrap().0;
    let prefix = &sentence[..end];
    let boundary = prefix.rfind(' ').filter(|index| *index > 0).unwrap_or(end);
    format!(
        "{}...",
        prefix[..boundary].trim_end().trim_end_matches(['.', '…'])
    )
}

#[cfg(test)]
mod tests {
    use super::excerpt;

    #[test]
    fn keeps_the_first_sentence_or_compound_sentence() {
        assert_eq!(
            excerpt(" Jemný, vláčný a máslový.\nDalší informace."),
            "Jemný, vláčný a máslový..."
        );
        assert_eq!(
            excerpt("Vyberte si náplň, která vám chutná! Máme další."),
            "Vyberte si náplň, která vám chutná!..."
        );
        assert_eq!(
            excerpt("\"Poctivé pečivo.\" Další věta."),
            "\"Poctivé pečivo.\"..."
        );
        assert_eq!(excerpt("   \n\t "), "");
        assert_eq!(excerpt("Celý krátký popis."), "Celý krátký popis.");
        assert_eq!(
            excerpt("Krátký\n popis bez tečky"),
            "Krátký popis bez tečky"
        );
    }

    #[test]
    fn keeps_common_abbreviations_and_decimal_numbers() {
        assert_eq!(
            excerpt("Ochutnejte např. sýr s obsahem 3.5 % tuku. Více zde."),
            "Ochutnejte např. sýr s obsahem 3.5 % tuku..."
        );
    }

    #[test]
    fn truncates_long_czech_copy_without_broken_characters_or_words() {
        let text = "Žitný chléb s čerstvou náplní ".repeat(12);
        let short = excerpt(&text);
        assert!(short.chars().count() <= 120);
        assert!(short.ends_with("..."));
        let prefix = short.strip_suffix("...").unwrap();
        assert!(text.starts_with(prefix));
        assert!(text[prefix.len()..].starts_with(' '));
        assert_eq!(excerpt(&"ž".repeat(121)), format!("{}...", "ž".repeat(117)));
        assert_eq!(excerpt(&"ž".repeat(120)), "ž".repeat(120));
    }
}
