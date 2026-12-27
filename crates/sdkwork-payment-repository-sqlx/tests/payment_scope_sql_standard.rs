//! Source-level guard for the payment organization-scope SQL standard.
//!
//! These files were migrated off the nullable sentinel predicate
//! `((organization_id = $n) OR (organization_id = '0' AND $n IS NULL))` to a
//! concrete non-null scope bound from the verified runtime subject
//! (`PAYMENT_SCOPE_SPEC.md` §1/§5). A reintroduced `IS NULL` widening branch
//! would silently make one organization's request match another owner's rows,
//! so fail the regular test suite before it reaches production.

fn production_source(name: &str, source: &str) {
    for forbidden in ["organization_id = '0' AND $"] {
        assert!(
            !source.contains(forbidden),
            "{name} must not contain nullable organization sentinel predicate fragment `{forbidden}`"
        );
    }
}

#[test]
fn scoped_payment_repository_sql_has_no_nullable_organization_sentinel() {
    for (name, source) in [
        (
            "postgres_refund.rs",
            include_str!("../src/postgres_refund.rs"),
        ),
        (
            "postgres_refund_webhook_ingestion.rs",
            include_str!("../src/postgres_refund_webhook_ingestion.rs"),
        ),
        (
            "postgres_webhook_ingestion.rs",
            include_str!("../src/postgres_webhook_ingestion.rs"),
        ),
        ("webhook_replay.rs", include_str!("../src/webhook_replay.rs")),
        ("reconciliation.rs", include_str!("../src/reconciliation.rs")),
        ("payment_event.rs", include_str!("../src/payment_event.rs")),
        (
            "payment_attempt_context.rs",
            include_str!("../src/payment_attempt_context.rs"),
        ),
        ("order_reference.rs", include_str!("../src/order_reference.rs")),
        (
            "owner_order_provider_close.rs",
            include_str!("../src/owner_order_provider_close.rs"),
        ),
        (
            "owner_order_checkout.rs",
            include_str!("../src/owner_order_checkout.rs"),
        ),
        (
            "postgres_payment.rs",
            include_str!("../src/postgres_payment.rs"),
        ),
        (
            "postgres_payment_intent.rs",
            include_str!("../src/postgres_payment_intent.rs"),
        ),
        (
            "postgres_owner_order_payment.rs",
            include_str!("../src/postgres_owner_order_payment.rs"),
        ),
        ("checkout_scene_policy.rs", include_str!("../src/checkout_scene_policy.rs")),
        ("notify_domain.rs", include_str!("../src/notify_domain.rs")),
        ("payment_domain_setting.rs", include_str!("../src/payment_domain_setting.rs")),
    ] {
        production_source(name, source);
    }
}
