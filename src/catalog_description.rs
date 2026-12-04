#[derive(Debug, PartialEq)]
pub(crate) enum Line<'a> {
    Lead(&'a str),
    Body(&'a str),
    Fillings { label: &'a str, list: &'a str },
}

pub(crate) fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    let mut needs_lead = text.trim().contains('\n');
    text.split_inclusive('\n').map(move |line| {
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            return Line::Body(line);
        }
        let is_lead = std::mem::take(&mut needs_lead);
        if let Some(list) = trimmed.strip_prefix("Náplně:") {
            let label = &line[..line.len() - list.len()];
            Line::Fillings { label, list }
        } else if is_lead {
            Line::Lead(line)
        } else {
            Line::Body(line)
        }
    })
}

pub(crate) struct Filling<'a> {
    pub(crate) before: &'a str,
    pub(crate) name: &'a str,
    pub(crate) after: &'a str,
}

pub(crate) fn fillings(list: &str) -> impl Iterator<Item = Filling<'_>> {
    list.split_inclusive(',').map(|piece| {
        let trimmed = piece.trim_start();
        let name = trimmed.strip_suffix(',').unwrap_or(trimmed).trim_end();
        Filling {
            before: &piece[..piece.len() - trimmed.len()],
            name,
            after: &trimmed[name.len()..],
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_existing_lines_and_keeps_plain_paragraphs_together() {
        assert_eq!(
            lines("První věta. Druhá věta.\r\n\n").collect::<Vec<_>>(),
            [Line::Body("První věta. Druhá věta.\r\n"), Line::Body("\n")]
        );
        assert_eq!(
            lines("\n Úvod.\r\nDruhá věta.\n\n Náplně: šunka, čedar\r\nZávěr.").collect::<Vec<_>>(),
            [
                Line::Body("\n"),
                Line::Lead(" Úvod.\r\n"),
                Line::Body("Druhá věta.\n"),
                Line::Body("\n"),
                Line::Fillings {
                    label: " Náplně:",
                    list: " šunka, čedar\r\n"
                },
                Line::Body("Závěr.")
            ]
        );
    }

    #[test]
    fn groups_names_without_rewriting_punctuation_or_spacing() {
        let list = " sýr & šunka,\t  domácí pomazánka , ,rajče,<žervé>\r\n";
        let items: Vec<_> = fillings(list).collect();
        assert_eq!(
            items.iter().map(|item| item.name).collect::<Vec<_>>(),
            ["sýr & šunka", "domácí pomazánka", "", "rajče", "<žervé>"]
        );
        let text: String = items
            .iter()
            .flat_map(|item| [item.before, item.name, item.after])
            .collect();
        assert_eq!(text, list);
    }
}
