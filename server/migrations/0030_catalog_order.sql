-- Install the triggers against the same set of products used for the initial order.
LOCK TABLE products IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE catalog_order (
    id integer PRIMARY KEY CHECK (id = 1),
    product_ids bigint[] NOT NULL
);
INSERT INTO catalog_order(id, product_ids)
VALUES (1, ARRAY(SELECT id FROM products WHERE active ORDER BY id));

CREATE FUNCTION maintain_catalog_order() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'TRUNCATE' THEN
        UPDATE catalog_order SET product_ids = '{}' WHERE id = 1;
    ELSIF TG_OP = 'UPDATE' AND NEW.active = OLD.active THEN
        RETURN NULL;
    ELSIF TG_OP <> 'DELETE' AND NEW.active THEN
        UPDATE catalog_order SET product_ids = array_append(product_ids, NEW.id) WHERE id = 1;
    ELSIF TG_OP <> 'INSERT' AND OLD.active THEN
        UPDATE catalog_order SET product_ids = array_remove(product_ids, OLD.id) WHERE id = 1;
    END IF;
    RETURN NULL;
END;
$$;
CREATE TRIGGER catalog_membership AFTER INSERT OR UPDATE OF active OR DELETE ON products
    FOR EACH ROW EXECUTE FUNCTION maintain_catalog_order();
CREATE TRIGGER clear_catalog_order AFTER TRUNCATE ON products
    FOR EACH STATEMENT EXECUTE FUNCTION maintain_catalog_order();

CREATE VIEW catalog_products AS
SELECT p.*, ranked.ordinality - 1 AS position
FROM products p
LEFT JOIN (
    SELECT entry.product_id, entry.ordinality
    FROM catalog_order o
    CROSS JOIN LATERAL unnest(o.product_ids) WITH ORDINALITY AS entry(product_id, ordinality)
    WHERE o.id = 1
) ranked ON ranked.product_id = p.id;
