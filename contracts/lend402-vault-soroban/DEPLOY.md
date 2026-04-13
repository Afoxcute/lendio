# Lend402 Soroban Contract Deployment

This is the Soroban port of `contracts/lend402-vault-v5.clar`.

## 1) Prerequisites

- Install Rust + `wasm32v1-none` target:
  - `rustup target add wasm32v1-none`
- Install Stellar CLI:
  - <https://developers.stellar.org/docs/build/smart-contracts/getting-started/setup>
- Have funded keys (testnet recommended first).

## 2) Build the WASM

From repo root:

```bash
cd contracts/lend402-vault-soroban
cargo build --target wasm32v1-none --release
```

Output:

- `target/wasm32v1-none/release/lend402_vault_soroban.wasm`

## 3) Configure identity and network

```bash
stellar keys generate admin --network testnet
stellar network add testnet --rpc-url https://soroban-testnet.stellar.org --network-passphrase "Test SDF Network ; September 2015"
```

Fund the admin account with Friendbot if needed:

```bash
curl "https://friendbot.stellar.org?addr=$(stellar keys address admin)"
```

## 4) Deploy contract

```bash
stellar contract deploy \
  --wasm target/wasm32v1-none/release/lend402_vault_soroban.wasm \
  --source admin \
  --network testnet
```

Save the returned contract ID as:

- `VAULT_ID`

## 5) Get testnet mock dependency IDs (recommended)

You need three dependency contract IDs before calling `initialize`:

- `USDCX_ID` (Soroban token contract ID)
- `SBTC_ID` (Soroban token contract ID)
- `ORACLE_ID` (contract implementing `get_sbtc_price() -> { price, timestamp }`)

Use the bootstrap script to create all three on testnet:

```bash
cd ../..
chmod +x scripts/stellar/bootstrap-testnet-mocks.sh
./scripts/stellar/bootstrap-testnet-mocks.sh
```

The script will print:

- `USDCX_ID=...`
- `SBTC_ID=...`
- `ORACLE_ID=...`

Or do everything in one command (mock deps + vault deploy + initialize):

```bash
cd ../..
chmod +x scripts/stellar/deploy-vault-with-mocks.sh
./scripts/stellar/deploy-vault-with-mocks.sh
```

Export them in your shell:

```bash
export USDCX_ID="<paste-usdcx-id>"
export SBTC_ID="<paste-sbtc-id>"
export ORACLE_ID="<paste-oracle-id>"
```

## 6) Initialize vault

```bash
stellar contract invoke \
  --id $VAULT_ID \
  --source admin \
  --network testnet \
  -- initialize \
  --admin "$(stellar keys address admin)" \
  --usdcx "$USDCX_ID" \
  --sbtc "$SBTC_ID" \
  --oracle "$ORACLE_ID"
```

## 7) Basic smoke checks

Refresh cache:

```bash
stellar contract invoke \
  --id $VAULT_ID \
  --source admin \
  --network testnet \
  -- refresh_price_cache
```

View stats:

```bash
stellar contract invoke \
  --id $VAULT_ID \
  --source admin \
  --network testnet \
  -- get_vault_stats
```

## 8) Typical runtime calls

Deposit liquidity:

```bash
stellar contract invoke \
  --id $VAULT_ID \
  --source admin \
  --network testnet \
  -- deposit_liquidity \
  --depositor "$(stellar keys address admin)" \
  --amount_usdcx 1000000
```

Borrow and pay:

```bash
stellar contract invoke \
  --id $VAULT_ID \
  --source admin \
  --network testnet \
  -- borrow_and_pay \
  --borrower "$(stellar keys address admin)" \
  --merchant_address "G..." \
  --amount_usdcx 2000 \
  --collateral_sbtc 1000
```

## Important porting notes

- Clarity post-conditions have no 1:1 Soroban equivalent; enforce transfer invariants in contract logic and integration checks.
- The oracle interface is explicit in this port (`get_sbtc_price`) instead of DIA contract-call semantics.
- Token contracts must be Soroban token contracts (SAC-compatible behavior expected).

## Troubleshooting

- `xdr processing error: xdr value invalid` during deploy usually means your `stellar-cli` is too old for current testnet responses. Upgrade CLI first.
- `error[E0463]: can't find crate for core` means `wasm32v1-none` is missing:
  - `rustup target add wasm32v1-none`
