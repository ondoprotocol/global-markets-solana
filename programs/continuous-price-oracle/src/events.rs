use anchor_lang::prelude::*;

/// Event emitted when an oracle is created for a mint
/// Fields:
/// - mint: The mint the oracle prices
/// - max_price_change_bps: The largest price move `ORACLE_SETTER_ROLE` may make, in bps
/// - max_rate_change_bps: The largest yearly rate move `ORACLE_SETTER_ROLE` may make, in bps
/// - minimum_change_window: The seconds `ORACLE_SETTER_ROLE` must wait between changes
/// - price: The initial price, at 18 decimals
/// - yearly_rate: The initial continuous yearly rate, at 12 decimals
/// - timestamp: The time the oracle was created
#[event]
pub struct OracleInitialized {
    pub mint: Pubkey,
    pub max_price_change_bps: u64,
    pub max_rate_change_bps: u64,
    pub minimum_change_window: i64,
    pub price: u128,
    pub yearly_rate: u64,
    pub timestamp: i64,
}

/// Event emitted when an oracle's stored price is set or synced
/// Fields:
/// - mint: The mint whose oracle was updated
/// - price: The new stored price, at 18 decimals
/// - timestamp: The time the stored price is anchored to
#[event]
pub struct PriceSet {
    pub mint: Pubkey,
    pub price: u128,
    pub timestamp: i64,
}

/// Event emitted when an oracle's current yearly rate is set
/// Fields:
/// - mint: The mint whose oracle was updated
/// - yearly_rate: The new continuous yearly rate, at 12 decimals
/// - start_time: The time the rate took effect
#[event]
pub struct CurrentYearlyRateSet {
    pub mint: Pubkey,
    pub yearly_rate: u64,
    pub start_time: i64,
}

/// Event emitted when an oracle's next yearly rate is scheduled or cleared
/// Fields:
/// - mint: The mint whose oracle was updated
/// - yearly_rate: The scheduled continuous yearly rate, at 12 decimals
/// - start_time: The time the rate takes effect, `i64::MAX` when cleared
#[event]
pub struct NextYearlyRateSet {
    pub mint: Pubkey,
    pub yearly_rate: u64,
    pub start_time: i64,
}

/// Event emitted when the maximum yearly rate change is reconfigured
/// Fields:
/// - mint: The mint whose oracle was updated
/// - old: The previous bound, in bps
/// - new: The new bound, in bps
#[event]
pub struct MaxRateChangeSet {
    pub mint: Pubkey,
    pub old: u64,
    pub new: u64,
}

/// Event emitted when the maximum price change is reconfigured
/// Fields:
/// - mint: The mint whose oracle was updated
/// - old: The previous bound, in bps
/// - new: The new bound, in bps
#[event]
pub struct MaxPriceChangeSet {
    pub mint: Pubkey,
    pub old: u64,
    pub new: u64,
}

/// Event emitted when the minimum change window is reconfigured
/// Fields:
/// - mint: The mint whose oracle was updated
/// - old: The previous window, in seconds
/// - new: The new window, in seconds
#[event]
pub struct MinimumChangeWindowSet {
    pub mint: Pubkey,
    pub old: i64,
    pub new: i64,
}

/// Event emitted when a role is granted to a user
/// Fields:
/// - role: The role that was granted
/// - grantee: The public key of the user who was granted the role
/// - granter: The public key of the user who granted the role
#[event]
pub struct RoleGranted {
    pub role: u8,
    pub grantee: Pubkey,
    pub granter: Pubkey,
}

/// Event emitted when a role is revoked from a user
/// Fields:
/// - role: The role that was revoked
/// - grantee: The public key of the user who had the role revoked
/// - revoker: The public key of the user who revoked the role
#[event]
pub struct RoleRevoked {
    pub role: u8,
    pub grantee: Pubkey,
    pub revoker: Pubkey,
}
