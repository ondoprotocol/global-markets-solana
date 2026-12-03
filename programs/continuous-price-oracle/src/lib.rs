use anchor_lang::prelude::*;

mod errors;
mod events;
mod instructions;
mod math;
pub mod security;
mod state;

use instructions::*;
pub use state::OracleState;

// One deployment per environment, so prod and staging share no upgrade authority or
// roles.
#[cfg(feature = "devnet")]
declare_id!("HrEMY4h5P32NWPfAQysJkmhThGgpSV42uTqtX1UgW81C");
#[cfg(feature = "testnet")]
declare_id!("qVJs2tU9NZjRVEX4fm6NpowXDkDe1Vvnap4d1zXondo");
#[cfg(feature = "mainnet")]
declare_id!("pL3mRQEjGHJqmEXhEcwJC8tEUKYGtuAP1yDNneXondo");
#[cfg(not(any(feature = "mainnet", feature = "devnet", feature = "testnet")))]
declare_id!("FCqjKwX1GwyJrGFVoQaagsTznFH8bKYoYcAWyGh7FrHv");

#[program]
pub mod continuous_price_oracle {
    use super::*;

    /// Requires the program upgrade authority
    pub fn initialize(ctx: Context<Initialize>, params: InitParams) -> Result<()> {
        Initialize::apply(ctx, params)
    }

    /// Requires the program upgrade authority
    pub fn grant_role(ctx: Context<GrantRole>, role: u8, grantee: Pubkey) -> Result<()> {
        GrantRole::apply(ctx, role, grantee)
    }

    /// Requires the program upgrade authority
    pub fn revoke_role(ctx: Context<RevokeRole>) -> Result<()> {
        RevokeRole::apply(ctx)
    }

    /// Requires `SYNCER_ROLE`
    pub fn sync(ctx: Context<Sync>) -> Result<()> {
        Sync::apply(ctx)
    }

    /// Requires `TIMELOCKED_ADMIN_ROLE`
    pub fn set_price_now_admin(ctx: Context<SetPriceNowAdmin>, new_price: u128) -> Result<()> {
        SetPriceNowAdmin::apply(ctx, new_price)
    }

    /// Requires `ORACLE_SETTER_ROLE`
    pub fn set_price_now(ctx: Context<SetPriceNowBounded>, new_price: u128) -> Result<()> {
        SetPriceNowBounded::apply(ctx, new_price)
    }

    /// Requires `TIMELOCKED_ADMIN_ROLE`
    pub fn set_rate_now_admin(
        ctx: Context<SetRateNowAdmin>,
        new_rate: u64,
        intended_apy: u64,
    ) -> Result<()> {
        SetRateNowAdmin::apply(ctx, new_rate, intended_apy)
    }

    /// Requires `ORACLE_SETTER_ROLE`
    pub fn set_rate_now(
        ctx: Context<SetRateNowBounded>,
        new_rate: u64,
        intended_apy: u64,
    ) -> Result<()> {
        SetRateNowBounded::apply(ctx, new_rate, intended_apy)
    }

    /// Requires `TIMELOCKED_ADMIN_ROLE`
    pub fn set_next_rate_admin(
        ctx: Context<SetNextRateAdmin>,
        new_rate: u64,
        intended_apy: u64,
        start_time: i64,
    ) -> Result<()> {
        SetNextRateAdmin::apply(ctx, new_rate, intended_apy, start_time)
    }

    /// Requires `ORACLE_SETTER_ROLE`
    pub fn set_next_rate(
        ctx: Context<SetNextRateBounded>,
        new_rate: u64,
        intended_apy: u64,
        start_time: i64,
    ) -> Result<()> {
        SetNextRateBounded::apply(ctx, new_rate, intended_apy, start_time)
    }

    /// Requires `TIMELOCKED_ADMIN_ROLE`
    pub fn clear_next_rate_admin(ctx: Context<ClearNextRateAdmin>) -> Result<()> {
        ClearNextRateAdmin::apply(ctx)
    }

    /// Requires `ORACLE_SETTER_ROLE`
    pub fn clear_next_rate(ctx: Context<ClearNextRateBounded>) -> Result<()> {
        ClearNextRateBounded::apply(ctx)
    }

    /// Requires `PRICE_FREEZER_ROLE`
    pub fn freeze_price(ctx: Context<FreezePrice>) -> Result<()> {
        FreezePrice::apply(ctx)
    }

    /// Requires `TIMELOCKED_ADMIN_ROLE`
    pub fn configure_oracle(ctx: Context<OracleConfig>, params: ConfigParams) -> Result<()> {
        OracleConfig::apply(ctx, params)
    }
}
