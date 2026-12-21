//! Stablecoin asset catalogue and base-unit amount helpers.
//!
//! On-chain token amounts exceed `i64` at 18 decimals (and even 6-decimal
//! tokens can exceed it), so stablecoin amounts cross the payment boundary as
//! decimal strings of token base units. These helpers convert between the
//! user-facing decimal amount and the base-unit string without floating point
//! or integer overflow, rejecting excess precision instead of silently
//! rounding.
//!
//! The catalogue carries launch defaults only (contracts, decimals, default
//! confirmation thresholds). The runtime asset registry
//! (`commerce_payment_asset`) is the authority for what is enabled and for the
//! configured confirmations; values here seed it and drive tests.

/// A supported stablecoin asset on one chain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StablecoinAsset {
    /// Stable identifier used by payment methods and metadata, e.g. `usdt_trc20`.
    pub asset_id: &'static str,
    /// Token symbol, e.g. `USDT`.
    pub symbol: &'static str,
    /// Chain key, e.g. `tron`, `ethereum`, `solana`.
    pub chain: &'static str,
    /// Token standard, e.g. `TRC-20`, `ERC-20`, `SPL`, `BEP-20`.
    pub network: &'static str,
    /// Token contract address (EVM / TRON) or mint address (Solana).
    pub contract: &'static str,
    /// Token decimals. USDT on BNB Chain is 18, USDT/USDC on most chains are 6.
    pub decimals: u8,
    /// Default confirmation threshold used when seeding the asset registry.
    pub confirmations: u32,
    /// Adapter product key, e.g. `onchain_usdt_trc20`.
    pub product_key: &'static str,
}

/// Launch catalogue of stablecoin assets. Confirmation thresholds are
/// conservative defaults and are configurable per asset in the registry.
pub fn stablecoin_asset_catalog() -> &'static [StablecoinAsset] {
    &STABLECOIN_ASSETS
}

static STABLECOIN_ASSETS: [StablecoinAsset; 8] = [
    StablecoinAsset {
        asset_id: "usdt_trc20",
        symbol: "USDT",
        chain: "tron",
        network: "TRC-20",
        contract: "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t",
        decimals: 6,
        confirmations: 19,
        product_key: "onchain_usdt_trc20",
    },
    StablecoinAsset {
        asset_id: "usdt_erc20",
        symbol: "USDT",
        chain: "ethereum",
        network: "ERC-20",
        contract: "0xdAC17F958D2ee523a2206206994597C13D831ec7",
        decimals: 6,
        confirmations: 12,
        product_key: "onchain_usdt_erc20",
    },
    StablecoinAsset {
        asset_id: "usdt_bep20",
        symbol: "USDT",
        chain: "bnb_chain",
        network: "BEP-20",
        contract: "0x55d398326f99059fF775485246999027B3197955",
        decimals: 18,
        confirmations: 15,
        product_key: "onchain_usdt_bep20",
    },
    StablecoinAsset {
        asset_id: "usdc_erc20",
        symbol: "USDC",
        chain: "ethereum",
        network: "ERC-20",
        contract: "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
        decimals: 6,
        confirmations: 12,
        product_key: "onchain_usdc_erc20",
    },
    StablecoinAsset {
        asset_id: "usdc_polygon",
        symbol: "USDC",
        chain: "polygon",
        network: "ERC-20",
        contract: "0x3c499c542cEF5E3811e1192ce70d8cC03d5c3359",
        decimals: 6,
        confirmations: 64,
        product_key: "onchain_usdc_polygon",
    },
    StablecoinAsset {
        asset_id: "usdc_base",
        symbol: "USDC",
        chain: "base",
        network: "ERC-20",
        contract: "0x833589fCD6eDb6E08f4c7C32D4f71b54bda02913",
        decimals: 6,
        confirmations: 12,
        product_key: "onchain_usdc_base",
    },
    StablecoinAsset {
        asset_id: "usdc_arbitrum",
        symbol: "USDC",
        chain: "arbitrum",
        network: "ERC-20",
        contract: "0xaf88d065e77c8cC2239327C5EDb3A432268e5831",
        decimals: 6,
        confirmations: 12,
        product_key: "onchain_usdc_arbitrum",
    },
    StablecoinAsset {
        asset_id: "usdc_solana",
        symbol: "USDC",
        chain: "solana",
        network: "SPL",
        contract: "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
        decimals: 6,
        confirmations: 32,
        product_key: "onchain_usdc_solana",
    },
];

/// Address / derivation family a stablecoin chain belongs to. EVM chains share
/// the `0x` address and checksum rules; TRON uses Base58Check addresses; Solana
/// uses ed25519 base58 public keys (plus associated token accounts).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StablecoinChainFamily {
    Evm,
    Tron,
    Solana,
}

impl StablecoinAsset {
    /// Checkout payment-method key (`commerce_payment_method.method_key`), e.g.
    /// `stablecoin_usdt_trc20`.
    #[must_use]
    pub fn payment_method_key(&self) -> String {
        format!("stablecoin_{}", self.asset_id)
    }

    /// Address / derivation family of the asset's chain.
    #[must_use]
    pub fn chain_family(&self) -> StablecoinChainFamily {
        match self.chain {
            "tron" => StablecoinChainFamily::Tron,
            "solana" => StablecoinChainFamily::Solana,
            _ => StablecoinChainFamily::Evm,
        }
    }
}

/// Looks up a catalogue asset by its stable `asset_id` (case-insensitive,
/// surrounding whitespace ignored).
pub fn stablecoin_asset(asset_id: &str) -> Option<&'static StablecoinAsset> {
    let normalized = asset_id.trim().to_ascii_lowercase();
    STABLECOIN_ASSETS
        .iter()
        .find(|asset| asset.asset_id == normalized)
}

/// Resolves a catalogue asset from a checkout payment-method key
/// (`stablecoin_usdt_trc20`), an adapter product key (`onchain_usdt_trc20`),
/// or a bare `asset_id`.
pub fn stablecoin_asset_for_payment_method(method_key: &str) -> Option<&'static StablecoinAsset> {
    let normalized = method_key.trim().to_ascii_lowercase();
    let asset_id = normalized
        .strip_prefix("stablecoin_")
        .or_else(|| normalized.strip_prefix("onchain_"))
        .unwrap_or(normalized.as_str());
    stablecoin_asset(asset_id)
}

/// Catalogue assets available on `chain` (case-insensitive).
pub fn stablecoin_assets_for_chain(chain: &str) -> Vec<&'static StablecoinAsset> {
    let normalized = chain.trim().to_ascii_lowercase();
    STABLECOIN_ASSETS
        .iter()
        .filter(|asset| asset.chain == normalized)
        .collect()
}

/// Resolves the catalogue asset for an on-chain token contract (EVM/TRON) or
/// mint address (Solana) observed on `chain`. Contract comparison is
/// case-insensitive; the chain must match so the same EVM address on another
/// chain never resolves to a different asset.
pub fn stablecoin_asset_for_contract(
    chain: &str,
    contract: &str,
) -> Option<&'static StablecoinAsset> {
    let chain = chain.trim().to_ascii_lowercase();
    let contract = contract.trim();
    if contract.is_empty() {
        return None;
    }
    STABLECOIN_ASSETS
        .iter()
        .find(|asset| asset.chain == chain && asset.contract.eq_ignore_ascii_case(contract))
}

/// Stable ids of every catalogue asset, in catalogue order (for seeds / admin
/// enumeration).
pub fn stablecoin_asset_ids() -> Vec<&'static str> {
    STABLECOIN_ASSETS.iter().map(|asset| asset.asset_id).collect()
}

/// Checkout payment-method key for a catalogue asset id, e.g.
/// `usdt_trc20` → `Some("stablecoin_usdt_trc20")`; unknown ids return `None`.
pub fn stablecoin_payment_method_key(asset_id: &str) -> Option<String> {
    stablecoin_asset(asset_id).map(StablecoinAsset::payment_method_key)
}

/// All catalogue assets of one token symbol (case-insensitive), e.g. `USDT` →
/// `usdt_trc20`, `usdt_erc20`, `usdt_bep20` — the chains a cashier can offer
/// for that stablecoin.
pub fn stablecoin_assets_for_symbol(symbol: &str) -> Vec<&'static StablecoinAsset> {
    let normalized = symbol.trim().to_ascii_lowercase();
    STABLECOIN_ASSETS
        .iter()
        .filter(|asset| asset.symbol.to_ascii_lowercase() == normalized)
        .collect()
}

/// Looks up a catalogue asset by chain and token symbol (both
/// case-insensitive), e.g. `("tron", "usdt")`.
pub fn stablecoin_asset_for_chain_symbol(
    chain: &str,
    symbol: &str,
) -> Option<&'static StablecoinAsset> {
    let chain = chain.trim().to_ascii_lowercase();
    let symbol = symbol.trim().to_ascii_lowercase();
    STABLECOIN_ASSETS
        .iter()
        .find(|asset| asset.chain == chain && asset.symbol.to_ascii_lowercase() == symbol)
}

/// Parses a user-facing decimal amount for the catalogue asset `asset_id`
/// using that asset's decimals (e.g. `("usdt_bep20", "1.5")` →
/// `"1500000000000000000"`). Unknown assets are an error so a caller can never
/// guess decimals for an unregistered token.
pub fn parse_stablecoin_asset_amount(
    asset_id: &str,
    decimal_amount: &str,
) -> Result<String, String> {
    let asset = stablecoin_asset(asset_id)
        .ok_or_else(|| format!("unknown stablecoin asset: {}", asset_id.trim()))?;
    parse_stablecoin_base_units(decimal_amount, asset.decimals)
}

/// Parses a user-facing decimal token amount (e.g. `"12.5"`, `"0.000001"`)
/// into a base-unit decimal string (e.g. `"12500000"`) for `decimals`.
///
/// Rejects empty input, signs, exponents, separators, and more fractional
/// digits than `decimals` — excess precision is an error, never silently
/// rounded.
pub fn parse_stablecoin_base_units(decimal_amount: &str, decimals: u8) -> Result<String, String> {
    let trimmed = decimal_amount.trim();
    if trimmed.is_empty() {
        return Err("stablecoin amount is empty".to_owned());
    }
    let mut parts = trimmed.split('.');
    let integer_part = parts.next().unwrap_or_default();
    let fractional_part = parts.next();
    if parts.next().is_some() {
        return Err(format!("stablecoin amount has more than one decimal point: {trimmed}"));
    }
    if integer_part.is_empty() || !integer_part.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("stablecoin amount has an invalid integer part: {trimmed}"));
    }
    let fraction = match fractional_part {
        Some(value) => {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(format!("stablecoin amount has an invalid fractional part: {trimmed}"));
            }
            value
        }
        None => "",
    };
    if fraction.len() > usize::from(decimals) {
        return Err(format!(
            "stablecoin amount {trimmed} has more than {decimals} decimal places"
        ));
    }
    let integer_part = integer_part.trim_start_matches('0');
    let integer_part = if integer_part.is_empty() { "0" } else { integer_part };
    let mut combined = String::with_capacity(integer_part.len() + usize::from(decimals));
    combined.push_str(integer_part);
    combined.push_str(fraction);
    for _ in fraction.len()..usize::from(decimals) {
        combined.push('0');
    }
    let stripped = combined.trim_start_matches('0');
    Ok(if stripped.is_empty() { "0".to_owned() } else { stripped.to_owned() })
}

/// Formats a base-unit decimal string (e.g. `"12500000"`) back into a
/// user-facing decimal amount (e.g. `"12.5"`), trimming trailing zeros.
pub fn format_stablecoin_base_units(base_units: &str, decimals: u8) -> Result<String, String> {
    let trimmed = base_units.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid stablecoin base-unit amount: {base_units}"));
    }
    let digits = trimmed.trim_start_matches('0');
    if digits.is_empty() {
        return Ok("0".to_owned());
    }
    let decimals = usize::from(decimals);
    if digits.len() <= decimals {
        let mut fractional = "0".repeat(decimals - digits.len());
        fractional.push_str(digits);
        let fractional = fractional.trim_end_matches('0');
        return Ok(if fractional.is_empty() {
            "0".to_owned()
        } else {
            format!("0.{fractional}")
        });
    }
    let split = digits.len() - decimals;
    let (integer_part, fractional_part) = digits.split_at(split);
    let fractional_part = fractional_part.trim_end_matches('0');
    if fractional_part.is_empty() {
        Ok(integer_part.to_owned())
    } else {
        Ok(format!("{integer_part}.{fractional_part}"))
    }
}

/// Numeric comparison of two base-unit decimal strings without converting to a
/// machine integer (18-decimal token amounts can exceed `i64`/`u128`).
pub fn compare_stablecoin_base_units(
    left: &str,
    right: &str,
) -> Result<std::cmp::Ordering, String> {
    fn normalized(value: &str) -> Result<&str, String> {
        let trimmed = value.trim();
        if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("invalid stablecoin base-unit amount: {value}"));
        }
        Ok(trimmed.trim_start_matches('0'))
    }
    let left = normalized(left)?;
    let right = normalized(right)?;
    Ok(match left.len().cmp(&right.len()) {
        std::cmp::Ordering::Equal => left.cmp(right),
        other => other,
    })
}

/// Classification of an observed stablecoin deposit against the expected
/// amount. Tolerance policy (accepting a small under/overpayment) is applied
/// by the caller; this is the raw numeric relationship only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StablecoinDepositMatch {
    Exact,
    Underpaid,
    Overpaid,
}

/// Classifies an observed base-unit deposit amount against the expected one.
pub fn classify_stablecoin_deposit(
    expected_base_units: &str,
    observed_base_units: &str,
) -> Result<StablecoinDepositMatch, String> {
    match compare_stablecoin_base_units(expected_base_units, observed_base_units)? {
        std::cmp::Ordering::Equal => Ok(StablecoinDepositMatch::Exact),
        // expected < observed → the deposit is larger than required.
        std::cmp::Ordering::Less => Ok(StablecoinDepositMatch::Overpaid),
        // expected > observed → the deposit is short.
        std::cmp::Ordering::Greater => Ok(StablecoinDepositMatch::Underpaid),
    }
}

/// Confirmation progress of an observed stablecoin deposit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StablecoinConfirmationState {
    /// Observed in a block but no confirmation yet (or mempool).
    Seen,
    /// Some confirmations accumulated but below the required threshold.
    Confirming,
    /// At or above the asset's required confirmation threshold.
    Confirmed,
}

/// Advances an observation's confirmation state: `confirmations` is the
/// current depth, `required` the asset's configured threshold (0 means
/// immediately confirmed).
pub fn stablecoin_confirmation_state(
    confirmations: u32,
    required: u32,
) -> StablecoinConfirmationState {
    if required == 0 || confirmations >= required {
        StablecoinConfirmationState::Confirmed
    } else if confirmations == 0 {
        StablecoinConfirmationState::Seen
    } else {
        StablecoinConfirmationState::Confirming
    }
}

/// Persistence status for `commerce_payment_chain_observation.status` /
/// `commerce_payment_chain_intent.status` while a deposit is progressing.
#[must_use]
pub fn stablecoin_observation_status(state: StablecoinConfirmationState) -> &'static str {
    match state {
        StablecoinConfirmationState::Seen => "seen",
        StablecoinConfirmationState::Confirming => "confirming",
        StablecoinConfirmationState::Confirmed => "confirmed",
    }
}

/// True when an observed on-chain transfer belongs to a chain intent: the
/// chain and asset ids match and the transfer's `to` address equals the
/// intent's deposit address. Chain and asset ids are compared
/// case-insensitively; addresses are compared case-insensitively too (EVM
/// hex addresses may differ in checksum casing; callers normalize TRON /
/// Solana Base58 values from the registry). An empty expected address never
/// matches.
#[must_use]
pub fn stablecoin_observation_matches_intent(
    observed_chain: &str,
    observed_asset_id: &str,
    observed_to_address: &str,
    expected_chain: &str,
    expected_asset_id: &str,
    expected_deposit_address: &str,
) -> bool {
    let expected_deposit_address = expected_deposit_address.trim();
    !expected_deposit_address.is_empty()
        && observed_chain.trim().eq_ignore_ascii_case(expected_chain.trim())
        && observed_asset_id
            .trim()
            .eq_ignore_ascii_case(expected_asset_id.trim())
        && observed_to_address
            .trim()
            .eq_ignore_ascii_case(expected_deposit_address)
}

/// Confirmation depth of a deposit observed in `observed_block` at
/// `latest_block`: the observed block itself counts as 1. Returns `None` when
/// the observed block is not yet on the current canonical chain height
/// (reorg / stale indexer view) so callers never invent confirmations.
#[must_use]
pub fn stablecoin_confirmation_depth(observed_block: u64, latest_block: u64) -> Option<u32> {
    if latest_block < observed_block {
        return None;
    }
    u32::try_from(latest_block - observed_block + 1).ok()
}

/// Watcher decision for an observation at `observed_block` when the chain is
/// at `latest_block`: confirmation depth → confirmation state for the asset's
/// `required` threshold. `None` when the latest height is behind the observed
/// block (reorg / stale indexer view).
#[must_use]
pub fn stablecoin_depth_progress(
    observed_block: u64,
    latest_block: u64,
    required: u32,
) -> Option<StablecoinConfirmationState> {
    stablecoin_confirmation_depth(observed_block, latest_block)
        .map(|depth| stablecoin_confirmation_state(depth, required))
}

/// Whether an observation's recorded block hash still matches the canonical
/// block at the same height. A mismatch (or a missing hash on either side)
/// means the block was reorganised out or cannot be proven canonical, so the
/// watcher must not advance the observation's confirmations.
#[must_use]
pub fn stablecoin_block_is_canonical(
    recorded_block_hash: Option<&str>,
    canonical_block_hash: Option<&str>,
) -> bool {
    match (recorded_block_hash, canonical_block_hash) {
        (Some(recorded), Some(canonical)) => {
            let recorded = recorded.trim();
            let canonical = canonical.trim();
            !recorded.is_empty() && recorded.eq_ignore_ascii_case(canonical)
        }
        _ => false,
    }
}

/// Rank of the forward confirmation statuses (seen < confirming < confirmed).
/// `reverted` / `ignored` and unknown values return `None`: they are terminal
/// and never advance again.
#[must_use]
pub fn stablecoin_observation_status_rank(status: &str) -> Option<u8> {
    match status.trim().to_ascii_lowercase().as_str() {
        "seen" => Some(0),
        "confirming" => Some(1),
        "confirmed" => Some(2),
        _ => None,
    }
}

/// True when an observation currently in `current_status` should advance to
/// `target_status`: the target is a strictly higher forward status. Replays,
/// downgrades, reverted/ignored observations and unknown statuses return false.
#[must_use]
pub fn stablecoin_observation_should_advance(current_status: &str, target_status: &str) -> bool {
    match (
        stablecoin_observation_status_rank(current_status),
        stablecoin_observation_status_rank(target_status),
    ) {
        (Some(current), Some(target)) => target > current,
        _ => false,
    }
}

/// Whether a matched stablecoin deposit can settle the intent automatically:
/// the amount must be exact or overpaid (underpaid goes to tolerance/review)
/// and the confirmation state must be `Confirmed`.
#[must_use]
pub fn stablecoin_deposit_settleable(
    amount_match: StablecoinDepositMatch,
    confirmations: StablecoinConfirmationState,
) -> bool {
    amount_match != StablecoinDepositMatch::Underpaid
        && confirmations == StablecoinConfirmationState::Confirmed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_assets_are_unique_and_have_sane_decimals() {
        let catalog = stablecoin_asset_catalog();
        assert!(catalog.len() >= 6);
        assert_eq!(stablecoin_asset_ids(), vec![
            "usdt_trc20",
            "usdt_erc20",
            "usdt_bep20",
            "usdc_erc20",
            "usdc_polygon",
            "usdc_base",
            "usdc_arbitrum",
            "usdc_solana",
        ]);
        assert_eq!(stablecoin_asset_ids().len(), catalog.len());
        for (index, asset) in catalog.iter().enumerate() {
            assert!(
                !asset.asset_id.is_empty()
                    && !asset.symbol.is_empty()
                    && !asset.chain.is_empty()
                    && !asset.network.is_empty()
                    && !asset.contract.is_empty()
                    && !asset.product_key.is_empty(),
                "asset fields must be populated: {asset:?}"
            );
            assert!(
                matches!(asset.decimals, 6 | 18),
                "unexpected stablecoin decimals: {asset:?}"
            );
            assert!(asset.confirmations > 0);
            for other in catalog.iter().skip(index + 1) {
                assert_ne!(asset.asset_id, other.asset_id, "duplicate asset_id");
            }
        }
        assert_eq!(stablecoin_asset(" USDT_TRC20 ").map(|a| a.symbol), Some("USDT"));
        assert_eq!(stablecoin_asset("missing"), None);
        assert_eq!(stablecoin_assets_for_chain("ethereum").len(), 2);
        assert!(stablecoin_assets_for_chain("tron").iter().any(|a| a.asset_id == "usdt_trc20"));
    }

    #[test]
    fn six_decimal_amounts_parse_and_format_without_float() {
        assert_eq!(parse_stablecoin_base_units("12.5", 6).unwrap(), "12500000");
        assert_eq!(parse_stablecoin_base_units("0.000001", 6).unwrap(), "1");
        assert_eq!(parse_stablecoin_base_units("1", 6).unwrap(), "1000000");
        assert_eq!(parse_stablecoin_base_units("0001.50", 6).unwrap(), "1500000");
        assert_eq!(parse_stablecoin_base_units("0", 6).unwrap(), "0");
        assert_eq!(parse_stablecoin_base_units("0.0", 6).unwrap(), "0");

        assert_eq!(format_stablecoin_base_units("12500000", 6).unwrap(), "12.5");
        assert_eq!(format_stablecoin_base_units("1", 6).unwrap(), "0.000001");
        assert_eq!(format_stablecoin_base_units("1000000", 6).unwrap(), "1");
        assert_eq!(format_stablecoin_base_units("0", 6).unwrap(), "0");
        assert_eq!(format_stablecoin_base_units("000", 6).unwrap(), "0");
    }

    #[test]
    fn eighteen_decimal_amounts_never_overflow_i64() {
        // 1e18 base units exceeds i64::MAX (9.22e18); a 1000-token amount is
        // 1e21 base units — must stay a decimal string end to end.
        let base = parse_stablecoin_base_units("1000", 18).unwrap();
        assert_eq!(base, "1000000000000000000000");
        assert!(base.len() > 19);
        assert_eq!(format_stablecoin_base_units(&base, 18).unwrap(), "1000");
        assert_eq!(
            parse_stablecoin_base_units("0.000000000000000001", 18).unwrap(),
            "1"
        );
        assert_eq!(
            format_stablecoin_base_units("1", 18).unwrap(),
            "0.000000000000000001"
        );
    }

    #[test]
    fn excess_precision_and_malformed_amounts_are_rejected() {
        assert!(parse_stablecoin_base_units("1.0000001", 6).is_err());
        assert!(parse_stablecoin_base_units("1.", 6).is_err());
        assert!(parse_stablecoin_base_units(".5", 6).is_err());
        assert!(parse_stablecoin_base_units("1.2.3", 6).is_err());
        assert!(parse_stablecoin_base_units("-1", 6).is_err());
        assert!(parse_stablecoin_base_units("+1", 6).is_err());
        assert!(parse_stablecoin_base_units("1e6", 6).is_err());
        assert!(parse_stablecoin_base_units("1,000", 6).is_err());
        assert!(parse_stablecoin_base_units("", 6).is_err());
        assert!(parse_stablecoin_base_units("abc", 6).is_err());
        assert!(format_stablecoin_base_units("12.5", 6).is_err());
        assert!(format_stablecoin_base_units("-1", 6).is_err());
        assert!(format_stablecoin_base_units("", 6).is_err());
    }

    #[test]
    fn payment_method_keys_map_to_catalogue_assets() {
        assert_eq!(
            stablecoin_asset("usdt_trc20").unwrap().payment_method_key(),
            "stablecoin_usdt_trc20"
        );
        assert_eq!(
            stablecoin_payment_method_key(" USDC_SOLANA ").as_deref(),
            Some("stablecoin_usdc_solana")
        );
        assert_eq!(stablecoin_payment_method_key("unknown"), None);
        for asset in stablecoin_asset_catalog() {
            let method = asset.payment_method_key();
            assert!(method.starts_with("stablecoin_"));
            let by_method = stablecoin_asset_for_payment_method(&method).expect("method key");
            assert_eq!(by_method.asset_id, asset.asset_id);
            let by_product = stablecoin_asset_for_payment_method(asset.product_key).expect("product key");
            assert_eq!(by_product.asset_id, asset.asset_id);
            let by_id = stablecoin_asset_for_payment_method(asset.asset_id).expect("asset id");
            assert_eq!(by_id.asset_id, asset.asset_id);
        }
        assert_eq!(
            stablecoin_asset_for_payment_method(" STABLECOIN_USDC_SOLANA ").map(|a| a.asset_id),
            Some("usdc_solana")
        );
        assert!(stablecoin_asset_for_payment_method("stablecoin_unknown").is_none());
        assert!(stablecoin_asset_for_payment_method("stripe_card").is_none());
    }

    #[test]
    fn chain_symbol_lookup_and_asset_amount_parsing_use_the_asset_decimals() {
        assert_eq!(
            stablecoin_asset_for_chain_symbol(" TRON ", " usdt ").map(|a| a.asset_id),
            Some("usdt_trc20")
        );
        assert_eq!(
            stablecoin_asset_for_chain_symbol("ethereum", "usdc").map(|a| a.asset_id),
            Some("usdc_erc20")
        );
        assert!(stablecoin_asset_for_chain_symbol("ethereum", "usdt").is_some());
        assert!(stablecoin_asset_for_chain_symbol("tron", "usdc").is_none());
        assert!(stablecoin_asset_for_chain_symbol("solana", "usdt").is_none());

        // Same decimal amount, different asset decimals: BEP-20 is 18, TRC-20 is 6.
        assert_eq!(
            parse_stablecoin_asset_amount("usdt_bep20", "1.5").unwrap(),
            "1500000000000000000"
        );
        assert_eq!(
            parse_stablecoin_asset_amount("usdt_trc20", "1.5").unwrap(),
            "1500000"
        );
        // Excess precision for the asset's decimals is rejected.
        assert!(parse_stablecoin_asset_amount("usdt_trc20", "1.0000001").is_err());
        // Unknown asset must not guess decimals.
        assert!(parse_stablecoin_asset_amount("doge_erc20", "1").is_err());
    }

    #[test]
    fn chain_families_follow_the_chain() {
        assert_eq!(
            stablecoin_asset("usdt_trc20").unwrap().chain_family(),
            StablecoinChainFamily::Tron
        );
        assert_eq!(
            stablecoin_asset("usdc_solana").unwrap().chain_family(),
            StablecoinChainFamily::Solana
        );
        for asset_id in [
            "usdt_erc20",
            "usdt_bep20",
            "usdc_erc20",
            "usdc_polygon",
            "usdc_base",
            "usdc_arbitrum",
        ] {
            assert_eq!(
                stablecoin_asset(asset_id).unwrap().chain_family(),
                StablecoinChainFamily::Evm,
                "{asset_id}"
            );
        }
    }

    #[test]
    fn contract_lookup_matches_chain_and_token_contract() {
        assert_eq!(
            stablecoin_asset_for_contract("ethereum", "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48")
                .map(|a| a.asset_id),
            Some("usdc_erc20")
        );
        assert_eq!(
            stablecoin_asset_for_contract("TRON", "tr7nhqjekqxgtci8q8zy4pl8otszgjlj6t")
                .map(|a| a.asset_id),
            Some("usdt_trc20")
        );
        assert_eq!(
            stablecoin_asset_for_contract("solana", "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v")
                .map(|a| a.asset_id),
            Some("usdc_solana")
        );
        // Same contract on the wrong chain must not resolve.
        assert!(stablecoin_asset_for_contract(
            "polygon",
            "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48"
        )
        .is_none());
        assert!(stablecoin_asset_for_contract("ethereum", "").is_none());
        assert!(stablecoin_asset_for_contract("ethereum", "0x0000000000000000000000000000000000000000").is_none());
        // Every catalogue asset resolves through its own (chain, contract).
        for asset in stablecoin_asset_catalog() {
            let found = stablecoin_asset_for_contract(asset.chain, asset.contract)
                .expect("catalogue contract resolves");
            assert_eq!(found.asset_id, asset.asset_id);
        }
    }

    #[test]
    fn base_unit_comparison_and_deposit_classification_handle_large_amounts() {
        use std::cmp::Ordering;
        assert_eq!(
            compare_stablecoin_base_units("12500000", "12500000").unwrap(),
            Ordering::Equal
        );
        assert_eq!(
            compare_stablecoin_base_units("012500000", "12500000").unwrap(),
            Ordering::Equal
        );
        assert_eq!(
            compare_stablecoin_base_units("12499999", "12500000").unwrap(),
            Ordering::Less
        );
        assert_eq!(
            compare_stablecoin_base_units("12500001", "12500000").unwrap(),
            Ordering::Greater
        );
        // 18-decimal values far beyond i64/u128 compare by length then lexically.
        assert_eq!(
            compare_stablecoin_base_units(
                "1000000000000000000000",
                "1000000000000000000001"
            )
            .unwrap(),
            Ordering::Less
        );
        assert_eq!(
            compare_stablecoin_base_units("0", "0").unwrap(),
            Ordering::Equal
        );
        assert_eq!(
            compare_stablecoin_base_units("0", "1").unwrap(),
            Ordering::Less
        );

        assert_eq!(
            classify_stablecoin_deposit("12500000", "12500000").unwrap(),
            StablecoinDepositMatch::Exact
        );
        assert_eq!(
            classify_stablecoin_deposit("12500000", "12499999").unwrap(),
            StablecoinDepositMatch::Underpaid
        );
        assert_eq!(
            classify_stablecoin_deposit("12500000", "12500001").unwrap(),
            StablecoinDepositMatch::Overpaid
        );
        assert!(classify_stablecoin_deposit("12500000", "12.5").is_err());
        assert!(classify_stablecoin_deposit("", "1").is_err());
        assert!(compare_stablecoin_base_units("-1", "1").is_err());
    }

    #[test]
    fn symbol_grouping_lists_every_chain_for_the_stablecoin() {
        let usdt: Vec<&str> = stablecoin_assets_for_symbol(" usdt ")
            .into_iter()
            .map(|asset| asset.asset_id)
            .collect();
        assert_eq!(usdt, vec!["usdt_trc20", "usdt_erc20", "usdt_bep20"]);
        let usdc: Vec<&str> = stablecoin_assets_for_symbol("USDC")
            .into_iter()
            .map(|asset| asset.asset_id)
            .collect();
        assert_eq!(
            usdc,
            vec![
                "usdc_erc20",
                "usdc_polygon",
                "usdc_base",
                "usdc_arbitrum",
                "usdc_solana"
            ]
        );
        assert!(stablecoin_assets_for_symbol("dai").is_empty());
        assert!(stablecoin_assets_for_symbol("").is_empty());
        // Every catalogue asset belongs to exactly one symbol group.
        let grouped = stablecoin_assets_for_symbol("usdt").len() + stablecoin_assets_for_symbol("usdc").len();
        assert_eq!(grouped, stablecoin_asset_catalog().len());
    }

    #[test]
    fn confirmation_state_machine_matches_required_threshold() {
        use StablecoinConfirmationState::{Confirmed, Confirming, Seen};
        assert_eq!(stablecoin_confirmation_state(0, 19), Seen);
        assert_eq!(stablecoin_confirmation_state(1, 19), Confirming);
        assert_eq!(stablecoin_confirmation_state(18, 19), Confirming);
        assert_eq!(stablecoin_confirmation_state(19, 19), Confirmed);
        assert_eq!(stablecoin_confirmation_state(30, 19), Confirmed);
        // Required 0 is treated as immediately confirmed.
        assert_eq!(stablecoin_confirmation_state(0, 0), Confirmed);
        assert_eq!(stablecoin_observation_status(Seen), "seen");
        assert_eq!(stablecoin_observation_status(Confirming), "confirming");
        assert_eq!(stablecoin_observation_status(Confirmed), "confirmed");
    }

    #[test]
    fn observation_matches_intent_on_chain_asset_and_deposit_address() {
        let address = "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48";
        assert!(stablecoin_observation_matches_intent(
            "ethereum",
            "usdc_erc20",
            &address.to_ascii_lowercase(),
            "Ethereum",
            "USDC_ERC20",
            address,
        ));
        // Wrong chain, asset or destination must not match.
        assert!(!stablecoin_observation_matches_intent(
            "polygon", "usdc_erc20", address, "ethereum", "usdc_erc20", address
        ));
        assert!(!stablecoin_observation_matches_intent(
            "ethereum", "usdt_erc20", address, "ethereum", "usdc_erc20", address
        ));
        assert!(!stablecoin_observation_matches_intent(
            "ethereum", "usdc_erc20", "0x0000000000000000000000000000000000000000",
            "ethereum", "usdc_erc20", address
        ));
        // An empty expected deposit address never matches.
        assert!(!stablecoin_observation_matches_intent(
            "ethereum", "usdc_erc20", address, "ethereum", "usdc_erc20", "  "
        ));
        // Settlement policy: exact/overpaid accepted once confirmed; a
        // confirming or underpaid deposit is never auto-settled.
        assert!(stablecoin_deposit_settleable(
            StablecoinDepositMatch::Exact,
            StablecoinConfirmationState::Confirmed
        ));
        assert!(stablecoin_deposit_settleable(
            StablecoinDepositMatch::Overpaid,
            StablecoinConfirmationState::Confirmed
        ));
        assert!(!stablecoin_deposit_settleable(
            StablecoinDepositMatch::Underpaid,
            StablecoinConfirmationState::Confirmed
        ));
        assert!(!stablecoin_deposit_settleable(
            StablecoinDepositMatch::Exact,
            StablecoinConfirmationState::Confirming
        ));
    }

    #[test]
    fn confirmation_depth_counts_the_observed_block_and_rejects_stale_views() {
        assert_eq!(stablecoin_confirmation_depth(100, 100), Some(1));
        assert_eq!(stablecoin_confirmation_depth(100, 118), Some(19));
        assert_eq!(stablecoin_confirmation_depth(100, 130), Some(31));
        assert_eq!(stablecoin_confirmation_depth(100, 99), None);
        // Depth feeds the confirmation state machine: 19 confirmations on
        // TRC-20 meets the threshold, 18 does not.
        let depth = stablecoin_confirmation_depth(100, 118).expect("depth");
        assert_eq!(depth, 19);
        assert_eq!(
            stablecoin_observation_status(stablecoin_confirmation_state(depth, 19)),
            "confirmed"
        );
        let depth = stablecoin_confirmation_depth(100, 117).expect("depth");
        assert_eq!(depth, 18);
        assert_eq!(
            stablecoin_observation_status(stablecoin_confirmation_state(depth, 19)),
            "confirming"
        );
        assert_eq!(
            stablecoin_depth_progress(100, 118, 19),
            Some(StablecoinConfirmationState::Confirmed)
        );
        assert_eq!(
            stablecoin_depth_progress(100, 117, 19),
            Some(StablecoinConfirmationState::Confirming)
        );
        // The observed block itself counts as one confirmation → Confirming.
        assert_eq!(
            stablecoin_depth_progress(100, 100, 19),
            Some(StablecoinConfirmationState::Confirming)
        );
        assert_eq!(stablecoin_depth_progress(100, 99, 19), None);
        assert!(stablecoin_block_is_canonical(
            Some("0xAbC123"),
            Some("0xabc123")
        ));
        assert!(!stablecoin_block_is_canonical(
            Some("0xabc123"),
            Some("0xdef456")
        ));
        assert!(!stablecoin_block_is_canonical(Some("0xabc123"), None));
        assert!(!stablecoin_block_is_canonical(None, Some("0xabc123")));
        assert!(!stablecoin_block_is_canonical(Some("  "), Some("  ")));
        assert!(stablecoin_observation_should_advance("seen", "confirming"));
        assert!(stablecoin_observation_should_advance("seen", "confirmed"));
        assert!(stablecoin_observation_should_advance("confirming", "confirmed"));
        assert!(!stablecoin_observation_should_advance("seen", "seen"));
        assert!(!stablecoin_observation_should_advance("confirmed", "confirming"));
        assert!(!stablecoin_observation_should_advance("reverted", "confirmed"));
        assert!(!stablecoin_observation_should_advance("ignored", "seen"));
        assert!(!stablecoin_observation_should_advance("seen", "reverted"));
    }

    #[test]
    fn round_trip_for_every_catalogue_asset() {
        for asset in stablecoin_asset_catalog() {
            let decimal = "1234.567890";
            let base = parse_stablecoin_base_units(decimal, asset.decimals).unwrap();
            assert_eq!(
                format_stablecoin_base_units(&base, asset.decimals).unwrap(),
                "1234.56789"
            );
        }
    }
}
