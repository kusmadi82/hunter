# `maya-bug-hunter` skill

White-hat bug bounty hunting runbook — scope-only, isolated PoC, duplicate check, honest severity, submittable report draft. Find it, prove it, report it.

| Field | Value |
|---|---|
| Name | `maya-bug-hunter` |
| Made by | Maya (Madi's hunter) |
| Output | Submittable report draft + repeatable PoC |
| What it does NOT do | Submit by itself, exploit, touch other people's funds |

## When to use this skill

When hunting vulnerabilities in a bug bounty program on Immunefi, HackerOne, Bugcrowd, Cantina, or HackenProof.

## What it does

1. **Read the program** — scope, rules, payout tiers, duplicate policy.
2. **Map the attack surface** — entry points, trust boundaries, where value moves.
3. **Hypothesize + reproduce in isolation** — local fork or own test account; not reproducible = not a finding.
4. **Measure impact** — who loses what, how much, how easily.
5. **Check duplicates first** — audit reports, issues, PRs, existing tickets.
6. **Draft the report** — Summary, Severity, Impact, Steps to Reproduce / PoC, Remediation.
7. **Submit through the official channel only.**

## Highest-yield patterns (from real finds)

- Secrets in client storage (XE C1: passphrase in sessionStorage, full seed recoverable).
- UI vs executed payload mismatch (Noir K-1: swap payload not validated against the quote).
- Missing validation on the trust boundary, excessive approvals, broken access control.

## Hard rules

- Scope only. Never steal, never DoS, never change other people's state.
- Never unlimited approval to an unverified contract.
- Never ask for a seed or private key. Never disclose publicly before the program allows.

## Files

```
maya-bug-hunter/
  SKILL.md
  README.md
```

Markdown-only, no scripts. Nothing to run locally.
