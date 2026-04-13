#!/usr/bin/env bash
set -euo pipefail

# Creates testnet mock dependencies for lend402-vault-soroban:
# - USDCX_ID (SAC from USDCX classic asset)
# - SBTC_ID  (SAC from SBTC classic asset)
# - ORACLE_ID (mock oracle contract with get_sbtc_price)

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ORACLE_DIR="$ROOT_DIR/contracts/mock-oracle-soroban"
ORACLE_WASM="$ORACLE_DIR/target/wasm32v1-none/release/mock_oracle_soroban.wasm"

NETWORK_NAME="${NETWORK_NAME:-testnet}"
RPC_URL="${RPC_URL:-https://soroban-testnet.stellar.org}"
NETWORK_PASSPHRASE="${NETWORK_PASSPHRASE:-Test SDF Network ; September 2015}"
ADMIN_KEY="${ADMIN_KEY:-admin}"
USDCX_ISSUER_KEY="${USDCX_ISSUER_KEY:-usdcx-issuer}"
SBTC_ISSUER_KEY="${SBTC_ISSUER_KEY:-sbtc-issuer}"
# Example: 10000000000000 => $100,000.00000000 in 8-decimal oracle scale
SBTC_PRICE_USD8="${SBTC_PRICE_USD8:-10000000000000}"
NOW_TS="$(date +%s)"

ensure_cmd() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "Missing required command: $1"
    exit 1
  }
}

ensure_cmd stellar
ensure_cmd rustup
ensure_cmd cargo

echo "==> Ensuring network '$NETWORK_NAME' exists"
if ! stellar network ls | awk '{print $1}' | grep -q "^${NETWORK_NAME}$"; then
  stellar network add "$NETWORK_NAME" --rpc-url "$RPC_URL" --network-passphrase "$NETWORK_PASSPHRASE"
fi

echo "==> Ensuring keys exist (admin + issuers)"
if ! stellar keys ls | awk '{print $1}' | grep -q "^${ADMIN_KEY}$"; then
  stellar keys generate --global "$ADMIN_KEY" --network "$NETWORK_NAME" --fund
fi
if ! stellar keys ls | awk '{print $1}' | grep -q "^${USDCX_ISSUER_KEY}$"; then
  stellar keys generate --global "$USDCX_ISSUER_KEY" --network "$NETWORK_NAME" --fund
fi
if ! stellar keys ls | awk '{print $1}' | grep -q "^${SBTC_ISSUER_KEY}$"; then
  stellar keys generate --global "$SBTC_ISSUER_KEY" --network "$NETWORK_NAME" --fund
fi

ADMIN_ADDR="$(stellar keys address "$ADMIN_KEY")"
USDCX_ISSUER_ADDR="$(stellar keys address "$USDCX_ISSUER_KEY")"
SBTC_ISSUER_ADDR="$(stellar keys address "$SBTC_ISSUER_KEY")"

echo "==> Deploying/deriving SAC IDs for mock assets"
USDCX_ID="$(stellar contract asset deploy \
  --asset "USDCX:${USDCX_ISSUER_ADDR}" \
  --source "$ADMIN_KEY" \
  --network "$NETWORK_NAME")"

SBTC_ID="$(stellar contract asset deploy \
  --asset "SBTC:${SBTC_ISSUER_ADDR}" \
  --source "$ADMIN_KEY" \
  --network "$NETWORK_NAME")"

echo "==> Building mock oracle"
rustup target add wasm32v1-none >/dev/null 2>&1 || true
(
  cd "$ORACLE_DIR"
  cargo build --target wasm32v1-none --release
)

if [[ ! -f "$ORACLE_WASM" ]]; then
  echo "Oracle wasm not found: $ORACLE_WASM"
  exit 1
fi

echo "==> Deploying mock oracle"
ORACLE_ID="$(stellar contract deploy \
  --wasm "$ORACLE_WASM" \
  --source "$ADMIN_KEY" \
  --network "$NETWORK_NAME")"

echo "==> Initializing mock oracle"
stellar contract invoke \
  --id "$ORACLE_ID" \
  --source "$ADMIN_KEY" \
  --network "$NETWORK_NAME" \
  -- initialize \
  --admin "$ADMIN_ADDR" \
  --price "$SBTC_PRICE_USD8" \
  --timestamp "$NOW_TS" >/dev/null

cat <<EOF

Mock dependencies deployed successfully:

USDCX_ID=$USDCX_ID
SBTC_ID=$SBTC_ID
ORACLE_ID=$ORACLE_ID
ADMIN_ADDR=$ADMIN_ADDR

Next:
stellar contract invoke \
  --id <YOUR_VAULT_ID> \
  --source "$ADMIN_KEY" \
  --network "$NETWORK_NAME" \
  -- initialize \
  --admin "$ADMIN_ADDR" \
  --usdcx "$USDCX_ID" \
  --sbtc "$SBTC_ID" \
  --oracle "$ORACLE_ID"

EOF
