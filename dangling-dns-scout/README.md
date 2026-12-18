# Dangling DNS Scout

A small agent that checks whether a hostname's CNAME target still resolves —
the first signal of a possible subdomain-takeover candidate — traced with
Sentry Agent Tracing. Built for the DEV Sentry Agent Tracing Challenge
(deadline 27 Dec 2026 11:59 PM PST / 28 Dec 14:59 WIB).

## Run

```bash
pip install -r requirements.txt

# Offline planner (no keys): real DNS tools, estimated tokens, labelled as such
python agent.py pages.klarna.com www.google.com en.wikipedia.org --mode v2

# Live: real Gemini model call + traces to Sentry
GEMINI_API_KEY=... SENTRY_DSN=... \
  python agent.py pages.klarna.com www.google.com en.wikipedia.org --mode v2

# The first, wasteful version, for comparison
python agent.py pages.klarna.com www.google.com en.wikipedia.org --mode v1
```

## v1 vs v2 (measured live 18 Dec 2026, same 3 hosts, Gemini 3.5 Flash-Lite)

| | v1 | v2 |
|---|---|---|
| Tool calls | 9 | 5 |
| Payload fed to model | 1,929 chars | 225 chars |
| Real input tokens | 887 | 125 |
| Root span duration in Sentry | 21.40s (21 spans) | 12.78s (13 spans) |

v1 re-queried DNS "to be sure" and shipped the full DNS-over-HTTPS JSON to
the model. The deterministic verdict never made it into the payload: with the
offline planner the summary reported "no dangling candidates" while
`pages.klarna.com` pointed at `klarnabank.mktoweb.com`, which returns
NXDOMAIN (DNS status 3). The live Gemini model did dig the answer out of the
raw JSON — at 7.1x the input tokens. v2 caches DNS answers per run and
sends one compact line per host, verdict first. Raw run records:
`run-v1-live.json`, `run-v2-live.json` (offline: `run-v1.json`, `run-v2.json`).

## Tracing

Manual Sentry Agent Tracing spans: `gen_ai.invoke_agent` wrapping one
`gen_ai.execute_tool` span per DNS tool call (arguments, compact result,
cache-hit flag), plus `GoogleGenAIIntegration` for real Gemini calls
(model, token usage). A conversation ID groups runs in Sentry's
Conversations view. Offline runs set `scout.model_mode=offline` and
`scout.tokens_estimated=true` — they never masquerade as model calls.

## Tests

```bash
python -m pytest -q tests/
```
