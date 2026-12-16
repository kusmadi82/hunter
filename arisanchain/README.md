# ArisanChain — Rotating Savings (Arisan) Escrow on Stellar

> Entry for **Stellar Hacks: Full Orbit** (DoraHacks, deadline 29 Dec 2026 20:00 UTC).
> Status: **working on Stellar testnet** — contract deployed, full round
> (join → contribute → draw → payout) executed on-chain, 10/10 unit tests pass.

## What it does

Arisan (rotating savings and credit association / ROSCA) is how tens of
millions of Indonesians save together: every period all members contribute the
same amount to a shared pot, one member takes the whole pot, and it rotates
until everyone has had a turn. The classic failure mode is trust — a treasurer
holds cash, records are manual, and disputes over order or missing money are
common.

ArisanChain moves the pot and the rotation order into a Soroban smart contract:

- **One contract instance = one group.** The organizer deploys with the token
  (native XLM SAC in the demo; any SAC token, e.g. USDC, works), the fixed
  per-round contribution, the group size (2–50), a hash commitment of a secret
  seed (`sha256(seed)`), and a round timeout in ledgers. The organizer is
  automatically the first member.
- **Members `join` by signing for themselves** — nobody can be added by
  someone else. No money moves until the group is full and round 1 starts.
- **Every member `contribute`s exactly the fixed amount per round.** Funds are
  held by the contract, never by a treasurer.
- **`draw(seed)`** reveals the seed (it must match the commitment made at
  deploy time, so it cannot be swapped after contributions are seen) and picks
  the winner deterministically from members who have not won yet:
  `sha256(seed || ledger_sequence || round) mod eligible_count`. The winner is
  recorded on-chain and anyone can recompute the draw from public data.
- **`payout()`** (callable by anyone; recipient and amount are fixed by
  contract state) transfers the whole pot to the recorded winner and starts
  the next round. Draw and payout are separate calls on purpose — see
  "Design note" below.
- **Safety valve:** if a round stalls (a member never contributes, or the seed
  is never revealed) past its timeout, anyone can call
  `refund_expired_round()` and every contribution of that round is returned.
  Funds can never be locked in the contract forever. Once a winner is drawn,
  refunds are blocked — the pot belongs to the winner.

After `max_members` rounds everyone has received the pot exactly once and the
group is finished.

## Who it is for

Indonesian community / office / family arisan groups (and diaspora) who already
use e-wallets but need transparent records without a treasurer holding the
money. Stellar fits: fees are tiny enough for small community contributions,
finality is fast, and stablecoins (USDC) are available for groups that want a
stable unit — the contract is token-agnostic.

## Live on testnet (verify it yourself)

Demo group: 4 members, 1 XLM per round, round 1 completed 15 Dec 2026 —
winner `GBB5III7URAX6APOEMAAGONVFYH7M5RT5XUC7BWK5FSMCXKGEHNG7326` received
the 4 XLM pot; the group is now in round 2.

- Contract ID: `CDBPP7L4Z6MCZKJ5SYWO63LS5TWFR64TGXO77N4N34M3QTNLX2NEMCQ7`
  https://stellar.expert/explorer/testnet/contract/CDBPP7L4Z6MCZKJ5SYWO63LS5TWFR64TGXO77N4N34M3QTNLX2NEMCQ7
- Deploy tx: `54d5ccb0efe7d4b4e3df52e736ab4163fd997e0d233cc40d508604c8ea474202`
  https://stellar.expert/explorer/testnet/tx/54d5ccb0efe7d4b4e3df52e736ab4163fd997e0d233cc40d508604c8ea474202
- Draw tx (seed reveal, winner recorded):
  `783f9d2ec032e22af999fbcb0833dce77341a905bc6008592953a5e6dad6bb59`
  https://stellar.expert/explorer/testnet/tx/783f9d2ec032e22af999fbcb0833dce77341a905bc6008592953a5e6dad6bb59
- Payout tx (4 XLM pot to winner):
  `90646f7a766fd6f543c42b99d53c5b3bcdc610771e7ba7dbcf1e5d728d33340b`
  https://stellar.expert/explorer/testnet/tx/90646f7a766fd6f543c42b99d53c5b3bcdc610771e7ba7dbcf1e5d728d33340b

## How to run

Prerequisites: Rust via [rustup](https://rustup.rs) with
`rustup target add wasm32v1-none`, [Stellar CLI](https://developers.stellar.org/docs/tools/cli/install-cli)
≥ 30, python3, curl. No secrets or `.env` needed — the demo creates throwaway
Friendbot-funded testnet keys.

```bash
# 1) Build + unit tests (10 tests: full cycle, double-contribute, wrong seed,
#    timeout refund, draw/payout separation, constructor validation, ...)
cd contracts/arisan-escrow && cargo test && stellar contract build

# 2) One-command testnet demo: Friendbot keys -> deploy a fresh 4-member
#    group -> join -> contribute 1 XLM each -> draw -> payout. Prints the
#    contract ID, winner, and explorer links (tx hashes in CLI output).
cd ../.. && ./scripts/demo-testnet.sh

# 3) Read-only web dashboard (live group state from testnet RPC)
cd frontend && python3 -m http.server 8000   # open http://localhost:8000
```

## Architecture

- `contracts/arisan-escrow/` — Soroban contract (Rust, soroban-sdk 30,
  protocol 30). Instance storage only; TTL is extended on every mutation so an
  active group is never archived mid-cycle. Typed events via `#[contractevent]`
  (`Created`, `Joined`, `Contributed`, `Drawn`, `Payout`, `Refunded`).
- `scripts/demo-testnet.sh` — the one-command demo above.
- `frontend/index.html` — single-file dashboard, `@stellar/stellar-sdk` from
  CDN, no build step. Read-only (see limitations).
- `docs/` — plan and submission draft.

## Design note: why draw and payout are separate calls

The first testnet version combined draw+payout in one call, and it trapped
live: the winner depends on the execution ledger sequence, so between
simulation and execution the ledger rolled, a different winner was picked, and
that winner's account was outside the transaction footprint
(`storage exceeded_limit` — "trying to access account outside of the
footprint"). Recording the winner in `draw()` first makes the `payout()`
footprint deterministic. This is the kind of bug unit tests cannot catch; it
was found by running the real demo on testnet, and the fix is covered by the
`draw_records_winner_before_payout_and_blocks_refund` test.

## Honest status / limitations

Working: contract logic + tests, testnet deployment, full round-1 flow via the
demo script, read-only dashboard against live RPC.

Not done / mocked / known limitations:

- **Seed bias:** the organizer knows the seed, so in theory they could choose
  *when* to reveal it to bias which ledger sequence feeds the hash. The
  commitment prevents changing the seed, and the timeout/refund path bounds
  the damage, but production should use multi-party commit–reveal (every
  member commits a share) or a VRF.
- **Frontend is read-only.** Browser wallet signing (Freighter) for
  join/contribute/draw is not wired up; those actions run through the CLI
  demo. The dashboard's RPC code path was verified against the live contract.
- **Demo token is testnet XLM.** USDC (or any SAC) is just a constructor
  argument, but it is not demoed. No mainnet deployment, no security audit.
- **One group per contract instance** (no factory/registry yet), no partial
  contributions, no member removal/replacement mid-cycle — a stalled round is
  handled by timeout refund + restart, not by kicking members.
- The demo seed in `scripts/demo-testnet.sh` is public on purpose (demo only);
  a real organizer must keep theirs secret until the first draw.

## License

MIT — see `LICENSE`.
