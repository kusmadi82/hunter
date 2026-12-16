#!/usr/bin/env bash
# ArisanChain — one-command Stellar testnet demo.
#
# What it does (all free, testnet only, Friendbot-funded throwaway keys):
#   1. Creates/funds 4 testnet identities (organizer + 3 members)
#   2. Builds the Soroban contract and deploys a fresh 4-member group
#      (1 XLM contribution per round, native XLM SAC)
#   3. Members join, everyone contributes round 1, the seed is revealed,
#      the winner is drawn on-chain and receives the 4 XLM pot
#   4. Prints the contract ID and explorer link (tx hashes are in CLI logs)
#
# Requirements: Rust (rustup target add wasm32v1-none), Stellar CLI >= 30,
# python3. Run from anywhere: ./scripts/demo-testnet.sh
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
# Some egress proxies stall cargo's HTTP/2 multiplexing; harmless elsewhere.
export CARGO_HTTP_MULTIPLEXING="${CARGO_HTTP_MULTIPLEXING:-false}"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CONTRACT_DIR="$ROOT/contracts/arisan-escrow"
NETWORK="testnet"
CONTRIBUTION=10000000          # 1 XLM in stroops
MAX_MEMBERS=4
TIMEOUT_LEDGERS=100000         # ~5.8 days to complete a round before refunds open
# Demo seed: in a real group this stays secret until the first draw.
SEED="arisan-demo-seed-0123456789abcdef"
SEED_HEX="$(python3 -c "print('$SEED'.encode().hex())")"
SEED_HASH="$(python3 -c "import hashlib; print(hashlib.sha256('$SEED'.encode()).hexdigest())")"

command -v stellar >/dev/null || { echo "Stellar CLI not found: https://developers.stellar.org/docs/tools/cli/install-cli"; exit 1; }
command -v cargo >/dev/null || { echo "cargo not found: https://rustup.rs"; exit 1; }

echo "== Identities (Friendbot-funded testnet keys) =="
for name in arisan-organizer arisan-member2 arisan-member3 arisan-member4; do
  if ! stellar keys public-key "$name" >/dev/null 2>&1; then
    stellar keys generate "$name" --network "$NETWORK" >/dev/null 2>&1
  fi
  addr="$(stellar keys public-key "$name")"
  # Fund via Friendbot only if the account does not exist yet. (Plain curl is
  # used instead of `stellar keys fund` because the CLI's Friendbot request
  # fails behind some HTTP proxies while curl succeeds.)
  if ! curl -sf "https://horizon-testnet.stellar.org/accounts/$addr" >/dev/null; then
    curl -sf "https://friendbot.stellar.org/?addr=$addr" >/dev/null
  fi
  echo "$name = $addr"
done
ORGANIZER="$(stellar keys public-key arisan-organizer)"
TOKEN="$(stellar contract id asset --asset native --network "$NETWORK")"
echo "native XLM SAC = $TOKEN"

echo "== Build =="
(cd "$CONTRACT_DIR" && stellar contract build >/dev/null)
WASM="$CONTRACT_DIR/target/wasm32v1-none/release/arisan_escrow.wasm"
ls -la "$WASM"

echo "== Deploy group (4 members, 1 XLM/round) =="
CONTRACT_ID="$(stellar contract deploy \
  --wasm "$WASM" --source arisan-organizer --network "$NETWORK" \
  -- --organizer "$ORGANIZER" --token "$TOKEN" \
     --contribution "$CONTRIBUTION" --max_members "$MAX_MEMBERS" \
     --seed_hash "$SEED_HASH" --round_timeout_ledgers "$TIMEOUT_LEDGERS")"
echo "CONTRACT_ID=$CONTRACT_ID"
echo "explorer: https://stellar.expert/explorer/testnet/contract/$CONTRACT_ID"

invoke() { # identity, fn, args...
  local who="$1"; shift
  stellar contract invoke --id "$CONTRACT_ID" --source "$who" \
    --network "$NETWORK" -- "$@"
}

echo "== Members join =="
for name in arisan-member2 arisan-member3 arisan-member4; do
  invoke "$name" join --member "$(stellar keys public-key "$name")" >/dev/null
  echo "$name joined"
done

echo "== Round 1: everyone contributes 1 XLM =="
for name in arisan-organizer arisan-member2 arisan-member3 arisan-member4; do
  invoke "$name" contribute --member "$(stellar keys public-key "$name")" >/dev/null
  echo "$name contributed"
done

echo "== Group state before draw =="
invoke arisan-organizer group_info

echo "== Reveal seed and draw winner (recorded on-chain) =="
WINNER="$(invoke arisan-organizer draw --seed "$SEED_HEX")"
echo "WINNER=$WINNER"
echo "== Pay out 4 XLM pot to the recorded winner =="
invoke arisan-member2 payout

echo "== Group state after payout =="
invoke arisan-organizer group_info

echo
echo "Done. Contract: $CONTRACT_ID"
echo "https://stellar.expert/explorer/testnet/contract/$CONTRACT_ID"
