# Ondo Global Markets - Solana Programs

Solana smart contracts implementing Ondo Finance's Global Markets (GM) token infrastructure. They enable the creation, minting, and redemption of GM tokens, instant USDY mints and redemptions, and a continuously accruing price oracle, with comprehensive access control, rate limiting, and oracle integration.

| Program | Crate | Description |
|---------|-------|-------------|
| `ondo_gm` | [programs/ondo-gm](programs/ondo-gm) | GM, USDon, and Ondo Intelligent Portfolios token factory and trading; USDY Instant Manager |
| `continuous_price_oracle` | [programs/continuous-price-oracle](programs/continuous-price-oracle) | Continuously accruing price oracle that prices USDY |

## License

This project is licensed under the Business Source License 1.1 (BUSL-1.1). See [LICENSE](LICENSE.md) for details.

## Overview

The programs are built on Solana using the Anchor framework. `ondo_gm` and leverages Token-2022 extensions for advanced token functionality. It provides:

- **Token Factory**: Deploy new GM tokens with configurable extensions
- **Mint/Redeem Operations**: Exchange GM tokens for stablecoins with attestation-based verification
- **Role-Based Access Control**: Granular permission system for administrative operations
- **Rate Limiting**: Token-level and user-level rate limits with time-windowed capacity decay
- **Oracle Integration**: Price validation via Pyth oracle feeds with sanity checks
- **Pause Controls**: Multi-layered pause system for risk management
- **Ondo Intelligent Portfolios**: Portfolio tokens minted and redeemed against USDC with their own attestation signer and controls
- **USDY Instant Manager**: Instant USDY mints and redemptions against USDC at the continuous oracle price
- **Continuous Price Oracle**: A price that accrues continuously at a yearly rate, with bounded operator updates

## Architecture

### Core Components

| Component | Description |
|-----------|-------------|
| `GMTokenManagerState` | Global program configuration including pause states and attestation signer |
| `PortfolioTokenManagerState` | Portfolio factory and trading pause states, attestation signer, and execution counter |
| `USDonManagerState` | USDon mint and vault configuration with USDC oracle settings |
| `TokenLimit` | Per-token rate limits and pause flags |
| `OndoUser` | Per-user rate limit tracking for minting and redemption |
| `Whitelist` | Access control for swap operations |
| `Attestation` | Single-use attestation accounts for replay protection |
| `USDYInstantManagerState` | Per-mint USDY fees, minimums, price floor, pause flags, and oracle binding |

### Token Extensions

GM tokens are created with the following Token-2022 extensions:

- **ScaledUiAmount** - Display scaling for token amounts
- **MetadataPointer** - On-chain token metadata
- **Pausable** - Global transfer pause capability
- **ConfidentialTransferMint** - Confidential transfer support
- **TransferHook** - Custom transfer logic hooks

### Role System

The program implements a comprehensive role-based access control system with distinct roles for:

- Token factory administration and deployment
- Minting and burning operations
- Pause/unpause controls at multiple levels
- Oracle sanity check configuration
- Whitelist management
- Metadata updates
- Portfolio token factory, manager, and per-token administration, minting, and pausing
- USDY Instant Manager administration (`AdminRoleUSDYManager`) and pausing (`PauserRoleUSDYManager`)

## Ondo Intelligent Portfolios

Ondo Intelligent Portfolios (OIP) tokens are 9-decimal Token-2022 mints created by `init_portfolio_mint`, with the same extensions as GM tokens. Their mint authority is the `portfolio_mint_authority` PDA, distinct from the GM mint authority.

- **Trading**: Whitelisted users mint and redeem portfolio tokens against USDC directly with `mint_pt_with_attestation` and `redeem_pt_with_attestation`. Trades require a secp256k1 attestation from the portfolio attestation signer, which is set separately from the GM signer. Portfolio and GM attestations share the attestation-ID namespace but keep separate execution counters.
- **Direct minting**: `mint_portfolio` requires `MinterRolePortfolioToken`, respects manager and per-token minting pauses, and caps each call at $10 million of notional at a fresh reference price.
- **Controls**: `PortfolioTokenManagerState` holds factory, minting, and redemption pause flags that are independent of the GM manager. Portfolio tokens use the same per-mint `TokenLimit`, `OndoUser` rate limits, and `OracleSanityCheck` reference prices as GM tokens.
- **Roles**: Separate role families cover the portfolio factory (`AdminRolePortfolioTokenFactory`, `PauserRolePortfolioTokenFactory`), the portfolio manager (`AdminRolePortfolioTokenManager`, `PauserRolePortfolioTokenManager`), and individual portfolio tokens (`AdminRolePortfolioToken`, `MinterRolePortfolioToken`, `PauserRolePortfolioToken`, `UnpauserRolePortfolioToken`).

The scaled UI multiplier update instruction applies to GM tokens only; portfolio mints keep the extension without an update instruction.

## USDY Instant Manager

The USDY Instant Manager lets whitelisted users mint USDY with USDC (`usdy_mint`) and redeem USDY for USDC (`usdy_redeem`) at the price read from a `continuous_price_oracle` account. No attestation is required.

- **Pricing**: `ondo_gm` evaluates the oracle's `OracleState` directly rather than by CPI, treats USDC as $1, and refuses to trade while the oracle reads below the configured `minimum_rwa_price`. Because the oracle's layout and pricing math are compiled into `ondo_gm`, the two programs must be upgraded in lockstep.
- **Settlement**: USDC flows through the USDon manager's USDC vault, shared with GM and portfolio trading. Mints are signed by a program PDA that is one member of the SPL Token multisig holding USDY's mint authority.
- **Fees and minimums**: Mint and redemption fees are charged in basis points of the trade's USD value, and outputs round down. Minimum deposit and redemption sizes are set in 9-decimal USD.
- **Controls**: Trades consume the same token-level and user-level rate limits as GM trades and respect the token's pause flags. Users supply a `minimum_*_received` and a `deadline` for slippage and expiry protection. Minting and redemption can be paused independently by `PauserRoleUSDYManager` or `AdminRoleUSDYManager`; only the admin can resume.

## Continuous Price Oracle

`continuous_price_oracle` maintains one `OracleState` PDA per mint (seeds `["oracle", mint]`). The price accrues continuously from the last stored price at the current yearly rate, so readers can compute the live price at any timestamp without an update transaction.

| Role | Permissions |
|------|-------------|
| `TIMELOCKED_ADMIN_ROLE` | Configure oracles and set prices/rates without the operator bounds or change windows |
| `ORACLE_SETTER_ROLE` | Set prices and rates within `max_price_change_bps`, `max_rate_change_bps`, and `minimum_change_window`; schedule or clear the next rate |
| `SYNCER_ROLE` | Persist the accrued price through `sync` |
| `PRICE_FREEZER_ROLE` | Freeze accrual through `freeze_price` |

The program upgrade authority initializes oracles and grants and revokes every role. A next yearly rate can be scheduled to take effect at a future start time. The `OracleState` layout is a frozen public ABI read directly by other programs; changing it requires a new oracle program rather than an upgrade.

## Building

### Prerequisites

- Rust 1.75+
- Solana CLI 1.18+
- Anchor CLI 0.32+

### Build Commands

```bash
# Build for localnet (default)
anchor build

# Build for specific network
anchor build -- --no-default-features --features mainnet
anchor build -- --no-default-features --features devnet
anchor build -- --no-default-features --features testnet
```

### Network Features

Both programs use compile-time features to select each network's program IDs and constants. Each `ondo_gm` network feature also selects the matching `continuous_price_oracle` deployment:

| Feature | Description |
|---------|-------------|
| `localnet` | Local development (default) |
| `devnet` | Solana Devnet |
| `testnet` | Solana Testnet |
| `mainnet` | Solana Mainnet |

## Testing

```bash
# Run unit tests
cargo test --workspace
```

## Security

### Attestation Verification

All mint and redeem operations require a signed attestation verified via secp256k1 signature recovery. The attestation hash includes:

- Chain ID
- Attestation ID
- Operation side (buy/sell)
- User address
- Asset
- Price
- Amount
- Expiration

### Rate Limiting

Two-tier rate limiting system:

1. **Token-level**: Global caps on mint/redeem volume per time window
2. **User-level**: Per-user caps with configurable defaults

Capacity decays over time based on the configured window size.

### Oracle Sanity Checks

Price feeds are validated against:

- Maximum allowed deviation from last known good price
- Maximum staleness threshold

### Security Contact

For security concerns, please contact: security@ondo.finance

Bug bounty program: https://immunefi.com/bug-bounty/ondofinance/information/

### Audits

Audit reports are available at: https://docs.ondo.finance/audits

## Dependencies

| Dependency | Version |
|------------|---------|
| anchor-lang | 0.32.1 |
| anchor-spl | 0.32.1 |
| spl-token-2022 | 8.0.0 |
| pyth-solana-receiver-sdk | 0.6.1 |
| bytemuck | 1.23 |

## Resources

- [Ondo Finance](https://ondo.finance)
- [Documentation](https://docs.ondo.finance)
