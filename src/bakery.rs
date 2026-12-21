//! Shared formatting for the interactive homepage and its server-rendered HTML.

pub fn section_text<'a>(intro: &'a str, about: &'a str) -> &'a str {
    if about.trim().is_empty() {
        intro
    } else {
        about
    }
}

pub fn hero_title(title: &str) -> (&str, Option<&str>) {
    let mut lines = title.lines();
    (lines.next().unwrap_or_default(), lines.next())
}

/// The last word of the bakery heading is set in italics.
pub fn bakery_title(title: &str) -> (&str, &str) {
    title.split_at(title.rfind(' ').map_or(0, |space| space + 1))
}

/// Keep the closing sentence of the first paragraph together where space allows.
/// Wrapping must never insert or remove any of the editor's text.
pub fn paragraphs(text: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
        .map(|(index, line)| {
            if index == 0
                && let Some(stop) = line.rfind(". ")
            {
                let (start, end) = line.split_at(stop + 2);
                return (start, Some(end));
            }
            (line, None)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_and_paragraphs_preserve_the_written_words() {
        assert_eq!(hero_title("Vítejte"), ("Vítejte", None));
        assert_eq!(hero_title("První\nDruhý"), ("První", Some("Druhý")));
        assert_eq!(bakery_title("Naše pečivo"), ("Naše ", "pečivo"));
        assert_eq!(bakery_title("Pekárna"), ("", "Pekárna"));
        assert_eq!(
            paragraphs("Chléb. Čerstvé pečivo.\n\nTřetí. Čtvrtá.").collect::<Vec<_>>(),
            vec![
                ("Chléb. ", Some("Čerstvé pečivo.")),
                ("Třetí. Čtvrtá.", None)
            ]
        );
        assert_eq!(section_text("Úvod", "  "), "Úvod");
        assert_eq!(section_text("Úvod", "Vlastní"), "Vlastní");
    }
}
