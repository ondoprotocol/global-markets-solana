use anchor_lang::prelude::*;
use anchor_spl::token::{Mint, Token};
use continuous_price_oracle::OracleState;

#[cfg(any(feature = "mainnet", feature = "testnet"))]
use crate::constants::USDY_MINT;
use crate::{
    constants::{BPS, USDY_DECIMALS, USDY_INSTANT_MANAGER_STATE_SEED},
    errors::OndoError,
    events::{
        RoleGranted, RoleRevoked, USDYFeesSet, USDYInstantManagerInitialized,
        USDYMinimumRwaPriceSet, USDYMinimumsSet, USDYPauseSet,
    },
    state::{RoleType, Roles, USDYInstantManagerState},
};

/// Initialize the `USDYInstantManagerState` account for the existing USDY mint
/// Requires `ADMIN_ROLE_USDY_MANAGER` role
#[derive(Accounts)]
pub struct InitializeUSDYInstantManager<'info> {
    /// Pays rent for `usdy_instant_manager`.
    #[account(mut)]
    pub payer: Signer<'info>,

    /// Signer that must hold `AdminRoleUSDYManager`.
    pub authority: Signer<'info>,

    /// `authority`'s `AdminRoleUSDYManager` account.
    ///
    /// # PDA Seeds
    /// - `ADMIN_ROLE_USDY_MANAGER`
    /// - `authority`
    #[account(
        seeds = [RoleType::ADMIN_ROLE_USDY_MANAGER, authority.key().as_ref()],
        bump = authority_role_account.bump,
    )]
    pub authority_role_account: Account<'info, Roles>,

    /// Manager state created for `mint`.
    ///
    /// # PDA Seeds
    /// - `USDY_INSTANT_MANAGER_STATE_SEED`
    /// - `mint`
    #[account(
        init,
        payer = payer,
        space = 8 + USDYInstantManagerState::INIT_SPACE,
        seeds = [USDY_INSTANT_MANAGER_STATE_SEED, mint.key().as_ref()],
        bump
    )]
    pub usdy_instant_manager: Account<'info, USDYInstantManagerState>,

    /// The USDY mint to manage. Unpinned in local builds so tests can create
    /// their own.
    #[cfg(not(any(feature = "mainnet", feature = "testnet")))]
    #[account(mint::token_program = token_program)]
    pub mint: Account<'info, Mint>,

    /// The USDY mint to manage, pinned to `USDY_MINT`.
    #[cfg(any(feature = "mainnet", feature = "testnet"))]
    #[account(
        mint::token_program = token_program,
        constraint = mint.key() == USDY_MINT @ OndoError::InvalidInputMint
    )]
    pub mint: Account<'info, Mint>,

    /// The `continuous-price-oracle` account that prices `mint`. Its `mint` field
    /// is checked against `mint` in the handler.
    pub oracle: AccountLoader<'info, OracleState>,

    /// The classic SPL Token program, which owns `mint`.
    pub token_program: Program<'info, Token>,
    /// Used by `init` to create accounts.
    pub system_program: Program<'info, System>,
}

impl<'info> InitializeUSDYInstantManager<'info> {
    /// Initialize the USDY instant manager with zero fees and both directions unpaused.
    /// Fails with `IncorrectDecimals` unless the mint has 6 decimals, and with
    /// `InvalidInputMint` unless `oracle` prices this mint.
    /// # Arguments
    /// * `minimum_rwa_price` - The USDY price floor, in USD with 18 decimals (any value; 0 disables it)
    /// * `minimum_deposit_usd` - The smallest deposit accepted, in USD with 9 decimals (any value; 0 disables it)
    /// * `minimum_redemption_usd` - The smallest redemption accepted, in USD with 9 decimals (any value; 0 disables it)
    /// * `bumps` - The PDA bumps for account derivation
    /// # Returns
    /// * `Result<()>` - Ok if the manager is initialized, Err otherwise
    pub fn initialize_usdy_instant_manager(
        &mut self,
        minimum_rwa_price: u128,
        minimum_deposit_usd: u64,
        minimum_redemption_usd: u64,
        bumps: &InitializeUSDYInstantManagerBumps,
    ) -> Result<()> {
        require_eq!(
            self.mint.decimals,
            USDY_DECIMALS,
            OndoError::IncorrectDecimals
        );

        require_keys_eq!(
            self.oracle.load()?.mint,
            self.mint.key(),
            OndoError::InvalidInputMint
        );

        self.usdy_instant_manager
            .set_inner(USDYInstantManagerState {
                mint: self.mint.key(),
                token_program: self.token_program.key(),
                oracle: self.oracle.key(),
                minimum_rwa_price,
                minimum_deposit_usd,
                minimum_redemption_usd,
                mint_fee_bps: 0,
                redemption_fee_bps: 0,
                minting_paused: false,
                redemption_paused: false,
                bump: bumps.usdy_instant_manager,
            });

        emit!(USDYInstantManagerInitialized {
            mint: self.mint.key(),
            decimals: self.mint.decimals,
            token_program: self.token_program.key(),
            oracle: self.oracle.key(),
            minimum_rwa_price,
            minimum_deposit_usd,
            minimum_redemption_usd
        });

        Ok(())
    }
}

/// Configure the USDY instant manager (fees, minimums, price floor) and pause or resume it
/// Requires `ADMIN_ROLE_USDY_MANAGER` role
#[derive(Accounts)]
pub struct USDYInstantManagerAdmin<'info> {
    /// Signer that must hold `AdminRoleUSDYManager`.
    pub authority: Signer<'info>,

    /// `authority`'s `AdminRoleUSDYManager` account.
    ///
    /// # PDA Seeds
    /// - `ADMIN_ROLE_USDY_MANAGER`
    /// - `authority`
    #[account(
        seeds = [RoleType::ADMIN_ROLE_USDY_MANAGER, authority.key().as_ref()],
        bump = authority_role_account.bump,
    )]
    pub authority_role_account: Account<'info, Roles>,

    /// Manager state to update.
    #[account(
        mut,
        seeds = [USDY_INSTANT_MANAGER_STATE_SEED, usdy_instant_manager.mint.as_ref()],
        bump = usdy_instant_manager.bump,
    )]
    pub usdy_instant_manager: Account<'info, USDYInstantManagerState>,
}

impl<'info> USDYInstantManagerAdmin<'info> {
    /// Set the mint and/or redemption fee. `None` leaves a fee unchanged.
    /// # Arguments
    /// * `mint_fee_bps` - The fee on mints, in basis points (at most 10,000), if set
    /// * `redemption_fee_bps` - The fee on redemptions, in basis points (at most 10,000), if set
    /// # Returns
    /// * `Result<()>` - Ok if the fees are set, Err otherwise
    pub fn set_fees(
        &mut self,
        mint_fee_bps: Option<u64>,
        redemption_fee_bps: Option<u64>,
    ) -> Result<()> {
        let usdy = &mut self.usdy_instant_manager;
        let prev_mint_fee = usdy.mint_fee_bps;
        let prev_redeem_fee = usdy.redemption_fee_bps;

        if let Some(mint_fee) = mint_fee_bps {
            require!(mint_fee <= BPS.try_into()?, OndoError::InvalidPercentage);
            usdy.mint_fee_bps = mint_fee;
        }
        if let Some(redeem_fee) = redemption_fee_bps {
            require!(redeem_fee <= BPS.try_into()?, OndoError::InvalidPercentage);
            usdy.redemption_fee_bps = redeem_fee;
        }

        emit!(USDYFeesSet {
            mint: usdy.mint,
            old_mint_bps: prev_mint_fee,
            new_mint_bps: usdy.mint_fee_bps,
            old_redemption_bps: prev_redeem_fee,
            new_redemption_bps: usdy.redemption_fee_bps,
        });

        Ok(())
    }

    /// Sets the minimum deposit and redemption, in USD with 9 decimals. Like
    /// `initialize_usdy_instant_manager` and EVM's `setMinimumDepositAmount` /
    /// `setMinimumRedemptionAmount`, any value is accepted: zero disables the minimum
    /// (zero-amount trades are still rejected by the quotes). `None` leaves a minimum unchanged.
    /// # Arguments
    /// * `minimum_deposit_usd` - The smallest deposit accepted, in USD with 9 decimals, if set
    /// * `minimum_redemption_usd` - The smallest redemption accepted, in USD with 9 decimals, if set
    /// # Returns
    /// * `Result<()>` - Ok if the minimums are set, Err otherwise
    pub fn set_minimums(
        &mut self,
        minimum_deposit_usd: Option<u64>,
        minimum_redemption_usd: Option<u64>,
    ) -> Result<()> {
        let usdy = &mut self.usdy_instant_manager;
        let prev_min_deposit = usdy.minimum_deposit_usd;
        let prev_min_redeem = usdy.minimum_redemption_usd;

        if let Some(min_deposit) = minimum_deposit_usd {
            usdy.minimum_deposit_usd = min_deposit;
        }
        if let Some(min_redeem) = minimum_redemption_usd {
            usdy.minimum_redemption_usd = min_redeem;
        }

        emit!(USDYMinimumsSet {
            mint: usdy.mint,
            old_deposit: prev_min_deposit,
            new_deposit: usdy.minimum_deposit_usd,
            old_redemption: prev_min_redeem,
            new_redemption: usdy.minimum_redemption_usd,
        });

        Ok(())
    }

    /// Sets the price floor below which mints and redemptions are refused. Like
    /// `initialize_usdy_instant_manager` and EVM's `setMinimumRwaPrice`, any value
    /// is accepted: zero disables the floor.
    /// # Arguments
    /// * `minimum_rwa_price` - The new price floor, in USD with 18 decimals
    /// # Returns
    /// * `Result<()>` - Ok if the floor is set, Err otherwise
    pub fn set_minimum_rwa_price(&mut self, minimum_rwa_price: u128) -> Result<()> {
        let usdy = &mut self.usdy_instant_manager;
        let prev_minimum_rwa_price = usdy.minimum_rwa_price;
        usdy.minimum_rwa_price = minimum_rwa_price;

        emit!(USDYMinimumRwaPriceSet {
            mint: usdy.mint,
            old_minimum_rwa_price: prev_minimum_rwa_price,
            new_minimum_rwa_price: usdy.minimum_rwa_price,
        });

        Ok(())
    }

    /// Pause or resume minting and/or redemption. `None` leaves a direction unchanged.
    /// # Arguments
    /// * `minting_paused` - Whether `usdy_mint` is paused, if set
    /// * `redemption_paused` - Whether `usdy_redeem` is paused, if set
    /// # Returns
    /// * `Result<()>` - Ok if the flags are set, Err otherwise
    pub fn set_pause(
        &mut self,
        minting_paused: Option<bool>,
        redemption_paused: Option<bool>,
    ) -> Result<()> {
        let usdy = &mut self.usdy_instant_manager;
        let prev_minting_paused = usdy.minting_paused;
        let prev_redemption_paused = usdy.redemption_paused;

        if let Some(paused) = minting_paused {
            usdy.minting_paused = paused;
        };
        if let Some(paused) = redemption_paused {
            usdy.redemption_paused = paused;
        }

        emit!(USDYPauseSet {
            mint: usdy.mint,
            minting_paused: usdy.minting_paused,
            redemption_paused: usdy.redemption_paused,
            pauser: self.authority.key(),
            old_minting_paused: prev_minting_paused,
            old_redemption_paused: prev_redemption_paused,
        });

        Ok(())
    }
}

/// Pause mints or redemptions.
/// Requires `PAUSER_ROLE_USDY_MANAGER` role.
#[derive(Accounts)]
pub struct USDYInstantManagerPauser<'info> {
    /// The account with the authority to pause
    pub authority: Signer<'info>,

    /// `authority`'s `PauserRoleUSDYManager` account.
    ///
    /// # PDA Seeds
    /// - `PAUSER_ROLE_USDY_MANAGER`
    /// - `authority`
    #[account(
        seeds = [RoleType::PAUSER_ROLE_USDY_MANAGER, authority.key().as_ref()],
        bump = authority_role_account.bump
    )]
    pub authority_role_account: Account<'info, Roles>,

    /// Manager state to pause.
    #[account(
        mut,
        seeds = [USDY_INSTANT_MANAGER_STATE_SEED, usdy_instant_manager.mint.as_ref()],
        bump = usdy_instant_manager.bump
    )]
    pub usdy_instant_manager: Account<'info, USDYInstantManagerState>,
}

impl<'info> USDYInstantManagerPauser<'info> {
    /// Pause `usdy_mint`. Only `AdminRoleUSDYManager` can resume it.
    pub fn pause_minting(&mut self) -> Result<()> {
        let prev_minting_paused = self.usdy_instant_manager.minting_paused;
        self.usdy_instant_manager.minting_paused = true;

        emit!(USDYPauseSet {
            mint: self.usdy_instant_manager.mint,
            minting_paused: self.usdy_instant_manager.minting_paused,
            redemption_paused: self.usdy_instant_manager.redemption_paused,
            pauser: self.authority.key(),
            old_minting_paused: prev_minting_paused,
            old_redemption_paused: self.usdy_instant_manager.redemption_paused,
        });

        Ok(())
    }

    /// Pause `usdy_redeem`. Only `AdminRoleUSDYManager` can resume it.
    pub fn pause_redemption(&mut self) -> Result<()> {
        let prev_redemption_paused = self.usdy_instant_manager.redemption_paused;
        self.usdy_instant_manager.redemption_paused = true;

        emit!(USDYPauseSet {
            mint: self.usdy_instant_manager.mint,
            minting_paused: self.usdy_instant_manager.minting_paused,
            redemption_paused: self.usdy_instant_manager.redemption_paused,
            pauser: self.authority.key(),
            old_minting_paused: self.usdy_instant_manager.minting_paused,
            old_redemption_paused: prev_redemption_paused,
        });

        Ok(())
    }
}

/// Grant `PauserRoleUSDYManager` using `AdminRoleUSDYManager`.
/// Creates the role PDA and emits `RoleGranted`.
#[derive(Accounts)]
#[instruction(role: RoleType, user: Pubkey)]
pub struct USDYInstantManagerGrantRole<'info> {
    /// Pays rent for `role_to_grant`.
    #[account(mut)]
    pub payer: Signer<'info>,

    /// Signer that must hold `AdminRoleUSDYManager`.
    pub authority: Signer<'info>,

    /// `authority`'s `AdminRoleUSDYManager` account.
    ///
    /// # PDA Seeds
    /// - `ADMIN_ROLE_USDY_MANAGER`
    /// - `authority`
    #[account(
        seeds = [RoleType::ADMIN_ROLE_USDY_MANAGER, authority.key().as_ref()],
        bump = authority_role_account.bump
    )]
    pub authority_role_account: Account<'info, Roles>,

    /// Role account created for `user`. Only `PauserRoleUSDYManager` can be
    /// granted here.
    ///
    /// # PDA Seeds
    /// - `role.seed()`
    /// - `user`
    #[account(
        init,
        payer = payer,
        space = Roles::INIT_SPACE,
        constraint = role == RoleType::PauserRoleUSDYManager @ OndoError::InvalidRoleType,
        seeds = [role.seed(), user.as_ref()],
        bump
    )]
    pub role_to_grant: Account<'info, Roles>,

    /// Used by `init` to create accounts.
    pub system_program: Program<'info, System>,
}

impl<'info> USDYInstantManagerGrantRole<'info> {
    /// Grant a USDY manager role to a user
    /// # Arguments
    /// * `role` - The role to grant (must be `PauserRoleUSDYManager`)
    /// * `user` - The public key of the user to grant the role to
    /// * `bumps` - The PDA bumps for account derivation
    /// # Returns
    /// * `Result<()>` - Ok if the role is successfully granted, Err otherwise
    pub fn grant_usdy_manager_role(
        &mut self,
        role: RoleType,
        user: Pubkey,
        bumps: &USDYInstantManagerGrantRoleBumps,
    ) -> Result<()> {
        self.role_to_grant.address = user;
        self.role_to_grant.role = role;
        self.role_to_grant.bump = bumps.role_to_grant;

        emit!(RoleGranted {
            role,
            grantee: user,
            granter: self.authority.key()
        });

        Ok(())
    }
}

/// Revoke `PauserRoleUSDYManager` using `AdminRoleUSDYManager`.
/// Closes the role PDA, refunds its rent to `recipient`, and emits `RoleRevoked`.
#[derive(Accounts)]
pub struct USDYInstantManagerRevokeRole<'info> {
    /// Signer that must hold `AdminRoleUSDYManager`.
    pub authority: Signer<'info>,

    /// `authority`'s `AdminRoleUSDYManager` account.
    ///
    /// # PDA Seeds
    /// - `ADMIN_ROLE_USDY_MANAGER`
    /// - `authority`
    #[account(
        seeds = [RoleType::ADMIN_ROLE_USDY_MANAGER, authority.key().as_ref()],
        bump = authority_role_account.bump
    )]
    pub authority_role_account: Account<'info, Roles>,

    /// `PauserRoleUSDYManager` account to close.
    #[account(
        mut,
        close = recipient,
        constraint = target_role.role == RoleType::PauserRoleUSDYManager
            @ OndoError::InvalidRoleType,
        seeds = [
            target_role.role.seed(),
            target_role.address.as_ref(),
        ],
        bump = target_role.bump
    )]
    pub target_role: Account<'info, Roles>,

    /// Receives `target_role`'s rent.
    #[account(mut)]
    pub recipient: SystemAccount<'info>,
}

impl<'info> USDYInstantManagerRevokeRole<'info> {
    /// Emit `RoleRevoked`; the `close` constraint closes the role account.
    pub fn revoke_usdy_manager_role(&self) -> Result<()> {
        emit!(RoleRevoked {
            role: self.target_role.role,
            grantee: self.target_role.address,
            revoker: self.authority.key()
        });

        Ok(())
    }
}
