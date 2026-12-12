ALTER TABLE shop_settings
    ADD COLUMN order_lead_days integer NOT NULL DEFAULT 1
        CHECK (order_lead_days BETWEEN 1 AND 365),
    ADD COLUMN order_cutoff_time text NOT NULL DEFAULT '20:00'
        CHECK (order_cutoff_time ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$');
