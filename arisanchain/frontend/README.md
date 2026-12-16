# Frontend

`index.html` — single-file, read-only dashboard. It loads
`@stellar/stellar-sdk` from a CDN (no build step, no node_modules) and
simulates `group_info()` / `members()` against the public Stellar testnet RPC
to show live group state for a contract ID (default: the demo contract in the
top-level README; override with `?contract=C...`).

Run it with any static server, e.g.:

```bash
cd frontend && python3 -m http.server 8000
# open http://localhost:8000
```

Honest status: read-only. Browser wallet signing (Freighter) for
join/contribute/draw is **not** wired up in this hackathon version — those
actions run through `scripts/demo-testnet.sh` with the Stellar CLI.
