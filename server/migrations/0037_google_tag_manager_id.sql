ALTER TABLE site_settings
    DROP CONSTRAINT site_settings_google_analytics_measurement_id_check,
    ADD CONSTRAINT site_settings_google_analytics_measurement_id_check
        CHECK (google_analytics_measurement_id = '' OR
               google_analytics_measurement_id COLLATE "C" ~ '^(G|GTM)-[A-Z0-9]{1,62}$');
