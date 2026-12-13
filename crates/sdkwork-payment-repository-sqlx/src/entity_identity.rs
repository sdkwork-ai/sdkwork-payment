//! Snowflake primary-key minting for payment-owned commerce tables.
//!
//! Entity ids are snowflake numeric strings (SUBJECT_ID_SPEC): the TEXT
//! `id` columns of `commerce_payment_admin_audit_log`,
//! `commerce_payment_event`, `commerce_payment_provider_credential` and
//! `commerce_payment_reconciliation_mismatch` previously minted random
//! UUIDs inside the repository. Payment intent/attempt ids are minted by
//! the service layer; this repository-local generator covers only rows
//! the repository creates on its own. Node id from
//! `SDKWORK_PAYMENT_SNOWFLAKE_NODE_ID` (0..=1023), distinct per process
//! when replicas share one database. Bearer tokens, cashier secrets and
//! cipher nonces keep their random generators — they are not entity ids.

use std::sync::OnceLock;

use sdkwork_database_id::SnowflakeIdGenerator;

const NODE_ID_ENV: &str = "SDKWORK_PAYMENT_SNOWFLAKE_NODE_ID";
const DEFAULT_NODE_ID: u16 = 14;

pub(crate) fn next_snowflake_id() -> String {
    static GENERATOR: OnceLock<SnowflakeIdGenerator> = OnceLock::new();
    let generator = GENERATOR.get_or_init(|| {
        let node_id = std::env::var(NODE_ID_ENV)
            .ok()
            .and_then(|value| value.trim().parse::<u16>().ok())
            .filter(|node_id| *node_id <= 1023)
            .unwrap_or(DEFAULT_NODE_ID);
        SnowflakeIdGenerator::new(node_id)
            .expect("payment snowflake node id must be valid (0..=1023)")
    });
    loop {
        match generator.generate() {
            Ok(id) if id > 0 => return id.to_string(),
            Ok(_) => continue,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(1)),
        }
    }
}
