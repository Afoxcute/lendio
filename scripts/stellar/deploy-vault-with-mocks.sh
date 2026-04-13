#!/usr/bin/env bash
set -euo pipefail

# End-to-end testnet bootstrap for lend402-vault-soroban:
# 1) Build and deploy vault
# 2) Build/deploy mock deps (USDCX_ID, SBTC_ID, ORACLE_ID)
# 3) Initialize vault
# 4) Print/export-ready variables

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VAULT_DIR="$ROOT_DIR/contracts/lend402-vault-soroban"
VAULT_WASM="$VAULT_DIR/target/wasm32v1-none/release/lend402_vault_soroban.wasm"
BOOTSTRAP_SCRIPT="$ROOT_DIR/scripts/stellar/bootstrap-testnet-mocks.sh"

NETWORK_NAME="${NETWORK_NAME:-testnet}"
ADMIN_KEY="${ADMIN_KEY:-admin}"

ensure_cmd() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "Missing required command: $1"
    exit 1
  }
}

ensure_cmd stellar
ensure_cmd rustup
ensure_cmd cargo
ensure_cmd bash

if [[ ! -x "$BOOTSTRAP_SCRIPT" ]]; then
  chmod +x "$BOOTSTRAP_SCRIPT"
fi

echo "==> Bootstrapping mock dependencies"
BOOTSTRAP_OUT="$("$BOOTSTRAP_SCRIPT")"
echo "$BOOTSTRAP_OUT"

USDCX_ID="$(echo "$BOOTSTRAP_OUT" | awk -F= '/^USDCX_ID=/{print $2}' | tail -n1)"
SBTC_ID="$(echo "$BOOTSTRAP_OUT" | awk -F= '/^SBTC_ID=/{print $2}' | tail -n1)"
ORACLE_ID="$(echo "$BOOTSTRAP_OUT" | awk -F= '/^ORACLE_ID=/{print $2}' | tail -n1)"
ADMIN_ADDR="$(echo "$BOOTSTRAP_OUT" | awk -F= '/^ADMIN_ADDR=/{print $2}' | tail -n1)"

if [[ -z "$USDCX_ID" || -z "$SBTC_ID" || -z "$ORACLE_ID" || -z "$ADMIN_ADDR" ]]; then
  echo "Failed to parse dependency IDs from bootstrap output."
  exit 1
fi

echo "==> Building vault contract"
rustup target add wasm32v1-none >/dev/null 2>&1 || true
(
  cd "$VAULT_DIR"
  cargo build --target wasm32v1-none --release
)

if [[ ! -f "$VAULT_WASM" ]]; then
  echo "Vault wasm not found: $VAULT_WASM"
  exit 1
fi

echo "==> Deploying vault"
VAULT_ID="$(stellar contract deploy \
  --wasm "$VAULT_WASM" \
  --source "$ADMIN_KEY" \
  --network "$NETWORK_NAME")"

echo "==> Initializing vault"
stellar contract invoke \
  --id "$VAULT_ID" \
  --source "$ADMIN_KEY" \
  --network "$NETWORK_NAME" \
  -- initialize \
  --admin "$ADMIN_ADDR" \
  --usdcx "$USDCX_ID" \
  --sbtc "$SBTC_ID" \
  --oracle "$ORACLE_ID" >/dev/null

cat <<EOF

Vault + mock dependencies deployed and initialized:

VAULT_ID=$VAULT_ID
USDCX_ID=$USDCX_ID
SBTC_ID=$SBTC_ID
ORACLE_ID=$ORACLE_ID
ADMIN_ADDR=$ADMIN_ADDR

Quick smoke tests:
stellar contract invoke --id "$VAULT_ID" --source "$ADMIN_KEY" --network "$NETWORK_NAME" -- get_vault_stats
stellar contract invoke --id "$VAULT_ID" --source "$ADMIN_KEY" --network "$NETWORK_NAME" -- refresh_price_cache

EOF
