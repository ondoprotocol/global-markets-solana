use anchor_lang::prelude::*;

use crate::{
    errors::OracleError,
    events::RoleGranted,
    state::{
        RoleAccount, ORACLE_SETTER_ROLE, PRICE_FREEZER_ROLE, ROLE_SEED, SYNCER_ROLE,
        TIMELOCKED_ADMIN_ROLE,
    },
};

#[derive(Accounts)]
#[instruction(role: u8, grantee: Pubkey)]
pub struct GrantRole<'info> {
    /// Pays rent for `new_role`.
    #[account(mut)]
    pub payer: Signer<'info>,

    /// The program upgrade authority, checked against `program_data`.
    pub authority: Signer<'info>,

    /// Role account created for `grantee`.
    ///
    /// # PDA Seeds
    /// - `ROLE_SEED`
    /// - `[role]`
    /// - `grantee`
    #[account(
        init,
        payer = payer,
        space = RoleAccount::LEN,
        seeds = [ROLE_SEED, &[role], grantee.as_ref()],
        bump
    )]
    pub new_role: AccountLoader<'info, RoleAccount>,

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

impl<'info> GrantRole<'info> {
    pub fn apply(ctx: Context<GrantRole>, role: u8, grantee: Pubkey) -> Result<()> {
        require!(
            matches!(
                role,
                TIMELOCKED_ADMIN_ROLE | SYNCER_ROLE | ORACLE_SETTER_ROLE | PRICE_FREEZER_ROLE
            ),
            OracleError::WrongRole
        );

        let mut r = ctx.accounts.new_role.load_init()?;
        r.authority = grantee;
        r.role = role;
        r.bump = ctx.bumps.new_role;

        emit!(RoleGranted {
            role,
            grantee,
            granter: ctx.accounts.authority.key(),
        });

        Ok(())
    }
}
