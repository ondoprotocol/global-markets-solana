use crate::errors::OracleError;

/// `1e12` == 1.0. Mirrors `ContinuousIndexingMath.EXP_SCALED_ONE`.
pub const EXP_SCALED_ONE: u64 = 1_000_000_000_000;

/// Mirrors `ContinuousIndexingMath.SECONDS_PER_YEAR`.
pub const SECONDS_PER_YEAR: u32 = 31_536_000;

/// Largest `x` accepted by [`exponent`].
///
/// This is an arithmetic limit, not an accuracy limit. The Pade approximant falls
/// increasingly below `e^x` as `x` grows, and that shortfall is permanent: once a sync
/// stores the price, syncing again does not restore it.
///
/// | `x` | 1 | 2 | 3 | 4 | 5 |
/// |-----|---|---|---|---|---|
/// | shortfall vs `e^x` | 0.000004% | 0.0023% | 0.10% | 1.6% | 13.3% |
///
/// To keep the shortfall within a tolerance, keep `rate * gap` below the `x` where it
/// crosses that tolerance: `x ~= 2.35e12` for 1 bp. The longest acceptable gap between
/// anchor moves is then `2.35e12 / rate` years, which is 4.7 years at [`MAX_YEARLY_RATE`]
/// and 47 years at 5%.
pub const MAX_EXPONENT_INPUT: u128 = 5 * 10u128.pow(12);

/// The scalar the Pade terms are carried in (`84e27`) - per the Solidity, the cleanest
/// and largest scalar that avoids intermediate overflow.
const TERM_SCALE: u128 = 84 * 10u128.pow(27);

/// The longest gap, at [`MAX_YEARLY_RATE`], after which a sync still succeeds. It bounds
/// liveness, not accuracy: at this gap the price accrues 13.3% less than `e^rt` (see
/// [`MAX_EXPONENT_INPUT`]).
pub const TOLERATED_SYNC_GAP_SECS: u128 = 10 * 365 * 24 * 60 * 60;

pub const MAX_YEARLY_RATE: u64 =
    (MAX_EXPONENT_INPUT * SECONDS_PER_YEAR as u128 / TOLERATED_SYNC_GAP_SECS) as u64;

/// Largest price `initialize` and `set_price_now` accept: 1,000,000.0 at 18 decimals.
///
/// `get_price` multiplies the price by an index of up to `exponent(MAX_EXPONENT_INPUT)`
/// (about 128.6e12, the Pade value, not `e^5`), which overflows `u128` for prices above about
/// 2.65e24. A price written above that would fail every sync, and with it every instruction
/// that syncs first, including `set_price_now_admin`, the one that could have corrected it.
pub const MAX_PRICE: u128 = 1_000_000 * 10u128.pow(18);

/// `floor(n * 1e12 / d)`, exactly, without 256-bit arithmetic.
#[inline(always)]
fn mul_1e12_div(n: u128, d: u128) -> Result<u128, OracleError> {
    const E6: u128 = 1_000_000;

    if d == 0 {
        return Err(OracleError::MathInvariantViolated);
    }

    let scaled = n
        .checked_mul(E6)
        .ok_or(OracleError::MathInvariantViolated)?;
    let (q, r) = (scaled / d, scaled % d);
    let lo = r
        .checked_mul(E6)
        .ok_or(OracleError::MathInvariantViolated)?
        / d;

    q.checked_mul(E6)
        .and_then(|hi| hi.checked_add(lo))
        .ok_or(OracleError::MathInvariantViolated)
}

/// `y = e^x` via the R(4,4) Pade approximant, direct transcription of
/// `ContinuousIndexingMath.exponent`. Input and output are both scaled by `1e12`.
#[inline(always)]
pub fn exponent(x: u128) -> Result<u64, OracleError> {
    if x > MAX_EXPONENT_INPUT {
        return Err(OracleError::ExponentInputTooLarge);
    }
    if x == 0 {
        return Ok(EXP_SCALED_ONE);
    }

    // safe after domain check: x <= 5e12
    let x = x as u64;
    let x2 = (x as u128) * (x as u128);

    // use native arithmetic when the square fits.
    // across the full domain, x^2 / 1e9 fits in u64.
    let x2_e9 = if x < u32::MAX as u64 {
        (x * x) / 1_000_000_000
    } else {
        (x2 / 1_000_000_000) as u64
    };

    let x2_e11 = (x2_e9 / 100) as u128;

    let additive_terms = TERM_SCALE + 9_000 * x2 + (x2_e11 / 2) * x2_e11;
    let different_terms = (x as u128) * ((42 * 10u64.pow(15) + x2_e9) as u128);
    let denominator = additive_terms
        .checked_sub(different_terms)
        .ok_or(OracleError::MathInvariantViolated)?;

    // (A + D) / (A - D) = 1 + 2D / (A - D)
    // use the simpler quotient when its scaled numerator fits.
    let y = match different_terms.checked_mul(2 * EXP_SCALED_ONE as u128) {
        Some(scaled) => EXP_SCALED_ONE as u128 + scaled / denominator,
        None => mul_1e12_div(additive_terms + different_terms, denominator)?,
    };

    u64::try_from(y).map_err(|_| OracleError::MathInvariantViolated)
}

pub fn get_continuous_index(yearly_rate: u64, time: u32) -> Result<u64, OracleError> {
    let x = if time == SECONDS_PER_YEAR {
        // exact cancellation
        yearly_rate as u128
    } else if let Some(product) = yearly_rate.checked_mul(time as u64) {
        // native-width fast path
        (product / SECONDS_PER_YEAR as u64) as u128
    } else {
        // larger rates/intervals
        (yearly_rate as u128 * time as u128) / SECONDS_PER_YEAR as u128
    };

    exponent(x)
}

/// Seconds from `anchor` to `now`, clamped at zero.
///
/// A Solana validator clock is not monotonic across forks, so `now` can legitimately
/// precede the stored anchor. Treating that as zero elapsed makes the read a noop;
/// erroring instead would fail every consumer's price read for the duration of the skew.
#[inline(always)]
pub fn elapsed(anchor: i64, now: i64) -> Result<u32, OracleError> {
    let d = now.saturating_sub(anchor);
    if d <= 0 {
        return Ok(0);
    }

    u32::try_from(d).map_err(|_| OracleError::ElapsedTooLarge)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ==============================================================================
    // Independent references
    // ==============================================================================
    //
    // Everything below is deliberately computed a *different* way from `math.rs`.
    // A test that re-derives a result the way the implementation does only proves
    // the code is self-consistent; these helpers use full-width arithmetic and a
    // schoolbook 256-bit divide so that a narrowing or fast-path mistake in the
    // optimized code shows up as a disagreement rather than as a shared error.

    const MASK64: u128 = u64::MAX as u128;

    /// 256-bit product of two `u128`s, returned as `(high, low)`.
    fn mul_wide(a: u128, b: u128) -> (u128, u128) {
        let (al, ah) = (a & MASK64, a >> 64);
        let (bl, bh) = (b & MASK64, b >> 64);

        let mut lo = al * bl;
        let mut hi = ah * bh;

        for cross in [al * bh, ah * bl] {
            let (sum, carry) = lo.overflowing_add(cross << 64);
            lo = sum;
            hi += (cross >> 64) + u128::from(carry);
        }

        (hi, lo)
    }

    /// `floor((hi * 2^128 + lo) / d)`, or `None` when the quotient exceeds `u128`.
    ///
    /// Restoring binary long division: one bit at a time, so it shares no structure
    /// with `mul_1e12_div`'s two-step decomposition. `rem << 1` can need a 129th
    /// bit, hence the explicit carry.
    fn div_wide(hi: u128, lo: u128, d: u128) -> Option<u128> {
        if d == 0 || hi >= d {
            return None;
        }

        let mut rem = hi;
        let mut quo = 0u128;
        for i in (0..128).rev() {
            let carry = rem >> 127;
            let shifted = (rem << 1) | ((lo >> i) & 1);
            quo <<= 1;
            if carry == 1 || shifted >= d {
                quo |= 1;
                rem = shifted.wrapping_sub(d);
            } else {
                rem = shifted;
            }
        }
        Some(quo)
    }

    /// `floor(n * 1e12 / d)` computed in 256 bits. The oracle avoids 256-bit
    /// arithmetic for CU reasons; the test does not have to.
    fn reference_mul_1e12_div(n: u128, d: u128) -> Option<u128> {
        let (hi, lo) = mul_wide(n, EXP_SCALED_ONE as u128);
        div_wide(hi, lo, d)
    }

    /// The Pade numerator/denominator pair, in full `u128` width with no narrowing.
    ///
    /// `exponent` narrows `x`, `x^2 / 1e9` and `42e15 + x^2/1e9` to `u64` and
    /// reaches `x^2 / 1e11` as `(x^2 / 1e9) / 100`. Here `x^2 / 1e11` is taken
    /// directly, which states the `floor(floor(v/a)/b) == floor(v/(a*b))`
    /// identity as an assertion rather than assuming it.
    fn reference_terms(x: u128) -> (u128, u128) {
        let x2 = x * x;
        let additive = TERM_SCALE + 9_000 * x2 + (x2 / 200_000_000_000) * (x2 / 100_000_000_000);
        let different = x * (42_000_000_000_000_000 + x2 / 1_000_000_000);
        (additive, different)
    }

    /// `e^x` as a single `floor((A + D) * 1e12 / (A - D))`.
    ///
    /// `exponent` prefers the algebraically equal `1e12 + floor(2D * 1e12 / (A - D))`
    /// whenever the scaled numerator fits. Evaluating the other form keeps this
    /// reference honest about both arms of that branch.
    fn reference_exponent(x: u128) -> u128 {
        if x == 0 {
            return EXP_SCALED_ONE as u128;
        }
        let (additive, different) = reference_terms(x);
        reference_mul_1e12_div(additive + different, additive - different)
            .expect("reference quotient fits u128 across the exponent domain")
    }

    /// Anchor's `#[error_code]` enum derives `Debug` and `Copy` but not `PartialEq`,
    /// so results are compared through the numeric error code.
    use sha2::{Digest, Sha256};

    fn code<T>(r: Result<T, OracleError>) -> Result<T, u32> {
        r.map_err(u32::from)
    }

    fn hex(bytes: &[u8]) -> String {
        use core::fmt::Write;
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            let _ = write!(s, "{b:02x}");
        }
        s
    }

    // ==============================================================================
    // Solidity parity - the frozen digest
    // ==============================================================================

    /// The exact corpus the Solidity digest was computed over, in order:
    /// five special inputs, a 401-point sweep of `[0, 5e12]`, then 1,000 LCG draws.
    ///
    /// The order and the arithmetic are load-bearing - the digest is over the
    /// concatenation, so any reordering, any change to the LCG constants, and any
    /// change to the modulus produces a different (and meaningless) hash.
    fn corpus_inputs() -> Vec<u128> {
        let mut xs = Vec::with_capacity(1_406);

        xs.extend_from_slice(&[0, 1, 48_790_164_169, 500_000_000_000, 5_000_000_000_000]);

        for i in 0..=400u128 {
            xs.push(MAX_EXPONENT_INPUT * i / 400);
        }

        // Knuth's MMIX LCG, truncated to the exponent domain inclusive of its upper bound.
        let mut seed: u64 = 0x1234_5678;
        for _ in 0..1_000 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            xs.push(u128::from(seed % 5_000_000_000_001));
        }

        xs
    }

    /// The parity contract with `ContinuousIndexingMath`.
    ///
    /// The reference values were produced by executing the actual Solidity library in
    /// Forge; the digest is the only artifact of that run that survives, so it is the
    /// thing that must not move. Every integer truncation point in the Pade expression
    /// is observable here: change a rounding step, a narrowing cast, or a fast-path
    /// boundary and the hash changes even though a spot check of a few inputs would
    /// still look right.
    ///
    /// Outputs are serialized as EVM words - `u64` zero-extended into 32 big-endian
    /// bytes - because that is how the Forge harness emitted them.
    #[test]
    fn exponent_matches_the_frozen_solidity_digest() {
        let inputs = corpus_inputs();
        assert_eq!(inputs.len(), 1_406, "corpus size is part of the digest");

        let mut words = Vec::with_capacity(inputs.len() * 32);
        for x in inputs {
            let y = exponent(x).expect("every corpus input is inside the exponent domain");
            words.extend_from_slice(&[0u8; 24]);
            words.extend_from_slice(&y.to_be_bytes());
        }

        assert_eq!(
            hex(&Sha256::digest(&words)),
            "a5b6dc1d723c42b80dc6ac56ba14cc07207a1c197b444251058ca282d42d3439",
            "exponent no longer matches the Solidity reference"
        );
    }

    // ==============================================================================
    // Boundary neighborhoods
    // ==============================================================================

    /// The last `x` for which `different_terms * 2e12` still fits in `u128`, i.e. the
    /// last input taking the cheap `1e12 + 2D/(A-D)` quotient rather than
    /// `mul_1e12_div`.
    const LAST_SCALED_DIFFERENCE_INPUT: u128 = 4_050_978_975;

    /// Inputs within 64 units of every branch point in `exponent`, clamped to the domain.
    fn boundary_inputs() -> Vec<u128> {
        const CENTERS: [u128; 5] = [
            0,
            1,
            u32::MAX as u128,
            LAST_SCALED_DIFFERENCE_INPUT,
            MAX_EXPONENT_INPUT,
        ];

        let mut xs = Vec::new();
        for center in CENTERS {
            for delta in -64i128..=64 {
                let x = center as i128 + delta;
                if (0..=MAX_EXPONENT_INPUT as i128).contains(&x) {
                    xs.push(x as u128);
                }
            }
        }
        xs.sort_unstable();
        xs.dedup();
        xs
    }

    /// `exponent` has three internal branch points, and each one is a place where an
    /// optimization can be correct on one side and wrong on the other:
    ///
    /// - `x == 0` short-circuits to `1e12`;
    /// - `x < u32::MAX` squares in `u64` instead of `u128`;
    /// - `x <= 4_050_978_975` uses the scaled-difference quotient instead of
    ///   `mul_1e12_div`.
    ///
    /// The corpus above is dense but random; it is not guaranteed to land on either
    /// side of any of these. This walks all three, plus the domain ceiling, against
    /// the full-width reference.
    #[test]
    fn exponent_agrees_with_the_wide_reference_across_every_branch_boundary() {
        let xs = boundary_inputs();
        assert_eq!(
            xs.len(),
            389,
            "the neighborhood set is fixed by the five centers and the +/-64 radius"
        );

        for x in xs {
            let got = exponent(x).unwrap_or_else(|_| panic!("exponent({x}) must be in domain"));
            assert_eq!(
                u128::from(got),
                reference_exponent(x),
                "exponent({x}) disagrees with the full-width reference"
            );
        }
    }

    /// Pins where the scaled-difference fast path actually flips.
    ///
    /// Without this the neighborhood above could silently sit entirely on one side of
    /// the branch - the test would keep passing while covering half of what it claims.
    #[test]
    fn the_scaled_difference_fast_path_flips_where_expected() {
        let scaled = |x: u128| {
            let (_, different) = reference_terms(x);
            different.checked_mul(2 * EXP_SCALED_ONE as u128)
        };

        assert!(
            scaled(LAST_SCALED_DIFFERENCE_INPUT).is_some(),
            "4_050_978_975 must still take the cheap quotient"
        );
        assert!(
            scaled(LAST_SCALED_DIFFERENCE_INPUT + 1).is_none(),
            "4_050_978_976 must fall through to mul_1e12_div"
        );
    }

    /// `e^x` is increasing, so the integer approximation must never step backwards.
    ///
    /// A non-monotone index would let a consumer observe the oracle price fall while
    /// a positive rate is accruing. Truncation makes runs of equal values legitimate;
    /// a decrease never is.
    #[test]
    fn exponent_is_non_decreasing_over_its_domain() {
        let mut previous = 0u64;
        for x in boundary_inputs() {
            let y = exponent(x).unwrap();
            assert!(y >= previous, "exponent({x}) = {y} dipped below {previous}");
            previous = y;
        }

        // A coarse global sweep, so the property is not only checked near the branches.
        let mut previous = 0u64;
        for i in 0..=20_000u128 {
            let x = MAX_EXPONENT_INPUT * i / 20_000;
            let y = exponent(x).unwrap();
            assert!(y >= previous, "exponent({x}) = {y} dipped below {previous}");
            previous = y;
        }
    }

    #[test]
    fn the_price_ceiling_survives_the_largest_index() {
        let max_index = u128::from(exponent(MAX_EXPONENT_INPUT).unwrap());
        assert!(MAX_PRICE.checked_mul(max_index).is_some());
    }

    /// Pins the figures quoted on `MAX_PRICE`: the largest index is the Pade value,
    /// not `e^5`, and the overflow threshold follows from it.
    #[test]
    fn the_largest_index_and_its_overflow_threshold_match_the_docs() {
        let max_index = u128::from(exponent(MAX_EXPONENT_INPUT).unwrap());
        assert_eq!(max_index, 128_619_047_619_047);
        assert_eq!(u128::MAX / max_index, 2_645_660_757_252_773_834_254_243);
    }

    /// `1 - exponent(x) / e^x`. `f64::exp` is accurate to about 1e-16 relative
    /// here, far below the tolerances checked, so it serves as the exact `e^x`.
    fn shortfall(x: u128) -> f64 {
        let pade = exponent(x).unwrap() as f64 / EXP_SCALED_ONE as f64;
        1.0 - pade / (x as f64 / EXP_SCALED_ONE as f64).exp()
    }

    /// Pins the accuracy table and the 1 bp threshold quoted on `MAX_EXPONENT_INPUT`.
    #[test]
    fn the_pade_shortfall_matches_the_documented_table() {
        const ONE: u128 = EXP_SCALED_ONE as u128;

        // (x, documented shortfall in percent, tolerance on that figure)
        #[rustfmt::skip]
        let table = [
            (ONE,     0.000004, 0.0000005),
            (2 * ONE, 0.0023,   0.00005),
            (3 * ONE, 0.10,     0.005),
            (4 * ONE, 1.6,      0.05),
            (5 * ONE, 13.3,     0.05),
        ];
        for (x, percent, tolerance) in table {
            let got = shortfall(x) * 100.0;
            assert!(
                (got - percent).abs() <= tolerance,
                "shortfall at x = {x} is {got}%, documented as {percent}%"
            );
        }

        // The 1 bp crossover sits at x ~= 2.35e12.
        assert!(shortfall(2_340_000_000_000) < 0.0001);
        assert!(shortfall(2_350_000_000_000) > 0.0001);
    }

    #[test]
    fn exponent_of_zero_is_exactly_one() {
        assert_eq!(code(exponent(0)), Ok(EXP_SCALED_ONE));
    }

    /// The domain check is the only thing standing between a large accrual gap and a
    /// Pade denominator that has gone negative, so it must reject at exactly 5e12 + 1.
    #[test]
    fn exponent_rejects_one_past_the_domain_ceiling() {
        assert!(exponent(MAX_EXPONENT_INPUT).is_ok());
        assert_eq!(
            code(exponent(MAX_EXPONENT_INPUT + 1)),
            Err(u32::from(OracleError::ExponentInputTooLarge))
        );
        assert_eq!(
            code(exponent(u128::MAX)),
            Err(u32::from(OracleError::ExponentInputTooLarge))
        );
    }

    // ==============================================================================
    // Rate and gap selection
    // ==============================================================================

    /// The largest gap at which `MAX_YEARLY_RATE * gap` still fits in `u64`.
    const LAST_NATIVE_PRODUCT_GAP: u32 = 36_893_488;

    /// `get_continuous_index` picks between three ways of computing `rate * time / year`,
    /// and the only thing that makes that safe is that all three floor identically.
    ///
    /// The table below holds 34 rate/gap cases. Each one is checked against
    /// the widened product computed here, so a wrong branch selector shows up as a
    /// different `x`, not just a different price.
    #[test]
    fn get_continuous_index_selects_an_equivalent_path_for_every_rate_and_gap() {
        const YEAR: u32 = SECONDS_PER_YEAR;
        const TEN_YEARS: u32 = TOLERATED_SYNC_GAP_SECS as u32;
        const RATE_5PCT: u64 = 48_790_164_169;

        #[rustfmt::skip]
        const CASES: [(u64, u32); 34] = [
            // A zero rate must produce the identity index whatever the gap.
            (0, 0), (0, 1), (0, YEAR), (0, TEN_YEARS),
            // Tiny rates: the quotient floors to zero for most gaps, which is the
            // regime where an off-by-one in the division is invisible in the price.
            (1, 1), (1, YEAR), (1, TEN_YEARS), (1, u32::MAX),
            (2, YEAR), (2, u32::MAX),
            (1_000, 1), (1_000, 86_400), (1_000, YEAR), (1_000, u32::MAX),
            // The representative ~5% fixture used throughout the integration suite.
            (RATE_5PCT, 0), (RATE_5PCT, 1), (RATE_5PCT, 3_600), (RATE_5PCT, 86_400),
            (RATE_5PCT, YEAR), (RATE_5PCT, 2 * YEAR), (RATE_5PCT, TEN_YEARS),
            (RATE_5PCT, LAST_NATIVE_PRODUCT_GAP), (RATE_5PCT, LAST_NATIVE_PRODUCT_GAP + 1),
            // At the ceiling rate the u64 product boundary is reachable, so both sides
            // of it are exercised: the wide fallback is necessary, not a theoretical
            // guard.
            (MAX_YEARLY_RATE, 1), (MAX_YEARLY_RATE, 86_400), (MAX_YEARLY_RATE, YEAR),
            (MAX_YEARLY_RATE, 2 * YEAR),
            (MAX_YEARLY_RATE, LAST_NATIVE_PRODUCT_GAP - 1),
            (MAX_YEARLY_RATE, LAST_NATIVE_PRODUCT_GAP),
            (MAX_YEARLY_RATE, LAST_NATIVE_PRODUCT_GAP + 1),
            (MAX_YEARLY_RATE, LAST_NATIVE_PRODUCT_GAP + 2),
            // The ten-year boundary lands on x == 5e12 exactly; one second more is
            // outside the domain, and u32::MAX seconds is far outside it.
            (MAX_YEARLY_RATE, TEN_YEARS), (MAX_YEARLY_RATE, TEN_YEARS + 1),
            (MAX_YEARLY_RATE, u32::MAX),
        ];

        for (rate, time) in CASES {
            let x = u128::from(rate) * u128::from(time) / u128::from(SECONDS_PER_YEAR);
            assert_eq!(
                code(get_continuous_index(rate, time)),
                code(exponent(x)),
                "get_continuous_index({rate}, {time}) took a path that changed x"
            );
        }
    }

    /// `floor(rate * YEAR / YEAR)` is exactly `rate`, and `get_continuous_index`
    /// shortcuts both operations for that case. The shortcut is on the hot path for
    /// every APY confirmation, so it has to be exact rather than merely close.
    #[test]
    fn the_annual_case_cancels_exactly() {
        for rate in [0, 1, 2, 1_000, 48_790_164_169, MAX_YEARLY_RATE] {
            assert_eq!(
                code(get_continuous_index(rate, SECONDS_PER_YEAR)),
                code(exponent(u128::from(rate))),
                "annual index for rate {rate} must equal exponent(rate)"
            );
        }
    }

    /// Pins the u64 rate/time product threshold.
    ///
    /// If the ceiling rate or the year constant ever changes, this boundary moves and
    /// the two cases above stop straddling anything.
    #[test]
    fn the_native_rate_time_product_overflows_where_expected() {
        assert_eq!(MAX_YEARLY_RATE, 500_000_000_000);
        assert!(MAX_YEARLY_RATE
            .checked_mul(u64::from(LAST_NATIVE_PRODUCT_GAP))
            .is_some());
        assert!(MAX_YEARLY_RATE
            .checked_mul(u64::from(LAST_NATIVE_PRODUCT_GAP + 1))
            .is_none());
        assert!(u64::from(LAST_NATIVE_PRODUCT_GAP) < TOLERATED_SYNC_GAP_SECS as u64);
    }

    /// The ceiling rate is defined so that the worst tolerated gap lands exactly on the
    /// exponent domain ceiling - not one unit inside it, and not one unit past.
    #[test]
    fn the_ceiling_rate_reaches_the_domain_ceiling_at_ten_years() {
        let ten_years = TOLERATED_SYNC_GAP_SECS as u32;
        let x = u128::from(MAX_YEARLY_RATE) * u128::from(ten_years) / u128::from(SECONDS_PER_YEAR);
        assert_eq!(x, MAX_EXPONENT_INPUT);
        assert!(get_continuous_index(MAX_YEARLY_RATE, ten_years).is_ok());
        assert_eq!(
            code(get_continuous_index(MAX_YEARLY_RATE, ten_years + 1)),
            Err(u32::from(OracleError::ExponentInputTooLarge))
        );
    }

    /// One absolute value, so the rate table above is not purely self-referential.
    /// 48_790_164_169 is the rate the integration fixtures use for "5% APY".
    #[test]
    fn apy_for_the_five_percent_fixture_rate() {
        assert_eq!(
            code(get_continuous_index(48_790_164_169, SECONDS_PER_YEAR)),
            Ok(EXP_SCALED_ONE + 49_999_999_999)
        );
        assert_eq!(
            code(get_continuous_index(0, SECONDS_PER_YEAR)),
            Ok(EXP_SCALED_ONE)
        );
    }

    // ==============================================================================
    // mul_1e12_div - adversarial division
    // ==============================================================================

    /// A divisor that makes a high-limb quotient estimate overshoot *and* overflow.
    ///
    /// A `div_rem` helper with a one-step estimate `q = nh / dh` can exceed the true
    /// quotient by one, with `q * d` wrapping past `u128` when it does; the correction
    /// subtracts `d` from the wrapped product. That helper is the V2 variant and is
    /// *not* in this tree, which uses ordinary division. The operands are kept anyway,
    /// because they are exactly the inputs that would go wrong if V2 is ever adopted.
    ///
    /// Construction: with `dh = 2^32 + 1` and `dl = 2^32 + 2`, the largest numerator
    /// `mul_1e12_div` accepts has high limb `2^64 - 1`, giving `q = 2^32 - 1`. That
    /// satisfies the `q <= dh` guard, exceeds the true quotient by one, and its
    /// product with `d` is `2^128 + 2^32 - 2`.
    const ESTIMATE_OVERFLOW_DIVISOR: u128 = (4_294_967_297u128 << 64) + 4_294_967_298;

    /// Largest numerator that survives `mul_1e12_div`'s first `checked_mul(1e6)`.
    const LARGEST_ACCEPTED_NUMERATOR: u128 = u128::MAX / 1_000_000;

    #[test]
    fn mul_1e12_div_matches_a_256_bit_reference() {
        // The Pade rows are derived from `reference_terms` rather than written as
        // literals, so they stay tied to the expression actually under test.
        let pade = |x: u128| {
            let (additive, different) = reference_terms(x);
            (additive + different, additive - different)
        };

        // (name, numerator, divisor, expected to succeed)
        #[rustfmt::skip]
        let cases: [(&str, u128, u128, bool); 21] = [
            ("zero numerator, unit divisor", 0, 1, true),
            ("zero numerator, maximal divisor", 0, u128::MAX, true),
            ("identity", 1, 1, true),
            ("small divisor with a repeating quotient", 3, 7, true),
            ("divisor cancels the scale exactly", 1, EXP_SCALED_ONE as u128, true),
            ("quotient floors to zero", 1, 2 * EXP_SCALED_ONE as u128, true),
            // Limb boundaries: 2^64 is where the reference's schoolbook multiply
            // carries, and where a 64-bit-limb implementation would change shape.
            ("2^64 over 2^64", 1u128 << 64, 1u128 << 64, true),
            ("just below 2^64", (1u128 << 64) - 1, 1u128 << 64, true),
            ("straddling 2^64", (1u128 << 64) + 1, (1u128 << 64) - 1, true),
            ("2^96 over a 2^64 neighbor", 1u128 << 96, (1u128 << 64) + 1, true),
            ("estimated-product overflow", LARGEST_ACCEPTED_NUMERATOR, ESTIMATE_OVERFLOW_DIVISOR, true),
            ("largest accepted numerator, 1e12 divisor", LARGEST_ACCEPTED_NUMERATOR, EXP_SCALED_ONE as u128, true),
            // The real call site: the Pade operands at and around the point where
            // `exponent` stops using the scaled-difference quotient.
            ("pade operands at the domain ceiling", pade(MAX_EXPONENT_INPUT).0, pade(MAX_EXPONENT_INPUT).1, true),
            ("pade operands one below the ceiling", pade(MAX_EXPONENT_INPUT - 1).0, pade(MAX_EXPONENT_INPUT - 1).1, true),
            ("pade operands just past the fast path", pade(LAST_SCALED_DIFFERENCE_INPUT + 1).0, pade(LAST_SCALED_DIFFERENCE_INPUT + 1).1, true),
            // Documented refusals. `mul_1e12_div` is private and its callers stay well
            // inside these limits; the cases pin that it errors rather than wraps.
            ("zero divisor", 1, 0, false),
            ("u128::MAX numerator", u128::MAX, 1, false),
            ("u128::MAX over itself", u128::MAX, u128::MAX, false),
            // Exact answer is 999_999 and would fit easily, but `r * 1e6` overflows
            // first. A real limitation, unreachable from the Pade denominator.
            ("maximal divisor forces a remainder overflow", LARGEST_ACCEPTED_NUMERATOR, u128::MAX, false),
            ("high-limb-only divisor forces a remainder overflow", LARGEST_ACCEPTED_NUMERATOR, 1u128 << 127, false),
            // Exact answer genuinely exceeds u128 here.
            ("largest accepted numerator, divisor 3", LARGEST_ACCEPTED_NUMERATOR, 3, false),
        ];

        for (name, n, d, expect_ok) in cases {
            let got = mul_1e12_div(n, d);
            if expect_ok {
                let want = reference_mul_1e12_div(n, d)
                    .unwrap_or_else(|| panic!("{name}: reference must be representable"));
                assert_eq!(
                    code(got),
                    Ok(want),
                    "{name}: floor({n} * 1e12 / {d}) mismatched the 256-bit reference"
                );
            } else {
                assert_eq!(
                    code(got),
                    Err(u32::from(OracleError::MathInvariantViolated)),
                    "{name}: must refuse rather than wrap"
                );
            }
        }
    }

    /// The estimate-overflow operands, spelled out.
    ///
    /// Kept separate from the table because the whole point is the specific shape of
    /// the numbers: if a future edit perturbs any of them the case silently stops
    /// exercising the correction path, and only an explicit assertion notices.
    #[test]
    fn the_estimate_overflow_case_really_does_overflow_the_estimate() {
        let n = LARGEST_ACCEPTED_NUMERATOR;
        let d = ESTIMATE_OVERFLOW_DIVISOR;
        let scaled = n * 1_000_000;

        let (nh, dh) = ((scaled >> 64) as u64, (d >> 64) as u64);
        assert_eq!(nh, u64::MAX, "numerator must fill its high limb");

        let estimate = u128::from(nh / dh);
        assert!(
            estimate <= u128::from(dh),
            "the V2 guard must admit this estimate"
        );
        assert!(
            estimate.checked_mul(d).is_none(),
            "the estimated product must overflow u128"
        );
        assert_eq!(
            estimate,
            scaled / d + 1,
            "the estimate must overshoot by one"
        );

        assert_eq!(
            mul_1e12_div(n, d).map_err(u32::from),
            Ok(4_294_967_294_999_999)
        );
    }

    // ==============================================================================
    // elapsed
    // ==============================================================================

    /// `elapsed` clamps rather than errors on a backwards clock; the u32 ceiling is
    /// what keeps `get_continuous_index`'s `time` argument inside its proven bounds.
    #[test]
    fn elapsed_clamps_backwards_and_rejects_beyond_u32() {
        assert_eq!(code(elapsed(1_000, 900)), Ok(0));
        assert_eq!(code(elapsed(1_000, 1_000)), Ok(0));
        assert_eq!(code(elapsed(1_000, 1_001)), Ok(1));
        assert_eq!(code(elapsed(0, i64::from(u32::MAX))), Ok(u32::MAX));
        assert_eq!(
            code(elapsed(0, i64::from(u32::MAX) + 1)),
            Err(u32::from(OracleError::ElapsedTooLarge))
        );
        assert_eq!(code(elapsed(i64::MAX, i64::MIN)), Ok(0));
    }
}
