use anchor_lang::prelude::*;

use crate::{
    events::{CurrentYearlyRateSet, NextYearlyRateSet},
    state::{OracleState, RoleAccount, PRICE_FREEZER_ROLE},
};

#[derive(Accounts)]
pub struct FreezePrice<'info> {
    /// Signer that must hold `PRICE_FREEZER_ROLE`.
    pub authority: Signer<'info>,

    /// `authority`'s `PRICE_FREEZER_ROLE` account, checked by its fields rather than its
    /// address (see `RoleAccount`).
    #[account(
        constraint = freezer_role.load()?.grants(PRICE_FREEZER_ROLE, &authority.key())?,
    )]
    pub freezer_role: AccountLoader<'info, RoleAccount>,

    /// Oracle to update. Any `OracleState` of this program is accepted; the
    /// caller chooses which mint's oracle to pass.
    #[account(mut)]
    pub oracle: AccountLoader<'info, OracleState>,
}

impl<'info> FreezePrice<'info> {
    pub fn apply(ctx: Context<FreezePrice>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let mut oracle = ctx.accounts.oracle.load_mut()?;

        oracle.sync_price(now)?;
        oracle.current_yearly_rate = 0;

        // Stamped with the anchor, where the zero rate takes effect. Under a backwards clock
        // the sync keeps an anchor later than `now`.
        emit!(CurrentYearlyRateSet {
            mint: oracle.mint,
            yearly_rate: 0,
            start_time: oracle.last_price_stored_ts,
        });

        if oracle.next_rate_start != i64::MAX {
            oracle.clear_next_rate();
            emit!(NextYearlyRateSet {
                mint: oracle.mint,
                yearly_rate: 0,
                start_time: i64::MAX,
            });
        }

        Ok(())
    }
}
