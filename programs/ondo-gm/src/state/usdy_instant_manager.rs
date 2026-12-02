use std::num::NonZeroU128;

use anchor_lang::prelude::*;
use continuous_price_oracle::OracleState;

use crate::{
    constants::{BPS, E12, E6, E9},
    errors::OndoError,
    utils::mul_div_u128,
};

/// USDY Instant Manager State account - tracks per-mint configuration and pause state for
/// USDY instant mints and redemptions, at `[USDY_INSTANT_MANAGER_STATE_SEED, mint]`
#[account]
#[derive(InitSpace)]
pub struct USDYInstantManagerState {
    /// The USDY mint this manager issues and redeems.
    pub mint: Pubkey,
    /// The classic SPL Token program that owns `mint`.
    pub token_program: Pubkey,
    /// The `continuous-price-oracle` `OracleState` that prices `mint`.
    pub oracle: Pubkey,
    /// Price floor, in USD with 18 decimals (the oracle's precision). Mints and
    /// redemptions fail with `RwaPriceTooLow` while the oracle reads below it.
    pub minimum_rwa_price: u128,
    /// Smallest gross deposit `usdy_mint` accepts, in USD with 9 decimals, the
    /// precision `TokenLimit` and `OndoUser` limits use.
    pub minimum_deposit_usd: u64,
    /// Smallest gross redemption `usdy_redeem` accepts, in USD with 9 decimals.
    pub minimum_redemption_usd: u64,
    /// Fee on mints, in basis points of the deposit's USD value.
    pub mint_fee_bps: u64,
    /// Fee on redemptions, in basis points of the redemption's USD value.
    pub redemption_fee_bps: u64,
    /// True if `usdy_mint` is paused. Set by `PauserRoleUSDYManager` or
    /// `AdminRoleUSDYManager`; cleared only by the admin.
    pub minting_paused: bool,
    /// True if `usdy_redeem` is paused. Set and cleared like `minting_paused`.
    pub redemption_paused: bool,
    /// Bump used to derive this account's PDA. Stored so it needn't be
    /// recalculated.
    pub bump: u8,
}

impl USDYInstantManagerState {
    /// Prices USDY by evaluating the oracle account in this program rather than by
    /// CPI. `OracleState`'s layout and `get_price`'s math are compiled in from the
    /// `continuous-price-oracle` crate, so:
    /// - a change to the oracle's pricing math reaches USDY only when `ondo-gm` is
    ///   rebuilt against it and redeployed. Upgrade the two programs in lockstep.
    /// - the layout is frozen public ABI, read directly by third-party programs too.
    ///   Changing it means a new oracle program, not an upgrade.
    #[inline(always)]
    pub fn read_price(
        &self,
        oracle: &AccountLoader<'_, OracleState>,
        now: i64,
    ) -> Result<NonZeroU128> {
        let oracle = oracle.load()?;
        require_keys_eq!(oracle.mint, self.mint, OndoError::InvalidInputMint);

        // Oracle error codes collide with `OndoError`'s under this program's ID.
        let oracle_price = oracle.get_price(now).map_err(|err| {
            msg!("USDY oracle read failed: {}", err);
            error!(OndoError::OracleReadFailed)
        })?;
        let price =
            NonZeroU128::new(oracle_price).ok_or_else(|| error!(OndoError::InvalidPrice))?;
        require_gte!(
            price.get(),
            self.minimum_rwa_price,
            OndoError::RwaPriceTooLow
        );

        Ok(price)
    }

    /// Prices a USDC deposit into USDY at `price`, treating USDC as $1. The fee is
    /// taken in USD before conversion, and the USDY out rounds down.
    #[inline(always)]
    pub fn quote_mint(&self, deposit: u64, price: NonZeroU128) -> Result<MintQuote> {
        require_gt!(deposit, 0, OndoError::InvalidAmount);

        let deposit_value_usd = u128::from(deposit)
            .checked_mul(E12)
            .ok_or(OndoError::MathOverflow)?;

        let fee_usd = calculate_fee(deposit_value_usd, self.mint_fee_bps)?;

        let net_usd = deposit_value_usd
            .checked_sub(fee_usd)
            .ok_or(OndoError::MathOverflow)?;

        let usdy_out = to_token_amount(mul_div_u128(net_usd, E6, price.get(), false)?)?;

        Ok(MintQuote {
            deposit_value_usd,
            fee_usd,
            usdy_out,
        })
    }

    /// Prices a USDY redemption into USDC at `price`, treating USDC as $1. The fee
    /// is taken in USD before conversion, and the USDC out rounds down.
    #[inline(always)]
    pub fn quote_redeem(&self, usdy: u64, price: NonZeroU128) -> Result<RedemptionQuote> {
        require_gt!(usdy, 0, OndoError::InvalidAmount);

        let redemption_value_usd = mul_div_u128(u128::from(usdy), price.get(), E6, false)?;

        let fee_usd = calculate_fee(redemption_value_usd, self.redemption_fee_bps)?;

        let net_usd = redemption_value_usd
            .checked_sub(fee_usd)
            .ok_or(OndoError::MathOverflow)?;

        let net_usdc = to_token_amount(net_usd / E12)?;

        // The payout's rounding residue stays in the vault alongside the fee, so
        // the USDC kept back is measured against the gross value in base units
        // rather than derived from `fee_usd` alone. It is zero when there is no
        // fee, so it skips `to_token_amount`'s non-zero check.
        let retained_usdc = u64::try_from(redemption_value_usd / E12 - u128::from(net_usdc))
            .map_err(|_| error!(OndoError::MathOverflow))?;

        Ok(RedemptionQuote {
            redemption_value_usd,
            fee_usd,
            net_usdc,
            retained_usdc,
        })
    }
}

/// The result of `quote_mint`.
#[derive(Debug)]
pub struct MintQuote {
    /// Gross USD value of the deposit, with 18 decimals.
    pub deposit_value_usd: u128,
    /// Fee on the deposit, in USD with 18 decimals.
    pub fee_usd: u128,
    /// USDY to mint, in base units.
    pub usdy_out: u64,
}

/// The result of `quote_redeem`.
#[derive(Debug)]
pub struct RedemptionQuote {
    /// Gross USD value of the redemption, with 18 decimals.
    pub redemption_value_usd: u128,
    /// Fee on the redemption, in USD with 18 decimals.
    pub fee_usd: u128,
    /// USDC to pay out after the fee, in base units.
    pub net_usdc: u64,
    /// USDC kept back by the vault, in base units: the gross value in base
    /// units less `net_usdc`, so the fee with the payout's rounding folded in.
    pub retained_usdc: u64,
}

#[inline(always)]
fn calculate_fee(usd_value: u128, fee_bps: u64) -> Result<u128> {
    require!(u128::from(fee_bps) <= BPS, OndoError::InvalidFee);

    mul_div_u128(usd_value, u128::from(fee_bps), BPS, true)
}

/// Converts an 18dp USD value into the 9dp USD notional that `TokenLimit` and
/// `OndoUser` limits are configured in, rounded up as the GM and portfolio
/// managers do, so a USDY trade is charged the same units as theirs.
#[inline(always)]
pub fn to_limit_amount(usd_value: u128) -> Result<u64> {
    u64::try_from(usd_value.div_ceil(E9)).map_err(|_| error!(OndoError::MathOverflow))
}

#[inline(always)]
fn to_token_amount(amount: u128) -> Result<u64> {
    let amount = u64::try_from(amount).map_err(|_| error!(OndoError::MathOverflow))?;
    require_gt!(amount, 0, OndoError::ZeroOutput);

    Ok(amount)
}
