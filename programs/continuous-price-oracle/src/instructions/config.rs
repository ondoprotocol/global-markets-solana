use anchor_lang::prelude::*;

use crate::{
    errors::OracleError,
    events::{MaxPriceChangeSet, MaxRateChangeSet, MinimumChangeWindowSet},
    state::{OracleState, RoleAccount, TIMELOCKED_ADMIN_ROLE},
};

#[derive(AnchorSerialize, AnchorDeserialize)]
pub struct ConfigParams {
    max_price_change_bps: Option<u64>,
    max_rate_change_bps: Option<u64>,
    min_change_window: Option<i64>,
}

#[derive(Accounts)]
pub struct OracleConfig<'info> {
    /// Signer that must hold `TIMELOCKED_ADMIN_ROLE`.
    pub authority: Signer<'info>,

    /// `authority`'s `TIMELOCKED_ADMIN_ROLE` account, checked by its fields rather than its
    /// address (see `RoleAccount`).
    #[account(
        constraint = admin_role.load()?.grants(TIMELOCKED_ADMIN_ROLE, &authority.key())?,
    )]
    pub admin_role: AccountLoader<'info, RoleAccount>,

    /// Oracle to update. Any `OracleState` of this program is accepted; the
    /// caller chooses which mint's oracle to pass.
    #[account(mut)]
    pub oracle: AccountLoader<'info, OracleState>,
}

impl<'info> OracleConfig<'info> {
    pub fn apply(ctx: Context<OracleConfig>, params: ConfigParams) -> Result<()> {
        let mut oracle = ctx.accounts.oracle.load_mut()?;

        if let Some(bps) = params.max_price_change_bps {
            let old = oracle.max_price_change_bps;
            oracle.max_price_change_bps = bps;
            emit!(MaxPriceChangeSet {
                mint: oracle.mint,
                old,
                new: bps,
            });
        }

        if let Some(bps) = params.max_rate_change_bps {
            let old = oracle.max_rate_change_bps;
            oracle.max_rate_change_bps = bps;
            emit!(MaxRateChangeSet {
                mint: oracle.mint,
                old,
                new: bps
            });
        }

        if let Some(window) = params.min_change_window {
            require_gt!(window, 0, OracleError::InvalidChangeWindow);
            let old = oracle.minimum_change_window;
            oracle.minimum_change_window = window;
            emit!(MinimumChangeWindowSet {
                mint: oracle.mint,
                old,
                new: window,
            })
        }

        Ok(())
    }
}
