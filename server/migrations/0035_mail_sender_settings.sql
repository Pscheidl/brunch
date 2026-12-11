CREATE TABLE mail_sender_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    email TEXT NOT NULL CHECK (length(email) BETWEEN 3 AND 254 AND email !~ '[[:cntrl:]]'),
    name TEXT NOT NULL DEFAULT '' CHECK (length(name) <= 120 AND name !~ '[[:cntrl:]]')
);
