use anchor_lang::prelude::*;

use crate::{
    events::NextYearlyRateSet,
    state::{OracleState, RoleAccount, SetterTier, ORACLE_SETTER_ROLE, TIMELOCKED_ADMIN_ROLE},
};

#[derive(Accounts)]
pub struct ClearNextRateAdmin<'info> {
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

impl<'info> ClearNextRateAdmin<'info> {
    pub fn apply(ctx: Context<ClearNextRateAdmin>) -> Result<()> {
        apply_clear(&ctx.accounts.oracle, SetterTier::Admin)
    }
}

#[derive(Accounts)]
pub struct ClearNextRateBounded<'info> {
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

impl<'info> ClearNextRateBounded<'info> {
    pub fn apply(ctx: Context<ClearNextRateBounded>) -> Result<()> {
        apply_clear(&ctx.accounts.oracle, SetterTier::Bounded)
    }
}

#[inline(always)]
fn apply_clear(oracle: &AccountLoader<OracleState>, tier: SetterTier) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    let mut oracle = oracle.load_mut()?;

    oracle.sync_price(now)?;

    if tier == SetterTier::Bounded {
        oracle.require_nonzero_rate()?;
    }

    if oracle.next_rate_start != i64::MAX {
        oracle.clear_next_rate();

        emit!(NextYearlyRateSet {
            mint: oracle.mint,
            yearly_rate: 0,
            start_time: i64::MAX
        });
    }

    Ok(())
}
