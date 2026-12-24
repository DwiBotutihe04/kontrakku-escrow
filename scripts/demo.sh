#!/usr/bin/env bash
# KontrakKu one-command testnet demo.
# Creates funded testnet identities (client/freelancer/arbiter), deploys the
# escrow contract if CONTRACT_ID is unset, then runs the full happy path:
# create -> fund -> submit_proof -> approve.
# Records contract id + every tx hash into deployment.json and wires the
# contract id into demo/index.html.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
STELLAR="${STELLAR:-stellar}"
NET="${NET:-testnet}"
HORIZON="${HORIZON:-https://horizon-testnet.stellar.org}"

# Latest tx hash for an account, via Horizon (GET). Retries briefly because
# Horizon indexing can lag the RPC response by a ledger or two.
latest_tx() {
  local acct="$1" hash="" i
  for i in 1 2 3 4 5; do
    hash=$(curl -fsS -m 15 "$HORIZON/accounts/$acct/transactions?order=desc&limit=1" 2>/dev/null \
      | python3 -c 'import json,sys
try:
    print(json.load(sys.stdin)["_embedded"]["records"][0]["hash"])
except Exception:
    print("")' 2>/dev/null || true)
    [ -n "$hash" ] && break
    sleep 2
  done
  printf '%s' "$hash"
}

for who in kk-client kk-freelancer kk-arbiter; do
  $STELLAR keys generate "$who" --network $NET --fund >/dev/null 2>&1 || true
done
CLIENT=$($STELLAR keys address kk-client)
FREELANCER=$($STELLAR keys address kk-freelancer)
ARBITER=$($STELLAR keys address kk-arbiter)
TOKEN=$($STELLAR contract id asset --asset native --network $NET 2>/dev/null \
  || $STELLAR contract asset id --asset native --network $NET)
echo "client=$CLIENT freelancer=$FREELANCER arbiter=$ARBITER token(native SAC)=$TOKEN"

DEPLOY_TX=""
if [ -z "${CONTRACT_ID:-}" ]; then
  $STELLAR contract build >/dev/null
  CONTRACT_ID=$($STELLAR contract deploy \
    --wasm target/wasm32v1-none/release/kontrakku_escrow.wasm \
    --source kk-client --network $NET)
  DEPLOY_TX=$(latest_tx "$CLIENT")
  echo "deployed CONTRACT_ID=$CONTRACT_ID deploy_tx=$DEPLOY_TX"
fi

DEADLINE=$(( $(date +%s) + 86400 ))
AMOUNT=10000000   # 1 XLM in stroops
ID=$($STELLAR contract invoke --id "$CONTRACT_ID" --source kk-client --network $NET -- \
  create --client "$CLIENT" --freelancer "$FREELANCER" --arbiter "$ARBITER" \
  --token "$TOKEN" --amount $AMOUNT --deadline $DEADLINE --review-window 3600 \
  --title "Logo design milestone")
CREATE_TX=$(latest_tx "$CLIENT")
echo "escrow id=$ID create_tx=$CREATE_TX"

$STELLAR contract invoke --id "$CONTRACT_ID" --source kk-client --network $NET -- fund --id "$ID"
FUND_TX=$(latest_tx "$CLIENT")
echo "fund_tx=$FUND_TX"

PROOF_HASH=$(printf 'kontrakku-demo-deliverable-v1' | sha256sum | cut -d' ' -f1)
$STELLAR contract invoke --id "$CONTRACT_ID" --source kk-freelancer --network $NET -- \
  submit_proof --id "$ID" --proof-hash "$PROOF_HASH" --proof-uri "ipfs://deliverable-v1"
PROOF_TX=$(latest_tx "$FREELANCER")
echo "submit_proof_tx=$PROOF_TX proof_hash=$PROOF_HASH"

$STELLAR contract invoke --id "$CONTRACT_ID" --source kk-client --network $NET -- approve --id "$ID"
APPROVE_TX=$(latest_tx "$CLIENT")
echo "approve_tx=$APPROVE_TX"

echo "final state:"
FINAL_STATE=$($STELLAR contract invoke --id "$CONTRACT_ID" --source kk-client --network $NET -- get --id "$ID")
echo "$FINAL_STATE"
echo "explorer: https://stellar.expert/explorer/testnet/contract/$CONTRACT_ID"

# Record deployment + wire the demo page to the live contract.
CONTRACT_ID="$CONTRACT_ID" CLIENT="$CLIENT" FREELANCER="$FREELANCER" ARBITER="$ARBITER" \
TOKEN="$TOKEN" ESCROW_ID="$ID" PROOF_HASH="$PROOF_HASH" FINAL_STATE="$FINAL_STATE" \
DEPLOY_TX="$DEPLOY_TX" CREATE_TX="$CREATE_TX" FUND_TX="$FUND_TX" \
PROOF_TX="$PROOF_TX" APPROVE_TX="$APPROVE_TX" python3 - <<'PY'
import datetime, json, os, pathlib, re

cid = os.environ["CONTRACT_ID"]
txs = {k: os.environ.get(v) or None for k, v in [
    ("deploy", "DEPLOY_TX"), ("create", "CREATE_TX"), ("fund", "FUND_TX"),
    ("submit_proof", "PROOF_TX"), ("approve", "APPROVE_TX")]}
try:
    final_state = json.loads(os.environ["FINAL_STATE"])
except Exception:
    final_state = os.environ["FINAL_STATE"]

deployment = {
    "status": "deployed_testnet",
    "network": "testnet",
    "contract_id": cid,
    "explorer": f"https://stellar.expert/explorer/testnet/contract/{cid}",
    "deployed_at": datetime.datetime.now(datetime.timezone.utc).isoformat(),
    "native_token_sac": os.environ["TOKEN"],
    "demo_identities": {
        "client": os.environ["CLIENT"],
        "freelancer": os.environ["FREELANCER"],
        "arbiter": os.environ["ARBITER"],
    },
    "escrow_id": os.environ["ESCROW_ID"],
    "proof_hash": os.environ["PROOF_HASH"],
    "tx_hashes": txs,
    "final_state": final_state,
}
pathlib.Path("deployment.json").write_text(json.dumps(deployment, indent=2) + "\n")

demo = pathlib.Path("demo/index.html")
html = demo.read_text()
html = html.replace("__CONTRACT_ID__", cid)
html = re.sub(r'const CONTRACT_ID = "[^"]*";', f'const CONTRACT_ID = "{cid}";', html)
html = re.sub(r'<code id="cid">[^<]*</code>', f'<code id="cid">{cid}</code>', html)
demo.write_text(html)
print("wrote deployment.json and wired demo/index.html to", cid)
PY
