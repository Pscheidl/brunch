ALTER TABLE shop_settings
    ADD COLUMN card_on_delivery_enabled boolean NOT NULL DEFAULT true,
    ADD COLUMN cash_on_delivery_enabled boolean NOT NULL DEFAULT true;
