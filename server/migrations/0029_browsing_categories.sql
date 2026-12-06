-- Split the original broad catalog into the product groups used by the shop.
-- Only known legacy products in their original categories are reassigned.
-- Merchant-created categories and product content remain authoritative.
INSERT INTO categories(name)
VALUES ('Barčinky'), ('Sendvičové boxy'), ('Ovoce a zelenina'), ('Pečivo')
ON CONFLICT (name) DO NOTHING;

UPDATE products SET category = 'Barčinky'
WHERE category IN ('', 'Slané') AND name IN (
    'Barčinka se šunkou a sýrem',
    'Barčinka - paštika',
    'Barčinka - vajíčková pomazánka',
    'Barčinka - křenová pěna',
    'Barčinka - lososová'
);

UPDATE products SET category = 'Sendvičové boxy'
WHERE category IN ('', 'Slané') AND name IN (
    'Box 10 sendvičů - mix',
    'Box 5 sendvičů - žitný chléb',
    'Box 5 sendvičů - máslový toastový chléb'
);

UPDATE products SET category = 'Pečivo'
WHERE category = '' AND name IN (
    'Žitný chléb - poctivý od základu',
    'Máslový toastový chléb - poctivý od základu'
);

UPDATE products SET category = 'Ovoce a zelenina'
WHERE (category = 'Ovoce' AND name = 'Ovoce')
   OR (category = 'Zelenina' AND name = 'Zelenina & hummus');
