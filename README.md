# KontrakKu — Proof-of-Delivery Escrow on Stellar

**For Indonesian freelancers paid by clients abroad — and the clients who hire them.**

Both sides fear the same moment: work delivered, money uncertain. The freelancer
fears delivering and never getting paid; the client fears paying for work that
never arrives. KontrakKu removes that moment with a Soroban escrow whose release
is bound to **proof of delivery**, not trust.

## How it works

1. **Client creates + funds** an escrow for one milestone (`create` → `fund`).
   Funds lock in the contract — neither side can touch them alone.
2. **Freelancer submits proof of delivery** (`submit_proof`): the SHA-256 hash of
   the deliverable plus a URI to fetch it. The hash binds the exact bytes
   delivered; swapping the file afterwards is detectable.
3. Funds then move through exactly one path:
   - **Approve** — client accepts the work, funds release (`approve`).
   - **Silence timeout** — client does nothing for the whole review window,
     freelancer claims (`claim_timeout`). Delivered-but-ignored still gets paid.
   - **Dispute** — either party freezes everything (`dispute`); the arbiter
     releases or refunds (`resolve`).
   - **Refund** — no proof by the deadline, client takes funds back (`refund`).

Escrow state is fully readable on-chain (`get(id)`, `count()`), so a **payment
agent** can verify "proof submitted, not yet approved, review window ends at T"
before acting — the agent-payments pattern Stellar is building toward, without
trusting an off-chain database.

## Why Stellar

Milestone payments to Indonesia are exactly Stellar's home turf: fast, cheap,
borderless settlement in XLM or USDC (any Stellar Asset Contract token works —
the token address is a per-escrow parameter). Soroban gives the escrow logic
deterministic, auditable enforcement for a few thousand stroops.

## Run it

Prerequisites: Rust + `wasm32v1-none` target, Stellar CLI v30.

```bash
rustup target add wasm32v1-none
cargo test                 # 9 unit tests: happy path, timeout, dispute both
                           # ways, refund, late proof, invalid create, double-pay
./scripts/demo.sh          # one command: funded testnet identities, deploy,
                           # create -> fund -> submit_proof -> approve, prints
                           # contract id + final on-chain state
```

Open `demo/index.html` in a browser to read live escrow state from testnet via
Soroban RPC simulation (no wallet needed — the same read a payment agent makes).

## Deployment (testnet)

See `deployment.json` for the contract id, wasm hash, demo identities, and
transaction hashes from the live run. Verify on
[Stellar Expert (testnet)](https://stellar.expert/explorer/testnet).

## Contract interface

| Function | Caller | Effect |
|---|---|---|
| `create(client, freelancer, arbiter, token, amount, deadline, review_window, title) -> id` | client | register agreement |
| `fund(id)` | client | lock funds in contract |
| `submit_proof(id, proof_hash, proof_uri)` | freelancer | bind deliverable hash, start review window |
| `approve(id)` | client | release to freelancer |
| `claim_timeout(id)` | freelancer | release after silent review window |
| `dispute(id, caller)` | client/freelancer | freeze all release paths |
| `resolve(id, release_to_freelancer)` | arbiter | settle dispute |
| `refund(id)` | client | reclaim if no proof by deadline |
| `get(id) / count()` | anyone (agent) | read state |

State machine: `Created → Funded → ProofSubmitted → Released`, with
`Disputed → Released|Refunded` and `Funded → Refunded` (no proof) branches.
Every transition is authorized by the relevant party's signature and emits an
event. Invalid transitions, double release, late proof, and zero-amount or
same-party escrows are rejected — all covered by tests.

## Honest scope

Built during Stellar Hacks: Full Orbit. Single-milestone escrows only;
multi-milestone, reputation, fiat on-ramp, and mainnet are out of scope for
this build. Testnet only — no real funds. The arbiter is a named third party
chosen at creation; choosing a trustworthy arbiter is a product problem this
contract deliberately does not hide.

## Layout

```
contracts/escrow/src/lib.rs    contract (state machine + auth + events)
contracts/escrow/src/test.rs   9 tests
scripts/demo.sh                one-command testnet demo
demo/index.html                live state reader (Soroban RPC simulation)
deployment.json                deployed ids + tx hashes
```
