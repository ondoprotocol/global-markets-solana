pub mod clear_next_rate;
pub mod config;
pub mod freeze_price;
pub mod grant_role;
pub mod initialize;
pub mod revoke_role;
pub mod set_next_rate;
pub mod set_price_now;
pub mod set_rate_now;
pub mod sync;

pub use clear_next_rate::*;
pub use config::*;
pub use freeze_price::*;
pub use grant_role::*;
pub use initialize::*;
pub use revoke_role::*;
pub use set_next_rate::*;
pub use set_price_now::*;
pub use set_rate_now::*;
pub use sync::*;

use anchor_lang::prelude::*;

use crate::{
    errors::OracleError,
    math::{get_continuous_index, EXP_SCALED_ONE, MAX_PRICE, MAX_YEARLY_RATE, SECONDS_PER_YEAR},
};

#[inline(always)]
pub fn require_rate_within_ceiling(rate: u64) -> Result<()> {
    require!(rate <= MAX_YEARLY_RATE, OracleError::RateAboveCeiling);
    Ok(())
}

#[inline(always)]
pub fn require_price_within_ceiling(price: u128) -> Result<()> {
    require!(price <= MAX_PRICE, OracleError::PriceAboveCeiling);
    Ok(())
}

#[inline(always)]
pub fn verify_intended_apy(yearly_rate: u64, intended_apy: u64) -> Result<()> {
    let actual = get_continuous_index(yearly_rate, SECONDS_PER_YEAR)? - EXP_SCALED_ONE;
    require!(
        actual.abs_diff(intended_apy) <= 10,
        OracleError::IntendedAPYMismatch
    );

    Ok(())
}
