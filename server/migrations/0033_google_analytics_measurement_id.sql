ALTER TABLE site_settings
    ADD COLUMN google_analytics_measurement_id text NOT NULL DEFAULT ''
    CHECK (google_analytics_measurement_id = '' OR
           google_analytics_measurement_id COLLATE "C" ~ '^G-[A-Z0-9]{1,62}$');
