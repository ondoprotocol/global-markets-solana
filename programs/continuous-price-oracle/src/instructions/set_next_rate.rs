use anchor_lang::prelude::*;

use super::{require_rate_within_ceiling, verify_intended_apy};
use crate::{
    errors::OracleError,
    events::NextYearlyRateSet,
    math::SECONDS_PER_YEAR,
    state::{OracleState, RoleAccount, SetterTier, ORACLE_SETTER_ROLE, TIMELOCKED_ADMIN_ROLE},
};

#[derive(Accounts)]
pub struct SetNextRateAdmin<'info> {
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

impl<'info> SetNextRateAdmin<'info> {
    pub fn apply(
        ctx: Context<SetNextRateAdmin>,
        rate: u64,
        intended_apy: u64,
        start: i64,
    ) -> Result<()> {
        apply_next_rate(
            &ctx.accounts.oracle,
            rate,
            intended_apy,
            start,
            SetterTier::Admin,
        )
    }
}

#[derive(Accounts)]
pub struct SetNextRateBounded<'info> {
    /// Signer that must hold `ORACLE_SETTER_ROLE`.
    pub authority: Signer<'info>,

    /// `authority`'s `ORACLE_SETTER_ROLE` account, checked by its fields rather than its
    /// address (see `RoleAccount`).
    #[account(
        constraint = setter_role.load()?.grants(ORACLE_SETTER_ROLE, &authority.key())?,
    )]
    pub setter_role: AccountLoader<'info, RoleAccount>,

    /// Oracle to update. Any `OracleState` of this program is accepted; the
    /// caller chooses which mint's oracle to pass.
    #[account(mut)]
    pub oracle: AccountLoader<'info, OracleState>,
}

impl<'info> SetNextRateBounded<'info> {
    pub fn apply(
        ctx: Context<SetNextRateBounded>,
        rate: u64,
        intended_apy: u64,
        start: i64,
    ) -> Result<()> {
        apply_next_rate(
            &ctx.accounts.oracle,
            rate,
            intended_apy,
            start,
            SetterTier::Bounded,
        )
    }
}

#[inline(always)]
fn apply_next_rate(
    oracle: &AccountLoader<OracleState>,
    rate: u64,
    intended_apy: u64,
    start: i64,
    tier: SetterTier,
) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;

    require_gt!(start, now, OracleError::InvalidStartTime);
    require_gte!(
        i64::from(SECONDS_PER_YEAR),
        start - now,
        OracleError::StartTimeTooFar
    );
    require_rate_within_ceiling(rate)?;
    verify_intended_apy(rate, intended_apy)?;

    let mut oracle = oracle.load_mut()?;
    oracle.sync_price(now)?;

    // Under a backwards clock the sync keeps an anchor later than `now`. A start at or before
    // it would be priced at the anchor, so the new rate would accrue again over time the stored
    // price already covers.
    require_gt!(
        start,
        oracle.last_price_stored_ts,
        OracleError::InvalidStartTime
    );

    if tier == SetterTier::Bounded {
        oracle.require_nonzero_rate()?;
        require_neq!(rate, 0, OracleError::BoundedZeroRate);
        oracle.require_rate_within_bounds(now, rate)?;
    }

    let at_start = oracle.price_from_current_segment(start)?;

    oracle.next_yearly_rate = rate;
    oracle.next_rate_start = start;
    oracle.price_at_next_rate_start = at_start.to_le_bytes();
    oracle.last_rate_change_ts = now;

    emit!(NextYearlyRateSet {
        mint: oracle.mint,
        yearly_rate: rate,
        start_time: start
    });

    Ok(())
}
