ALTER TABLE products ADD COLUMN images text[] NOT NULL DEFAULT '{}';

UPDATE products SET images = ARRAY[image] WHERE image <> '';

-- A write from a single-photo client replaces just the cover. The remaining
-- photos keep their order, including when removing the cover promotes the next.
CREATE FUNCTION sync_product_cover() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF cardinality(NEW.images) = 0 AND NEW.image <> '' THEN
            NEW.images := ARRAY[NEW.image];
        END IF;
    ELSIF NEW.images = OLD.images AND NEW.image <> OLD.image THEN
        NEW.images := array_remove(OLD.images[2:], NEW.image);
        IF NEW.image <> '' THEN
            NEW.images := array_prepend(NEW.image, NEW.images);
        END IF;
    END IF;
    NEW.image := COALESCE(NEW.images[1], '');
    RETURN NEW;
END;
$$;

CREATE TRIGGER product_cover BEFORE INSERT OR UPDATE OF image, images ON products
FOR EACH ROW EXECUTE FUNCTION sync_product_cover();
