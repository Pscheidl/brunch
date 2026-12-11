ALTER TABLE orders
    DROP CONSTRAINT orders_payment_status_check,
    -- The unnamed cancellation check in 0002. orders_check enforces the total price.
    DROP CONSTRAINT orders_check1,
    DROP CONSTRAINT orders_online_fulfillment_requires_payment_check,
    DROP CONSTRAINT orders_expired_online_payment_check,
    ADD CONSTRAINT orders_payment_status_check
        CHECK (payment_status IN ('unpaid','paid','refunded')),
    ADD CONSTRAINT orders_cancelled_payment_check
        CHECK (status <> 'cancelled' OR payment_status IN ('unpaid','refunded')),
    ADD CONSTRAINT orders_online_fulfillment_requires_payment_check
        CHECK (payment_method <> 'card' OR payment_status IN ('paid','refunded')
               OR status IN ('awaiting_payment','cancelled','expired')),
    ADD CONSTRAINT orders_expired_online_payment_check
        CHECK (status <> 'expired' OR (payment_method = 'card' AND payment_status IN ('unpaid','refunded')));
