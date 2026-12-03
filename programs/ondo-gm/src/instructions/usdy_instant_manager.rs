use anchor_lang::prelude::*;
use anchor_lang::solana_program::program::invoke_signed;
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{burn, spl_token, transfer_checked, Burn, Mint, Token, TokenAccount, TransferChecked},
};
use continuous_price_oracle::OracleState;

#[cfg(any(feature = "mainnet", feature = "testnet"))]
use crate::constants::USDC_MINT;
use crate::{
    constants::{
        E9, ONDO_USER_SEED, TOKEN_LIMIT_ACCOUNT_SEED, USDON_MANAGER_STATE_SEED, USDY_DECIMALS,
        USDY_INSTANT_MANAGER_STATE_SEED, USDY_MINT_AUTHORITY_SEED, WHITELIST_SEED,
    },
    errors::OndoError,
    events::{USDYMint, USDYRedemption},
    instructions::usdc_oracle_sanity_check,
    state::{
        to_limit_amount, OndoUser, TokenLimit, USDYInstantManagerState, USDonManagerState,
        Whitelist,
    },
};

/// Mint USDY with USDC (`usdy_mint`) or redeem it for USDC (`usdy_redeem`) at the oracle price.
/// Requires a whitelisted `user`; no role.
#[event_cpi]
#[derive(Accounts)]
pub struct USDYInstantManager<'info> {
    /// The whitelisted trader. Pays rent for `ondo_user` on its first trade.
    #[account(mut)]
    pub user: Signer<'info>,

    /// The USDY mint. Minted to on `usdy_mint`, burned from on `usdy_redeem`.
    #[account(
        mut,
        mint::decimals = USDY_DECIMALS,
        constraint = mint.key() != usdc_mint.key() @ OndoError::InvalidInputMint
    )]
    pub mint: Box<Account<'info, Mint>>,

    /// USDY's live mint authority: the Token-program multisig this program's PDA is
    /// a member of. Discovered from the mint rather than pinned as a constant, so
    /// rotating the multisig needs no program upgrade.
    ///
    /// Bound to the mint inside `usdy_mint`, not by a `mint::authority` constraint
    /// here: `usdy_redeem` shares this context, and a constraint would stop
    /// redemptions once the authority is revoked to `None`, which no account can
    /// match.
    /// CHECK: bound to the mint in `usdy_mint`; unused by `usdy_redeem`.
    pub mint_authority: UncheckedAccount<'info>,

    /// This program's member key inside that multisig. It signs the mint CPI; the
    /// Token program checks the membership, so nothing here needs to.
    ///
    /// # PDA Seeds
    /// - `USDY_MINT_AUTHORITY_SEED`
    ///
    /// CHECK: seeds-derived.
    #[account(
        seeds = [USDY_MINT_AUTHORITY_SEED],
        bump
    )]
    pub mint_authority_member: UncheckedAccount<'info>,

    /// `user`'s rate-limit state for `mint`, created on the first trade with the
    /// token's default user limits.
    ///
    /// # PDA Seeds
    /// - `ONDO_USER_SEED`
    /// - `user`
    /// - `mint`
    #[account(
        init_if_needed,
        payer = user,
        space = 8 + OndoUser::INIT_SPACE,
        seeds = [ONDO_USER_SEED, user.key().as_ref(), mint.key().as_ref()],
        bump
    )]
    pub ondo_user: Box<Account<'info, OndoUser>>,

    /// The global rate limit and token-level pause flags for `mint`, shared with
    /// the GM and portfolio managers' controls.
    #[account(
        mut,
        seeds = [TOKEN_LIMIT_ACCOUNT_SEED, mint.key().as_ref()],
        bump = token_limit.bump,
    )]
    pub token_limit: Box<Account<'info, TokenLimit>>,

    /// Fees, minimums, pause flags and the oracle binding for `mint`.
    #[account(
        has_one = mint,
        has_one = oracle,
        has_one = token_program,
        seeds = [
            USDY_INSTANT_MANAGER_STATE_SEED,
            mint.key().as_ref()
        ],
        bump = usdy_instant_manager.bump
    )]
    pub usdy_instant_manager: Box<Account<'info, USDYInstantManagerState>>,

    /// USDY's price source, bound by `usdy_instant_manager.oracle`.
    pub oracle: AccountLoader<'info, OracleState>,

    /// Proves `user` is whitelisted.
    #[account(
        has_one = user,
        seeds = [WHITELIST_SEED, user.key().as_ref()],
        bump
    )]
    pub whitelist: Box<Account<'info, Whitelist>>,

    /// The deposit and payout token. Unpinned in local builds so tests can create
    /// their own.
    #[cfg(not(any(feature = "mainnet", feature = "testnet")))]
    pub usdc_mint: Box<Account<'info, Mint>>,

    /// The deposit and payout token, pinned to `USDC_MINT`.
    #[cfg(any(feature = "mainnet", feature = "testnet"))]
    #[account(
        mint::token_program = token_program,
        constraint = usdc_mint.key() == USDC_MINT
    )]
    pub usdc_mint: Box<Account<'info, Mint>>,

    /// `user`'s USDY associated token account. Receives mints, and redemptions
    /// burn from it.
    #[account(
        mut,
        associated_token::mint = mint,
        associated_token::authority = user,
        associated_token::token_program = token_program,
    )]
    pub user_usdy_ata: Box<Account<'info, TokenAccount>>,

    /// Any USDC token account `user` owns. Pays deposits and receives redemptions.
    #[account(
        mut,
        token::mint = usdc_mint,
        token::authority = user,
    )]
    pub user_usdc_token_account: Box<Account<'info, TokenAccount>>,

    /// The USDon manager's USDC vault, shared with GM, portfolio and USDon. Receives
    /// deposits and pays redemptions.
    #[account(
        mut,
        associated_token::mint = usdc_mint,
        associated_token::authority = usdon_manager,
        associated_token::token_program = token_program,
        constraint = usdc_vault.key() == usdon_manager.usdc_vault
    )]
    pub usdc_vault: Box<Account<'info, TokenAccount>>,

    /// The USDC/USD Pyth price update account
    /// CHECK: Constraint using `has_one` in usdon_manager.
    /// `has_one` ensures that this account matches the expected oracle account stored in the `usdon_manager`.
    pub usdc_price_update: UncheckedAccount<'info>,

    /// Owns `usdc_vault` and signs redemption payouts from it. Also holds the
    /// USDC oracle guard settings.
    ///
    /// # PDA Seeds
    /// - `USDON_MANAGER_STATE_SEED`
    #[account(
        has_one = usdc_price_update,
        seeds = [USDON_MANAGER_STATE_SEED],
        bump = usdon_manager.bump
    )]
    pub usdon_manager: Box<Account<'info, USDonManagerState>>,

    /// The classic SPL Token program, which owns both USDY and USDC.
    pub token_program: Program<'info, Token>,
    /// Resolves the `associated_token` constraints above.
    pub associated_token_program: Program<'info, AssociatedToken>,
    /// Used by `init_if_needed` to create `ondo_user`.
    pub system_program: Program<'info, System>,
}

pub fn usdy_mint(
    ctx: Context<USDYInstantManager>,
    deposit_amount: u64,
    minimum_rwa_received: u64,
    deadline: i64,
) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    require_gte!(deadline, now, OndoError::Expired);

    let USDYInstantManager {
        user,
        mint,
        mint_authority,
        mint_authority_member,
        ondo_user,
        token_limit,
        usdy_instant_manager,
        oracle,
        usdc_mint,
        user_usdy_ata,
        user_usdc_token_account,
        usdc_vault,
        usdc_price_update,
        usdon_manager,
        token_program,
        ..
    } = ctx.accounts;

    // The Token program enforces this binding again inside `mint_to`; checking it
    // here fails with a named error instead of Token's bare `OwnerMismatch`, or
    // `FixedSupply` once the authority has been revoked.
    require!(
        mint.mint_authority == program_option::COption::Some(mint_authority.key()),
        ErrorCode::ConstraintMintMintAuthority
    );

    require!(
        !usdy_instant_manager.minting_paused && !token_limit.minting_paused,
        OndoError::TokenMintingPaused
    );

    let price = usdy_instant_manager.read_price(oracle, now)?;
    let quote = usdy_instant_manager.quote_mint(deposit_amount, price)?;
    let minimum_mint_usd = u128::from(usdy_instant_manager.minimum_deposit_usd)
        .checked_mul(E9)
        .ok_or(OndoError::MathOverflow)?;

    require_gte!(
        quote.deposit_value_usd,
        minimum_mint_usd,
        OndoError::DepositBelowMinimum
    );

    require_gte!(
        quote.usdy_out,
        minimum_rwa_received,
        OndoError::SlippageExceeded
    );

    ondo_user.initialize(
        &user.key(),
        &mint.key(),
        token_limit.default_user_rate_limit,
        token_limit.default_user_limit_window,
        ctx.bumps.ondo_user,
    );
    let rate_limited_amount = to_limit_amount(quote.deposit_value_usd)?;
    ondo_user.check_and_update_limit(rate_limited_amount, now, true)?;
    token_limit.check_and_update_limit(rate_limited_amount, now, true)?;

    // Perform sanity checks on the USDC token
    if usdon_manager.oracle_price_enabled {
        usdc_oracle_sanity_check(usdc_price_update, usdon_manager)?;
    }

    transfer_checked(
        CpiContext::new(
            token_program.to_account_info(),
            TransferChecked {
                from: user_usdc_token_account.to_account_info(),
                mint: usdc_mint.to_account_info(),
                to: usdc_vault.to_account_info(),
                authority: user.to_account_info(),
            },
        ),
        deposit_amount,
        usdc_mint.decimals,
    )?;

    mint_to_as_multisig_member(
        &mint.to_account_info(),
        &user_usdy_ata.to_account_info(),
        &mint_authority.to_account_info(),
        &mint_authority_member.to_account_info(),
        ctx.bumps.mint_authority_member,
        quote.usdy_out,
    )?;

    emit_cpi!(USDYMint {
        mint: mint.key(),
        minter: user.key(),
        rwa_amount: quote.usdy_out,
        deposit_token: usdc_mint.key(),
        deposit_amount,
        deposit_usd_value: quote.deposit_value_usd,
        fee: quote.fee_usd
    });

    Ok(())
}

pub fn usdy_redeem(
    ctx: Context<USDYInstantManager>,
    usdy_amount: u64,
    minimum_usdc_received: u64,
    deadline: i64,
) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    require_gte!(deadline, now, OndoError::Expired);

    let USDYInstantManager {
        user,
        mint,
        ondo_user,
        token_limit,
        usdy_instant_manager,
        oracle,
        usdc_mint,
        user_usdy_ata,
        user_usdc_token_account,
        usdc_vault,
        usdc_price_update,
        usdon_manager,
        token_program,
        ..
    } = ctx.accounts;

    require!(
        !usdy_instant_manager.redemption_paused && !token_limit.redemption_paused,
        OndoError::TokenRedemptionPaused
    );

    let price = usdy_instant_manager.read_price(oracle, now)?;
    let quote = usdy_instant_manager.quote_redeem(usdy_amount, price)?;
    let minimum_redemption_usd = u128::from(usdy_instant_manager.minimum_redemption_usd)
        .checked_mul(E9)
        .ok_or(OndoError::MathOverflow)?;

    require_gte!(
        quote.redemption_value_usd,
        minimum_redemption_usd,
        OndoError::RedemptionBelowMinimum
    );

    require_gte!(
        quote.net_usdc,
        minimum_usdc_received,
        OndoError::SlippageExceeded
    );

    ondo_user.initialize(
        &user.key(),
        &mint.key(),
        token_limit.default_user_rate_limit,
        token_limit.default_user_limit_window,
        ctx.bumps.ondo_user,
    );

    let rate_limited_amount = to_limit_amount(quote.redemption_value_usd)?;
    ondo_user.check_and_update_limit(rate_limited_amount, now, false)?;
    token_limit.check_and_update_limit(rate_limited_amount, now, false)?;

    // Perform sanity checks on the USDC token
    if usdon_manager.oracle_price_enabled {
        usdc_oracle_sanity_check(usdc_price_update, usdon_manager)?;
    }

    burn(
        CpiContext::new(
            token_program.to_account_info(),
            Burn {
                mint: mint.to_account_info(),
                from: user_usdy_ata.to_account_info(),
                authority: user.to_account_info(),
            },
        ),
        usdy_amount,
    )?;

    transfer_checked(
        CpiContext::new_with_signer(
            token_program.to_account_info(),
            TransferChecked {
                from: usdc_vault.to_account_info(),
                mint: usdc_mint.to_account_info(),
                to: user_usdc_token_account.to_account_info(),
                authority: usdon_manager.to_account_info(),
            },
            &[&[USDON_MANAGER_STATE_SEED, &[usdon_manager.bump]]],
        ),
        quote.net_usdc,
        usdc_mint.decimals,
    )?;

    emit_cpi!(USDYRedemption {
        mint: mint.key(),
        redeemer: user.key(),
        rwa_amount: usdy_amount,
        receiving_token: usdc_mint.key(),
        receive_token_amount: quote.net_usdc,
        redemption_usd_value: quote.redemption_value_usd,
        fee: quote.fee_usd,
        retained_token_amount: quote.retained_usdc
    });

    Ok(())
}

// ==============================================================================
// Minting against a multisig mint authority
// ==============================================================================

/// `mint_to` for the case where the mint authority is an SPL Token multisig and
/// this program's PDA is one of its members.
///
/// `anchor_spl::token::mint_to` cannot express this: it hardcodes
/// `signer_pubkeys = &[]`, which builds the single-signer instruction shape. The
/// Token program sees a multisig authority account, takes its `validate_owner`
/// multisig branch, finds no member signers among the accounts that follow the
/// authority, and fails with `MissingRequiredSignature`. So the instruction is
/// built by hand with the member appended as a signer.
fn mint_to_as_multisig_member<'info>(
    mint: &AccountInfo<'info>,
    to: &AccountInfo<'info>,
    multisig: &AccountInfo<'info>,
    member: &AccountInfo<'info>,
    member_bump: u8,
    amount: u64,
) -> Result<()> {
    let ix = spl_token::instruction::mint_to(
        &spl_token::ID,
        mint.key,
        to.key,
        multisig.key,
        &[member.key],
        amount,
    )?;

    invoke_signed(
        &ix,
        &[mint.clone(), to.clone(), multisig.clone(), member.clone()],
        &[&[USDY_MINT_AUTHORITY_SEED, &[member_bump]]],
    )
    .map_err(Into::into)
}
