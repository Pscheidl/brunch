CREATE TABLE order_date_blocks (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    date date NOT NULL,
    created_by uuid NOT NULL REFERENCES users(id),
    created_at timestamptz NOT NULL DEFAULT now(),
    removed_by uuid REFERENCES users(id),
    removed_at timestamptz,
    CHECK ((removed_at IS NULL) = (removed_by IS NULL))
);
CREATE UNIQUE INDEX order_date_blocks_active ON order_date_blocks(date) WHERE removed_at IS NULL;
CREATE VIEW blocked_order_dates AS
    SELECT id, date FROM order_date_blocks WHERE removed_at IS NULL;

ALTER TABLE orders
    ADD COLUMN cancelled_for_block bigint REFERENCES order_date_blocks(id),
    DROP CONSTRAINT orders_cancelled_payment_check,
    ADD CONSTRAINT orders_block_requires_cancellation CHECK (
        cancelled_for_block IS NULL OR status = 'cancelled'
    ),
    ADD CONSTRAINT orders_cancelled_payment_check CHECK (
        status <> 'cancelled' OR payment_status IN ('unpaid','refunded') OR cancelled_for_block IS NOT NULL
    );
CREATE INDEX orders_cancelled_for_block ON orders(cancelled_for_block) WHERE cancelled_for_block IS NOT NULL;
