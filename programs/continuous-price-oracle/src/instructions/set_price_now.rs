use anchor_lang::prelude::*;

use super::require_price_within_ceiling;
use crate::{
    errors::OracleError,
    state::{OracleState, RoleAccount, SetterTier, ORACLE_SETTER_ROLE, TIMELOCKED_ADMIN_ROLE},
};

#[derive(Accounts)]
pub struct SetPriceNowAdmin<'info> {
    /// Signer that must hold `TIMELOCKED_ADMIN_ROLE`.
    pub authority: Signer<'info>,

    /// `authority`'s `TIMELOCKED_ADMIN_ROLE` account, checked by its fields rather than its
    /// address (see `RoleAccount`).
    #[account(
        constraint = setter_role.load()?.grants(TIMELOCKED_ADMIN_ROLE, &authority.key())?
    )]
    pub setter_role: AccountLoader<'info, RoleAccount>,

    /// Oracle to update. Any `OracleState` of this program is accepted; the
    /// caller chooses which mint's oracle to pass.
    #[account(mut)]
    pub oracle: AccountLoader<'info, OracleState>,
}

impl<'info> SetPriceNowAdmin<'info> {
    pub fn apply(ctx: Context<SetPriceNowAdmin>, new_price: u128) -> Result<()> {
        apply_price(&ctx.accounts.oracle, new_price, SetterTier::Admin)
    }
}

#[derive(Accounts)]
pub struct SetPriceNowBounded<'info> {
    /// Signer that must hold `ORACLE_SETTER_ROLE`.
    pub authority: Signer<'info>,

    /// `authority`'s `ORACLE_SETTER_ROLE` account, checked by its fields rather than its
    /// address (see `RoleAccount`).
    #[account(
        constraint = setter_role.load()?.grants(ORACLE_SETTER_ROLE, &authority.key())?
    )]
    pub setter_role: AccountLoader<'info, RoleAccount>,

    /// Oracle to update. Any `OracleState` of this program is accepted; the
    /// caller chooses which mint's oracle to pass.
    #[account(mut)]
    pub oracle: AccountLoader<'info, OracleState>,
}

impl<'info> SetPriceNowBounded<'info> {
    pub fn apply(ctx: Context<SetPriceNowBounded>, new_price: u128) -> Result<()> {
        apply_price(&ctx.accounts.oracle, new_price, SetterTier::Bounded)
    }
}

#[inline(always)]
fn apply_price(
    oracle: &AccountLoader<OracleState>,
    new_price: u128,
    tier: SetterTier,
) -> Result<()> {
    require!(new_price != 0, OracleError::ZeroPrice);
    require_price_within_ceiling(new_price)?;

    let now = Clock::get()?.unix_timestamp;
    let mut oracle = oracle.load_mut()?;

    oracle.sync_price(now)?;

    if tier == SetterTier::Bounded {
        oracle.require_nonzero_rate()?;

        require_gte!(
            now.saturating_sub(oracle.last_price_change_ts),
            oracle.minimum_change_window,
            OracleError::PriceChangeWindowNotPassed
        );

        // Solidity computes this in uint256, so no configured bps can block the setter. A
        // product past u128 is a band wider than any price change, so saturating keeps that.
        let current = u128::from_le_bytes(oracle.price_stored);
        let limit = current.saturating_mul(oracle.max_price_change_bps as u128) / 10_000;

        require!(
            new_price.abs_diff(current) <= limit,
            OracleError::PriceChangeTooLarge,
        );
    }

    // `sync` has already moved the accrual anchor to `now`, or kept a later one under a
    // backwards clock, so the new price is stored at that anchor.
    oracle.price_stored = new_price.to_le_bytes();
    oracle.last_price_change_ts = now;

    if oracle.next_rate_start != i64::MAX {
        let at_start = oracle.price_from_current_segment(oracle.next_rate_start)?;
        oracle.price_at_next_rate_start = at_start.to_le_bytes();
    }

    oracle.emit_price_set();

    Ok(())
}
