-- Sandbox and live provider IDs belong to separate namespaces.
ALTER TABLE payment_attempts
    DROP CONSTRAINT payment_attempts_session_id_key,
    ADD UNIQUE (environment, session_id);

ALTER TABLE payment_receipts ADD COLUMN environment TEXT;
UPDATE payment_receipts r SET environment = a.environment
FROM payment_attempts a WHERE a.order_id = r.order_id;
-- Derive the scope from the verified attempt, including inserts by an older
-- application container while the deployment rolls over.
CREATE FUNCTION set_payment_receipt_environment() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    SELECT environment INTO STRICT NEW.environment
    FROM payment_attempts WHERE order_id = NEW.order_id;
    RETURN NEW;
END;
$$;
CREATE TRIGGER payment_receipt_environment BEFORE INSERT ON payment_receipts
    FOR EACH ROW EXECUTE FUNCTION set_payment_receipt_environment();
ALTER TABLE payment_receipts
    ALTER COLUMN environment SET NOT NULL,
    DROP CONSTRAINT payment_receipts_transaction_id_key,
    DROP CONSTRAINT payment_receipts_session_id_key,
    ADD UNIQUE (environment, transaction_id),
    ADD UNIQUE (environment, session_id);
