//! Static guard: payment money stays integer minor units end to end.
//!
//! The migration converted every payment money column from a `NUMERIC(18,2)`
//! major-unit decimal to an integer minor-unit `BIGINT`, and deleted the
//! decimal heuristics that guessed whether a stored value was major or minor
//! units. This test fails if either regression comes back:
//!
//! * a current-state DDL source (the baseline, or a post-conversion migration)
//!   declares a major-unit `NUMERIC(...,2)` money column;
//! * a removed helper name reappears in Rust source, reintroducing a 100x
//!   guessing path;
//! * a Rust source writes a money value through an explicit `NUMERIC` cast,
//!   which would silently accept a decimal again.

use std::path::{Path, PathBuf};

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// Lowercases and removes whitespace so `NUMERIC(18, 2)` and `numeric(18,2)`
/// compare equal.
fn compact(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Drops `--` line comments so prose that names the old type is not mistaken
/// for a declaration (the conversion migration documents it in its header).
fn without_sql_comments(sql: &str) -> String {
    sql.lines()
        .filter(|line| !line.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn sorted_files(directory: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut paths = std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("read {}: {error}", directory.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(suffix))
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
}

fn rust_sources(directory: &Path, sources: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("read {}: {error}", directory.display()))
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            // Never walk build output or linked dependency trees.
            if name != "target" && name != "node_modules" {
                rust_sources(&path, sources);
            }
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            sources.push(path);
        }
    }
}

/// Historical migrations are immutable lifecycle history: `0014` and `0015`
/// introduced the old columns. They are allowed to name the retired type;
/// everything from the conversion migration onward must not. (`.down.sql` files
/// are not scanned: the paired rollback necessarily restores the old type.)
const IMMUTABLE_MIGRATION_PREFIXES: [&str; 2] = ["0014_", "0015_"];

#[test]
fn current_schema_declares_money_as_bigint_minor_units() {
    let root = repository_root();
    let baseline_path = root.join("database/ddl/baseline/postgres/0001_payment_baseline.sql");
    let baseline = compact(&without_sql_comments(&read(&baseline_path)));
    assert!(
        !baseline.contains("numeric(18,2)"),
        "the payment baseline must not declare a major-unit NUMERIC(18,2) money column"
    );
    for constraint in [
        "ck_commerce_payment_intent_amount_non_negative",
        "ck_commerce_payment_attempt_amount_non_negative",
        "ck_commerce_refund_amount_non_negative",
        "ck_commerce_payment_route_rule_amount_min_non_negative",
        "ck_commerce_payment_route_rule_amount_max_non_negative",
        "ck_commerce_payment_reconciliation_run_difference_non_negative",
        "ck_commerce_payment_event_amount_non_negative",
        "ck_commerce_payment_reconciliation_mismatch_local_amount_non_negative",
        "ck_commerce_payment_reconciliation_mismatch_provider_amount_non_negative",
    ] {
        assert!(
            baseline.contains(constraint),
            "the payment baseline must guard {constraint} so a negative money amount cannot be stored"
        );
    }

    let migrations = root.join("database/migrations/postgres");
    for path in sorted_files(&migrations, ".up.sql") {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if IMMUTABLE_MIGRATION_PREFIXES
            .iter()
            .any(|prefix| file_name.starts_with(prefix))
        {
            continue;
        }
        let sql = compact(&without_sql_comments(&read(&path)));
        assert!(
            !sql.contains("numeric(18,2)"),
            "migration {file_name} reintroduces a major-unit NUMERIC(18,2) money column"
        );
    }
}

#[test]
fn removed_decimal_helpers_do_not_reappear() {
    let root = repository_root();
    let mut sources = Vec::new();
    rust_sources(&root.join("crates"), &mut sources);
    assert!(!sources.is_empty(), "expected Rust sources under crates/");

    // Identifiers that implemented the "guess major vs minor units" heuristic.
    // The test's own name and string literals are excluded by skipping this file.
    let removed_helpers = [
        "normalize_stored_money_amount",
        "normalize_stored_money_",
        "decimal_amount_minor_units",
        "minor_units_to_decimal_string",
        "is_money_amount",
    ];
    let this_file = "money_minor_unit_guard.rs";

    for path in sources {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if file_name == this_file {
            continue;
        }
        let source = read(&path);
        for helper in removed_helpers {
            assert!(
                !source.contains(helper),
                "{} reintroduces the removed decimal-money helper {helper}",
                path.display()
            );
        }
        // Money is bound as an integer; an explicit NUMERIC cast would accept a
        // major-unit decimal from a caller again.
        let compacted = compact(&source);
        assert!(
            !compacted.contains("::numeric") && !compacted.contains("asnumeric"),
            "{} still writes a money value through a NUMERIC cast",
            path.display()
        );
    }
}
