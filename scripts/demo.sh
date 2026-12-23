#!/usr/bin/env bash
# KontrakKu one-command testnet demo.
# Creates funded testnet identities (client/freelancer/arbiter), deploys the
# escrow contract if CONTRACT_ID is unset, then runs the full happy path:
# create -> fund -> submit_proof -> approve, printing every tx hash.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
STELLAR="${STELLAR:-stellar}"
NET=testnet

for who in kk-client kk-freelancer kk-arbiter; do
  $STELLAR keys generate "$who" --network $NET --fund >/dev/null 2>&1 || true
done
CLIENT=$($STELLAR keys address kk-client)
FREELANCER=$($STELLAR keys address kk-freelancer)
ARBITER=$($STELLAR keys address kk-arbiter)
TOKEN=$($STELLAR contract asset id --asset native --network $NET)
echo "client=$CLIENT freelancer=$FREELANCER arbiter=$ARBITER token(native SAC)=$TOKEN"

if [ -z "${CONTRACT_ID:-}" ]; then
  $STELLAR contract build >/dev/null
  CONTRACT_ID=$($STELLAR contract deploy \
    --wasm target/wasm32v1-none/release/kontrakku_escrow.wasm \
    --source kk-client --network $NET)
  echo "deployed CONTRACT_ID=$CONTRACT_ID"
fi

DEADLINE=$(( $(date +%s) + 86400 ))
AMOUNT=10000000   # 1 XLM in stroops
ID=$($STELLAR contract invoke --id "$CONTRACT_ID" --source kk-client --network $NET -- \
  create --client "$CLIENT" --freelancer "$FREELANCER" --arbiter "$ARBITER" \
  --token "$TOKEN" --amount $AMOUNT --deadline $DEADLINE --review-window 3600 \
  --title "Logo design milestone")
echo "escrow id=$ID"

$STELLAR contract invoke --id "$CONTRACT_ID" --source kk-client --network $NET -- fund --id "$ID"
PROOF_HASH=$(printf 'kontrakku-demo-deliverable-v1' | sha256sum | cut -d' ' -f1)
$STELLAR contract invoke --id "$CONTRACT_ID" --source kk-freelancer --network $NET -- \
  submit_proof --id "$ID" --proof-hash "$PROOF_HASH" --proof-uri "ipfs://deliverable-v1"
$STELLAR contract invoke --id "$CONTRACT_ID" --source kk-client --network $NET -- approve --id "$ID"
echo "final state:"
$STELLAR contract invoke --id "$CONTRACT_ID" --source kk-client --network $NET -- get --id "$ID"
echo "explorer: https://stellar.expert/explorer/testnet/contract/$CONTRACT_ID"
