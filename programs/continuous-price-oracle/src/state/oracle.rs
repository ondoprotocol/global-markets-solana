use anchor_lang::prelude::*;

use crate::{
    errors::OracleError,
    events::{CurrentYearlyRateSet, NextYearlyRateSet, PriceSet},
    math::{elapsed, get_continuous_index, EXP_SCALED_ONE, SECONDS_PER_YEAR},
};

pub const ORACLE_SEED: &[u8] = b"oracle";

#[account(zero_copy)]
#[repr(C)]
#[derive(Default)]
pub struct OracleState {
    pub mint: Pubkey,                       // 32 @ 8
    pub price_stored: [u8; 16],             // 16 @ 40 - u128 LE, 18dp
    pub price_at_next_rate_start: [u8; 16], // 16 @ 56
    pub last_price_stored_ts: i64,          // 8  @ 72
    pub last_price_change_ts: i64,          // 8  @ 80
    pub last_rate_change_ts: i64,           // 8  @ 88
    pub next_rate_start: i64,               // 8  @ 96 - i64::MAX = unset
    pub minimum_change_window: i64,         // 8  @ 104
    pub current_yearly_rate: u64,           // 8  @ 112
    pub next_yearly_rate: u64,              // 8  @ 120
    pub max_rate_change_bps: u64,           // 8  @ 128
    pub max_price_change_bps: u64,          // 8  @ 136
    pub bump: u8,                           // 1  @ 144
    pub _pad: [u8; 7],                      // 7  @ 145
}

impl OracleState {
    pub const LEN: usize = 8 + core::mem::size_of::<Self>();

    /// Every sync emits `PriceSet`, already-current ones included, as EVM's
    /// `_syncRateAndPriceStoredToNow` does, so each instruction that syncs announces the price it
    /// acted on. Together with `initialize`'s, that lets `price_stored` be rebuilt from `PriceSet`
    /// alone. It is emitted before the promotion events, in the EVM order.
    pub fn sync(&mut self, now: i64) -> Result<()> {
        self.sync_inner(now, true)
    }

    /// `sync` without re-deriving the pending start price, for callers that clear or overwrite
    /// it before returning. The re-derivation is work they discard, and near the price ceiling
    /// it can overflow while the current price is still readable, blocking the very instruction
    /// that would remove the schedule. The cache is stale afterwards, so callers must not leave
    /// a pending schedule in place.
    pub fn sync_price(&mut self, now: i64) -> Result<()> {
        self.sync_inner(now, false)
    }

    fn sync_inner(&mut self, now: i64, refresh_next_start: bool) -> Result<()> {
        if now <= self.last_price_stored_ts && now < self.next_rate_start {
            self.emit_price_set();
            return Ok(());
        }

        let price = self.get_price(now)?;
        let promote = now >= self.next_rate_start;
        // Re-derive the start price from the new anchor. Compounding is not exactly
        // associative, so the cache from the old anchor would make the price jump at the
        // start time.
        let at_start = if refresh_next_start && !promote && self.next_rate_start != i64::MAX {
            Some(segment_price(
                price,
                self.current_yearly_rate,
                now,
                self.next_rate_start,
            )?)
        } else {
            None
        };

        self.price_stored = price.to_le_bytes();
        self.last_price_stored_ts = now;
        self.emit_price_set();
        if promote {
            self.promote_next_rate();
        } else if let Some(at_start) = at_start {
            self.price_at_next_rate_start = at_start.to_le_bytes();
        }

        Ok(())
    }

    pub fn get_price(&self, now: i64) -> Result<u128> {
        let (base, rate, anchor) = if now < self.next_rate_start {
            (
                self.price_stored,
                self.current_yearly_rate,
                self.last_price_stored_ts,
            )
        } else {
            (
                self.price_at_next_rate_start,
                self.next_yearly_rate,
                self.next_rate_start,
            )
        };

        let idx = get_continuous_index(rate, elapsed(anchor, now)?)?;

        u128::from_le_bytes(base)
            .checked_mul(idx as u128)
            .ok_or(OracleError::PriceOverflow.into())
            .map(|v| v / EXP_SCALED_ONE as u128)
    }

    pub fn price_from_current_segment(&self, at: i64) -> Result<u128> {
        segment_price(
            u128::from_le_bytes(self.price_stored),
            self.current_yearly_rate,
            self.last_price_stored_ts,
            at,
        )
    }

    pub fn current_apy(&self, now: i64) -> Result<u64> {
        let rate = if now < self.next_rate_start {
            self.current_yearly_rate
        } else {
            self.next_yearly_rate
        };

        Ok(get_continuous_index(rate, SECONDS_PER_YEAR)? - EXP_SCALED_ONE)
    }

    /// A zero rate means the oracle is frozen or waiting on a scheduled start, both states only the
    /// admin may change. Call after the sync, so a schedule whose start has passed is promoted
    /// first and the bounded setter regains access from the start time.
    pub fn require_nonzero_rate(&self) -> Result<()> {
        require_neq!(self.current_yearly_rate, 0, OracleError::ZeroRateAdminOnly);
        Ok(())
    }

    pub fn require_rate_within_bounds(&self, now: i64, new_rate: u64) -> Result<()> {
        require_gte!(
            now.saturating_sub(self.last_rate_change_ts),
            self.minimum_change_window,
            OracleError::RateChangeWindowNotPassed
        );

        // Widened so a large bps bound cannot overflow and block every bounded rate change.
        let limit =
            u128::from(self.current_yearly_rate) * u128::from(self.max_rate_change_bps) / 10_000;

        require!(
            u128::from(new_rate.abs_diff(self.current_yearly_rate)) <= limit,
            OracleError::RateChangeTooLarge
        );

        Ok(())
    }

    pub(crate) fn emit_price_set(&self) {
        emit!(PriceSet {
            mint: self.mint,
            price: u128::from_le_bytes(self.price_stored),
            timestamp: self.last_price_stored_ts,
        });
    }

    /// Makes the scheduled rate current. The event is stamped with the start time, not
    /// `now`: a lazy promotion can run long after the rate actually took effect.
    fn promote_next_rate(&mut self) {
        self.current_yearly_rate = self.next_yearly_rate;
        emit!(CurrentYearlyRateSet {
            mint: self.mint,
            yearly_rate: self.current_yearly_rate,
            start_time: self.next_rate_start,
        });

        self.clear_next_rate();
        emit!(NextYearlyRateSet {
            mint: self.mint,
            yearly_rate: 0,
            start_time: i64::MAX,
        });
    }

    pub(crate) fn clear_next_rate(&mut self) {
        self.next_yearly_rate = 0;
        self.next_rate_start = i64::MAX;
        self.price_at_next_rate_start = 0u128.to_le_bytes();
    }
}

/// The price `base`, anchored at `from`, reaches at `at` under `rate`.
fn segment_price(base: u128, rate: u64, from: i64, at: i64) -> Result<u128> {
    let idx = get_continuous_index(rate, elapsed(from, at)?)?;
    let product = base
        .checked_mul(u128::from(idx))
        .ok_or(OracleError::PriceOverflow)?;

    Ok(product / u128::from(EXP_SCALED_ONE))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE_5PCT: u64 = 48_790_164_169;

    #[test]
    fn oracle_state_layout_is_frozen() {
        assert_eq!(core::mem::size_of::<OracleState>(), 144);
        assert_eq!(core::mem::align_of::<OracleState>(), 8);
        let s = OracleState::default();
        let base = &s as *const _ as usize;
        assert_eq!(&s.mint as *const _ as usize - base, 0);
        assert_eq!(&s.price_stored as *const _ as usize - base, 32);
        assert_eq!(&s.price_at_next_rate_start as *const _ as usize - base, 48);
        assert_eq!(&s.last_price_stored_ts as *const _ as usize - base, 64);
        assert_eq!(&s.current_yearly_rate as *const _ as usize - base, 104);
    }

    #[test]
    fn nothing_exceeds_eight_byte_alignment() {
        assert!(core::mem::align_of::<OracleState>() <= 8);
    }

    #[test]
    fn sync_with_a_backwards_block_is_a_noop() {
        let mut s = OracleState {
            price_stored: 1_000_000_000_000_000_000u128.to_le_bytes(),
            price_at_next_rate_start: [0u8; 16],
            last_price_stored_ts: 1_000_000,
            current_yearly_rate: RATE_5PCT,
            next_rate_start: i64::MAX,
            next_yearly_rate: 0,
            ..Default::default()
        };
        s.sync(999_000).unwrap();

        assert_eq!(
            u128::from_le_bytes(s.price_stored),
            1_000_000_000_000_000_000u128,
            "price must not move"
        );
        assert_eq!(
            s.last_price_stored_ts, 1_000_000,
            "anchor must not move backwards"
        );
    }

    /// Compounding over a split interval rounds differently, so a start price cached from the
    /// old anchor can fit while re-deriving it from a later anchor overflows. Callers that drop
    /// the schedule must still be able to sync the current price.
    #[test]
    fn sync_price_skips_a_start_price_refresh_that_overflows() {
        let year = SECONDS_PER_YEAR as i64;
        let rate = crate::math::MAX_YEARLY_RATE;

        // The largest price whose one-year start price still fits.
        let (mut lo, mut hi) = (1u128, u128::MAX);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if segment_price(mid, rate, 0, year).is_ok() {
                lo = mid;
            } else {
                hi = mid;
            }
        }

        let mut s = OracleState {
            price_stored: lo.to_le_bytes(),
            price_at_next_rate_start: segment_price(lo, rate, 0, year).unwrap().to_le_bytes(),
            last_price_stored_ts: 0,
            current_yearly_rate: rate,
            next_rate_start: year,
            next_yearly_rate: 0,
            ..Default::default()
        };

        let now = year / 2;
        assert!(
            s.clone().sync(now).is_err(),
            "full sync must hit the refresh overflow"
        );

        s.sync_price(now).unwrap();
        assert_eq!(
            u128::from_le_bytes(s.price_stored),
            segment_price(lo, rate, 0, now).unwrap()
        );
        assert_eq!(s.last_price_stored_ts, now);
    }

    #[test]
    fn current_apy_reports_the_configured_yield() {
        let s = OracleState {
            price_stored: 1_000_000_000_000_000_000u128.to_le_bytes(),
            price_at_next_rate_start: [0u8; 16],
            last_price_stored_ts: 0,
            current_yearly_rate: RATE_5PCT,
            next_rate_start: i64::MAX,
            next_yearly_rate: 0,
            ..Default::default()
        };
        assert!(s.current_apy(1_000).unwrap().abs_diff(50_000_000_000) < 10);
    }

    #[test]
    fn current_apy_uses_the_next_rate_once_it_has_started() {
        let s = OracleState {
            price_stored: 1_000_000_000_000_000_000u128.to_le_bytes(),
            price_at_next_rate_start: 1_000_000_000_000_000_000u128.to_le_bytes(),
            last_price_stored_ts: 0,
            current_yearly_rate: RATE_5PCT,
            next_rate_start: 500,
            next_yearly_rate: 95_310_179_804,
            ..Default::default()
        };
        assert!(s.current_apy(600).unwrap().abs_diff(100_000_000_000) < 10);
    }
}
