use anchor_lang::prelude::*;

use super::{require_rate_within_ceiling, verify_intended_apy};
use crate::{
    errors::OracleError,
    events::{CurrentYearlyRateSet, NextYearlyRateSet},
    state::{OracleState, RoleAccount, SetterTier, ORACLE_SETTER_ROLE, TIMELOCKED_ADMIN_ROLE},
};

#[derive(Accounts)]
pub struct SetRateNowAdmin<'info> {
    /// Signer that must hold `TIMELOCKED_ADMIN_ROLE`.
    pub authority: Signer<'info>,

    /// `authority`'s `TIMELOCKED_ADMIN_ROLE` account, checked by its fields rather than its
    /// address (see `RoleAccount`).
    #[account(
        constraint = setter_role.load()?.grants(TIMELOCKED_ADMIN_ROLE, &authority.key())?,
    )]
    pub setter_role: AccountLoader<'info, RoleAccount>,

    /// Oracle to update. Any `OracleState` of this program is accepted; the
    /// caller chooses which mint's oracle to pass.
    #[account(mut)]
    pub oracle: AccountLoader<'info, OracleState>,
}

impl<'info> SetRateNowAdmin<'info> {
    pub fn apply(ctx: Context<SetRateNowAdmin>, new_rate: u64, intended_apy: u64) -> Result<()> {
        apply_rate(
            &ctx.accounts.oracle,
            new_rate,
            intended_apy,
            SetterTier::Admin,
        )
    }
}

#[derive(Accounts)]
pub struct SetRateNowBounded<'info> {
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

impl<'info> SetRateNowBounded<'info> {
    pub fn apply(ctx: Context<SetRateNowBounded>, new_rate: u64, intended_apy: u64) -> Result<()> {
        apply_rate(
            &ctx.accounts.oracle,
            new_rate,
            intended_apy,
            SetterTier::Bounded,
        )
    }
}

#[inline(always)]
fn apply_rate(
    oracle: &AccountLoader<OracleState>,
    new_rate: u64,
    intended_apy: u64,
    tier: SetterTier,
) -> Result<()> {
    require_rate_within_ceiling(new_rate)?;
    verify_intended_apy(new_rate, intended_apy)?;

    let now = Clock::get()?.unix_timestamp;
    let mut oracle = oracle.load_mut()?;

    // `sync_price` suffices: the schedule is cleared below.
    oracle.sync_price(now)?;

    if tier == SetterTier::Bounded {
        oracle.require_nonzero_rate()?;
        require_neq!(new_rate, 0, OracleError::BoundedZeroRate);
        oracle.require_rate_within_bounds(now, new_rate)?;
    }

    // The sync has already moved the accrual anchor to `now`, or kept a later one
    // under a backwards clock, so the new rate accrues from there. Writing `now` here would
    // rewind it, as `sync` deliberately does not.
    oracle.current_yearly_rate = new_rate;
    oracle.last_rate_change_ts = now;

    if oracle.next_rate_start != i64::MAX {
        oracle.clear_next_rate();

        emit!(NextYearlyRateSet {
            mint: oracle.mint,
            yearly_rate: 0,
            start_time: i64::MAX,
        });
    }

    emit!(CurrentYearlyRateSet {
        mint: oracle.mint,
        yearly_rate: new_rate,
        start_time: oracle.last_price_stored_ts,
    });

    Ok(())
}
