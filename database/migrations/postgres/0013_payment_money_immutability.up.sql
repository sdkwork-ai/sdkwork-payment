-- sdkwork:migration
-- id: 0013_payment_money_immutability
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Guard the captured-money identity of a payment once the row exists.
--   An UPDATE may move status, provider facts, callback payloads, and other
--   mutable metadata, but it must never rewrite `amount`, `currency_code`, or
--   the order/trade identity: doing so would let a settled or refunded payment
--   be repointed at another order or charged at a different magnitude. One
--   BEFORE UPDATE trigger per table (intent and attempt) rejects only those
--   columns with a check_violation SQLSTATE, so all normal lifecycle updates
--   keep working.
-- reversible: true
-- rollback: down-migration (drop both immutability triggers and functions)
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

-- Payment intent: amount, currency and owning order are immutable once the
-- row exists. `order_id` is the intent's order identity; the intent has no
-- provider trade number.
CREATE OR REPLACE FUNCTION commerce_payment_intent_money_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.amount IS DISTINCT FROM OLD.amount
       OR NEW.currency_code IS DISTINCT FROM OLD.currency_code
       OR NEW.order_id IS DISTINCT FROM OLD.order_id THEN
        RAISE EXCEPTION
            'commerce_payment_intent % is immutable for amount, currency_code, and order_id',
            OLD.id
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_commerce_payment_intent_money_immutable
    ON commerce_payment_intent;

CREATE TRIGGER trg_commerce_payment_intent_money_immutable
    BEFORE UPDATE ON commerce_payment_intent
    FOR EACH ROW
    EXECUTE FUNCTION commerce_payment_intent_money_immutable();

-- Payment attempt: amount, currency, owning order and the provider merchant
-- trade number are immutable once the row exists. Status, version,
-- provider_transaction_id, paid_at and callback_payload stay updatable.
CREATE OR REPLACE FUNCTION commerce_payment_attempt_money_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.amount IS DISTINCT FROM OLD.amount
       OR NEW.currency_code IS DISTINCT FROM OLD.currency_code
       OR NEW.order_id IS DISTINCT FROM OLD.order_id
       OR NEW.out_trade_no IS DISTINCT FROM OLD.out_trade_no THEN
        RAISE EXCEPTION
            'commerce_payment_attempt % is immutable for amount, currency_code, order_id, and out_trade_no',
            OLD.id
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_commerce_payment_attempt_money_immutable
    ON commerce_payment_attempt;

CREATE TRIGGER trg_commerce_payment_attempt_money_immutable
    BEFORE UPDATE ON commerce_payment_attempt
    FOR EACH ROW
    EXECUTE FUNCTION commerce_payment_attempt_money_immutable();

COMMIT;
