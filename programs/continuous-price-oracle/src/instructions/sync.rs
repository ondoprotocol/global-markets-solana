use anchor_lang::prelude::*;

use crate::state::{OracleState, RoleAccount, SYNCER_ROLE};

#[derive(Accounts)]
pub struct Sync<'info> {
    /// Signer that must hold `SYNCER_ROLE`.
    pub authority: Signer<'info>,

    /// `authority`'s `SYNCER_ROLE` account, checked by its fields rather than its
    /// address (see `RoleAccount`).
    #[account(
        constraint = syncer_role.load()?.grants(SYNCER_ROLE, &authority.key())?
    )]
    pub syncer_role: AccountLoader<'info, RoleAccount>,

    /// Oracle to update. Any `OracleState` of this program is accepted; the
    /// caller chooses which mint's oracle to pass.
    #[account(mut)]
    pub oracle: AccountLoader<'info, OracleState>,
}

impl<'info> Sync<'info> {
    pub fn apply(ctx: Context<Sync>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let mut oracle = ctx.accounts.oracle.load_mut()?;

        // `sync` emits `PriceSet` itself.
        oracle.sync(now)
    }
}
