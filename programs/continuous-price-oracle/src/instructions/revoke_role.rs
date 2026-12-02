use anchor_lang::prelude::*;

use crate::{errors::OracleError, events::RoleRevoked, state::RoleAccount};

#[derive(Accounts)]
pub struct RevokeRole<'info> {
    /// The program upgrade authority, checked against `program_data`.
    pub authority: Signer<'info>,

    /// Role account to close. Any `RoleAccount` of this program.
    #[account(mut, close = recipient)]
    pub target_role: AccountLoader<'info, RoleAccount>,

    /// CHECK: Lamport recipient only
    #[account(mut)]
    pub recipient: UncheckedAccount<'info>,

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

impl<'info> RevokeRole<'info> {
    pub fn apply(ctx: Context<RevokeRole>) -> Result<()> {
        let target = ctx.accounts.target_role.load()?;

        emit!(RoleRevoked {
            role: target.role,
            grantee: target.authority,
            revoker: ctx.accounts.authority.key(),
        });

        Ok(())
    }
}
