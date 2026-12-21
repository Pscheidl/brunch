ALTER TABLE site_settings
    ADD COLUMN hero_eyebrow text NOT NULL DEFAULT 'Z PEKÁRNY MYSTERIUM GAUDI'
        CHECK (char_length(hero_eyebrow) <= 80 AND hero_eyebrow !~ E'[[:cntrl:]\u0085\u2028\u2029]'),
    ADD COLUMN hero_title text NOT NULL DEFAULT E'Dobrá pauza.\nLepší den.'
        CHECK (char_length(hero_title) BETWEEN 1 AND 100
               AND split_part(hero_title, E'\n', 1) ~ '[^[:space:]]'
               AND (strpos(hero_title, E'\n') = 0 OR split_part(hero_title, E'\n', 2) ~ '[^[:space:]]')
               AND hero_title !~ E'\n.*\n'),
    ADD COLUMN hero_text text NOT NULL DEFAULT E'Jsme rodinná řemeslná pekárna. Naše pečivo má čisté složení, zakládáme si na kvalitě a pečeme bez jakýchkoliv pekařských směsí či aditiv. Mouku odebíráme přímo od mlynáře. Ke kynutí využíváme pouze to, co naše babičky a dědečci… čas.\nPoctivý základ svačin, doplněný čerstvými surovinami.'
        CHECK (char_length(hero_text) <= 1500 AND hero_text ~ '[^[:space:]]'),
    ADD COLUMN bakery_title text NOT NULL DEFAULT 'Pečivu dáváme čas.'
        CHECK (char_length(bakery_title) <= 100 AND bakery_title ~ '[^[:space:]]'
               AND bakery_title !~ E'[[:cntrl:]\u0085\u2028\u2029]'),
    ADD COLUMN bakery_text text NOT NULL DEFAULT ''
        CHECK (char_length(bakery_text) <= 1500),
    ADD CONSTRAINT homepage_text_line_breaks CHECK (
        replace(hero_title || hero_text || bakery_text, E'\n', '') !~ E'[[:cntrl:]\u0085\u2028\u2029]'
    );
