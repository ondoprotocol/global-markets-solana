use anchor_lang::prelude::*;

use crate::errors::OracleError;

pub const ROLE_SEED: &[u8] = b"role";

/// Configure oracles and use the admin price/rate setters that waive operator
/// change bounds and time windows. Granted and revoked by the program upgrade
/// authority.
/// The name describes the intended operator; this program does not implement a timelock.
pub const TIMELOCKED_ADMIN_ROLE: u8 = 0;
/// Persist an oracle's accrued price through `sync`.
/// Granted and revoked by the program upgrade authority.
pub const SYNCER_ROLE: u8 = 1;
/// Update prices/rates within configured bounds and change windows; also clear
/// a scheduled next rate. Refused while the current yearly rate is zero.
/// Granted and revoked by the program upgrade authority.
pub const ORACLE_SETTER_ROLE: u8 = 2;
/// Freeze accrual through `freeze_price`. Does not grant price/rate setter powers.
/// Granted and revoked by the program upgrade authority.
pub const PRICE_FREEZER_ROLE: u8 = 3;

/// Program-wide oracle role at `[ROLE_SEED, [role], authority]`.
/// These accounts belong to the oracle program, separately from GM `Roles` PDAs.
/// The program upgrade authority grants and revokes every role, including
/// `TIMELOCKED_ADMIN_ROLE`. Role IDs and layout are stable.
///
/// Role gates check this account's fields, not its address: Anchor's owner and
/// discriminator checks, plus `authority`/`role` matching the signer and the
/// required role. That is sound only while every `RoleAccount` is written once,
/// by `load_init`, at the PDA its own fields derive, and never mutated
/// afterwards. A `seeds` check would hold even if that broke, but it costs
/// ~1.6k CU per gate, so the invariant is pinned by
/// `role_accounts_are_only_written_at_their_canonical_pda` instead. For the
/// same reason `bump` is never read on-chain; it stays for off-chain derivation
/// and the frozen layout.
#[account(zero_copy)]
#[repr(C)]
#[derive(Default)]
pub struct RoleAccount {
    pub authority: Pubkey, // 32 @ 8
    pub role: u8,          // 1  @ 40
    pub bump: u8,          // 1  @ 41
    pub _pad: [u8; 6],     // 6  @ 42
}

impl RoleAccount {
    pub const LEN: usize = 8 + core::mem::size_of::<Self>();

    /// `Ok(true)` if this account grants `role` to `authority`, otherwise the
    /// specific error. Returning `Result<bool>` lets one `constraint =` check
    /// both fields from a single `load()`.
    pub fn grants(&self, role: u8, authority: &Pubkey) -> Result<bool> {
        require!(self.authority == *authority, OracleError::WrongAuthority);
        require!(self.role == role, OracleError::WrongRole);
        Ok(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetterTier {
    /// Timelocked admin: bps bounds, change windows and the zero-rate rule are waived.
    Admin,
    /// Oracle setter: bounds and change windows are enforced, and every action is
    /// refused while the current yearly rate is zero.
    Bounded,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_account_state_is_frozen() {
        assert_eq!(core::mem::size_of::<RoleAccount>(), 40);
    }

    #[test]
    fn nothing_exceeds_eight_byte_alignment() {
        assert!(core::mem::align_of::<RoleAccount>() <= 8);
    }

    // The field-compare role gate (see `RoleAccount`) trusts that a role account's
    // fields describe its own address. This scans every Accounts struct in the
    // crate for `AccountLoader<RoleAccount>` fields and checks the two ways that
    // could stop being true: a role account created anywhere but its
    // `ROLE_SEED` PDA, or an existing one mutated in place.
    #[test]
    fn role_accounts_are_only_written_at_their_canonical_pda() {
        const FIELD_TYPE: &str = "AccountLoader<'info, RoleAccount>";

        fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    rust_files(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }

        let mut files = Vec::new();
        rust_files(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );

        let mut role_fields = 0;
        for path in files.iter().filter(|p| !p.ends_with("state/role.rs")) {
            let src = std::fs::read_to_string(path).unwrap();

            for (at, _) in src.match_indices(FIELD_TYPE) {
                // The field's own `#[account(..)]` is the last one before it,
                // provided no other field sits in between.
                let before = &src[..at];
                let decl = &before[before.rfind("pub ").unwrap()..];
                let name = decl["pub ".len()..decl.find(':').unwrap()].trim();
                let attr = match before.rfind("#[account(") {
                    Some(start) if before[start..].matches("pub ").count() == 1 => {
                        &before[start..before.rfind("pub ").unwrap()]
                    }
                    _ => "",
                };
                let creates = attr
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|t| t == "init" || t == "init_if_needed" || t == "zero");

                assert!(
                    !creates || (attr.contains("seeds") && attr.contains("ROLE_SEED")),
                    "{}: `{name}` creates a RoleAccount without `seeds = [ROLE_SEED, ..]`",
                    path.display()
                );
                assert!(
                    !src.contains(&format!("{name}.load_mut()")),
                    "{}: `{name}` mutates an existing RoleAccount",
                    path.display()
                );
                role_fields += 1;
            }
        }

        // Guards the scan itself: if a refactor renamed the type or moved the
        // structs, the loop above would pass vacuously.
        assert!(
            role_fields >= 13,
            "found only {role_fields} RoleAccount fields"
        );
    }
}
