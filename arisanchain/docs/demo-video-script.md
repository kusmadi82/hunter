# Demo Video Script — ArisanChain (90–120 detik, opsional tapi membantu)

Format: screen recording terminal + browser, narasi Inggris sederhana
(atau teks caption saja). Rekam sesudah repo publik, sebelum submit.

| Waktu | Layar | Narasi / caption |
|---|---|---|
| 0:00–0:15 | README repo, judul + tagline | "Arisan is how tens of millions of Indonesians save together — but a treasurer holding the cash is a trust problem. ArisanChain puts the pot in a Soroban contract on Stellar." |
| 0:15–0:35 | Terminal: `cargo test` hijau 10/10 | "The contract is Rust with soroban-sdk 30. Ten unit tests cover the full cycle, double contributions, wrong seed, and timeout refunds." |
| 0:35–1:20 | Terminal: `./scripts/demo-testnet.sh` jalan (percepat 2x) | "One command: Friendbot keys, deploy a 4-member group, everyone joins and contributes 1 XLM, the committed seed is revealed, the winner is drawn on-chain, and the 4 XLM pot pays out." |
| 1:20–1:40 | stellar.expert: contract + payout tx | "Everything is verifiable on testnet — contract ID and transaction hashes are in the README. Round 1 already completed with a real 4 XLM payout." |
| 1:40–2:00 | Dashboard frontend + README limitations | "A read-only dashboard shows live group state. Honest limits: frontend signing and multi-party seed reveal are next steps. Arisan without a treasurer — on Stellar." |

Checklist rekam:
- [ ] Terminal font besar, tema terang, jendela penuh
- [ ] Jalankan demo sekali sebelum rekam (cache cargo hangat)
- [ ] Sembunyikan notifikasi; tidak ada secret di layar (demo seed publik)
- [ ] Upload (YouTube unlisted / Loom), tempel link ke submission DoraHacks
