use anchor_lang::prelude::*;

#[error_code]
pub enum OracleError {
    #[msg("Incorrect authority address")]
    WrongAuthority,
    #[msg("Incorrect role")]
    WrongRole,
    #[msg("Rate times elapsed exceeds the supported exponent range")]
    ExponentInputTooLarge,
    #[msg("More than `u32::MAX` seconds since the last sync")]
    ElapsedTooLarge,
    #[msg("Math invariant violated")]
    MathInvariantViolated,
    #[msg("Price times index exceeds u128")]
    PriceOverflow,
    #[msg("Price cannot be changed before the minimum window has elapsed")]
    PriceChangeWindowNotPassed,
    #[msg("Yearly rate cannot be changed before minimum window has elapsed")]
    RateChangeWindowNotPassed,
    #[msg("Provided price is too high/low")]
    PriceChangeTooLarge,
    #[msg("Rate change too large")]
    RateChangeTooLarge,
    #[msg("`OracleState.next_rate_start` cannot be set to a time in the past")]
    InvalidStartTime,
    #[msg("Yearly rate does not correspond to the intended APY")]
    IntendedAPYMismatch,
    #[msg("Rate above ceiling")]
    RateAboveCeiling,
    #[msg("Change window must be above zero")]
    InvalidChangeWindow,
    #[msg("Only the admin may change the price or rates while the current yearly rate is zero")]
    ZeroRateAdminOnly,
    #[msg("`OracleState.next_rate_start` cannot be more than a year away")]
    StartTimeTooFar,
    #[msg("Initial price cannot be zero")]
    ZeroInitialPrice,
    #[msg("Price above ceiling")]
    PriceAboveCeiling,
    #[msg("Price cannot be zero")]
    ZeroPrice,
    #[msg("Only the admin may set a zero yearly rate")]
    BoundedZeroRate,
}
