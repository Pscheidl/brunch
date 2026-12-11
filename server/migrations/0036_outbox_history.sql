CREATE INDEX outbox_history ON outbox (created_at DESC, id DESC);
