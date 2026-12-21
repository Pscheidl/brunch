ALTER TABLE products ADD COLUMN craft_note text NOT NULL DEFAULT ''
    CHECK (char_length(craft_note) <= 120 AND craft_note !~ E'[[:cntrl:]\u0085\u2028\u2029]');

-- PostgreSQL expands p.* when creating a view. Keep the existing columns in
-- their original order, including position, and append the new field.
CREATE OR REPLACE VIEW catalog_products AS
SELECT p.id, p.name, p.description, p.category, p.tag, p.weight, p.price_cents,
       p.ingredients, p.allergens, p.image, p.active, p.stock, p.version,
       p.created_at, p.updated_at, p.minimum_quantity, p.variants, p.banquet,
       p.images, ranked.ordinality - 1 AS position, p.craft_note
FROM products p
LEFT JOIN (
    SELECT entry.product_id, entry.ordinality
    FROM catalog_order o
    CROSS JOIN LATERAL unnest(o.product_ids) WITH ORDINALITY AS entry(product_id, ordinality)
    WHERE o.id = 1
) ranked ON ranked.product_id = p.id;
