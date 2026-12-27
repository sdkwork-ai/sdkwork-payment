//! Source guard for payment route configuration ownership boundaries.
//!
//! Admin channel/route-rule writes bind the caller's exact organization for
//! referenced provider accounts, methods, and channels; the read-only
//! tenant-global configuration fallback never authorizes a write reference.
//! The testable channel catalog must not fall through to tenant-global
//! configuration when an organization channel is present but inactive.

const ADMIN_ROUTER: &str =
    include_str!("../src/backend_payment_admin_router.rs");
const INTEGRATION_ROUTER: &str =
    include_str!("../src/backend_payment_integration_router.rs");

#[test]
fn admin_payment_channel_and_route_rule_writes_bind_exact_organization() {
    for forbidden in [
        "organization_id = CAST($3 AS TEXT) OR (organization_id = '0'",
        "OR (organization_id = '0' AND CAST($3 AS TEXT) <> '0')",
    ] {
        assert!(
            !ADMIN_ROUTER.contains(forbidden),
            "admin payment configuration writes must not authorize tenant-global references: {forbidden}"
        );
    }
    assert!(
        ADMIN_ROUTER
            .matches("organization_id = CAST($3 AS TEXT) AND deleted_at IS NULL")
            .count()
            >= 3,
        "provider account, method, and channel reference checks must bind exact organization"
    );
}

#[test]
fn testable_channel_catalog_blocks_inactive_organization_fallback() {
    assert!(
        !INTEGRATION_ROUTER.contains("AND cx.status = 'active'"),
        "configured inactive organization channels must block tenant-global fallback"
    );
}
