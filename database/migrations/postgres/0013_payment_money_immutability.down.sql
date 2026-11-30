BEGIN;

DROP TRIGGER IF EXISTS trg_commerce_payment_intent_money_immutable
    ON commerce_payment_intent;
DROP TRIGGER IF EXISTS trg_commerce_payment_attempt_money_immutable
    ON commerce_payment_attempt;

DROP FUNCTION IF EXISTS commerce_payment_intent_money_immutable();
DROP FUNCTION IF EXISTS commerce_payment_attempt_money_immutable();

COMMIT;
