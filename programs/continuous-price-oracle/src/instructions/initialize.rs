use anchor_lang::prelude::*;

use super::{require_price_within_ceiling, require_rate_within_ceiling, verify_intended_apy};
use crate::{
    errors::OracleError,
    events::{CurrentYearlyRateSet, OracleInitialized},
    state::{OracleState, ORACLE_SEED},
};

#[derive(AnchorDeserialize, AnchorSerialize)]
pub struct InitParams {
    mint: Pubkey,
    initial_price: u128,
    initial_yearly_rate: u64,
    intended_apy: u64,
    max_rate_change_bps: u64,
    max_price_change_bps: u64,
    minimum_change_window: i64,
}

#[derive(Accounts)]
#[instruction(params: InitParams)]
pub struct Initialize<'info> {
    /// Pays rent for `oracle`.
    #[account(mut)]
    pub payer: Signer<'info>,

    /// The program upgrade authority, checked against `program_data`.
    pub authority: Signer<'info>,

    /// Oracle created for `params.mint`.
    ///
    /// # PDA Seeds
    /// - `ORACLE_SEED`
    /// - `params.mint`
    #[account(
        init,
        payer = payer,
        space = OracleState::LEN,
        seeds = [ORACLE_SEED, params.mint.key().as_ref()],
        bump
    )]
    pub oracle: AccountLoader<'info, OracleState>,

    /// Used by `init` to create accounts.
    pub system_program: Program<'info, System>,

    /// This program, used to locate its `ProgramData` account.
    #[account(address = crate::ID)]
    pub program: Program<'info, crate::program::ContinuousPriceOracle>,

    /// This program's `ProgramData`, which records the upgrade authority.
    #[account(
        constraint = program.programdata_address()? == Some(program_data.key()) @ OracleError::WrongAuthority,
        constraint = program_data.upgrade_authority_address == Some(authority.key()) @ OracleError::WrongAuthority,
    )]
    pub program_data: Account<'info, ProgramData>,
}

impl<'info> Initialize<'info> {
    pub fn apply(ctx: Context<Initialize>, params: InitParams) -> Result<()> {
        let InitParams {
            mint,
            initial_price,
            initial_yearly_rate,
            intended_apy,
            max_rate_change_bps,
            max_price_change_bps,
            minimum_change_window,
        } = params;

        require!(initial_price != 0, OracleError::ZeroInitialPrice);
        require_gt!(minimum_change_window, 0, OracleError::InvalidChangeWindow);
        require_price_within_ceiling(initial_price)?;
        require_rate_within_ceiling(initial_yearly_rate)?;
        verify_intended_apy(initial_yearly_rate, intended_apy)?;

        let now = Clock::get()?.unix_timestamp;
        let mut oracle = ctx.accounts.oracle.load_init()?;

        oracle.mint = mint.key();
        oracle.price_stored = initial_price.to_le_bytes();
        oracle.price_at_next_rate_start = [0; 16];
        oracle.last_price_change_ts = now;
        oracle.last_price_stored_ts = now;
        oracle.last_rate_change_ts = now;
        oracle.current_yearly_rate = initial_yearly_rate;
        oracle.next_rate_start = i64::MAX;

        oracle.max_rate_change_bps = max_rate_change_bps;
        oracle.max_price_change_bps = max_price_change_bps;
        oracle.minimum_change_window = minimum_change_window;

        oracle.bump = ctx.bumps.oracle;

        emit!(OracleInitialized {
            mint: mint.key(),
            max_price_change_bps,
            max_rate_change_bps,
            minimum_change_window,
            price: initial_price,
            yearly_rate: initial_yearly_rate,
            timestamp: now,
        });
        // As EVM's constructor does, so the initial anchor and rate reach consumers that
        // follow only `PriceSet` and `CurrentYearlyRateSet`.
        oracle.emit_price_set();
        emit!(CurrentYearlyRateSet {
            mint: oracle.mint,
            yearly_rate: initial_yearly_rate,
            start_time: now,
        });

        Ok(())
    }
}
