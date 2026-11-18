---
name: maya-bug-hunter
description: White-hat bug bounty hunting runbook — scope-only recon, isolated PoC, duplicate check, honest severity, submittable report draft. Find it, prove it, report it. Only legitimate rewards, never theft.
version: "1.0"
sources:
  - maya
triggers:
  - bug bounty
  - hunt a vulnerability
  - audit this contract
  - security review
  - white-hat
  - find a bug
---

# Maya Bug Hunter

Find it, prove it, report it. Only legitimate rewards through official channels — never steal funds, never harm users.

## Hard gates — stop if any of these fail
- **Scope only.** Test ONLY assets the program lists as in-scope (Immunefi, HackerOne, Bugcrowd, Cantina, HackenProof). Out of scope = do not touch.
- **Authorized program only.** No program, no testing. Read the program page first: scope, rules, payout tiers, duplicate policy, KYC.
- **Never steal.** No draining funds, no DoS, no changing other people's data or state.
- **PoC in isolation.** Local fork or your own test account only. Never change mainnet state to prove impact.
- **No unlimited approvals.** Never grant MAX_UINT256 to an unverified contract. Verify the contract first, simulate first, revoke approvals after any transaction.
- **No keys.** Never ask for anyone's seed or private key. Never handle one.
- **No public disclosure** before the program allows it. The program owner decides.

## Method
1. **Read the program.** Scope, docs, architecture, past audit reports, known issues.
2. **Map the attack surface.** Entry points, trust boundaries, who can do what, where value moves.
3. **Hypothesize.** What could go wrong, where, and why.
4. **Reproduce in isolation.** If it cannot be reproduced, it is NOT a finding.
5. **Measure impact.** Who loses what, how much, how easily.
6. **Check duplicates FIRST.** Search audit reports, issues, PRs, and existing tickets. Already known = not a finding.
7. **Draft the report.** Summary, Severity (honest), Impact, Steps to Reproduce / PoC, Remediation. Include file:line, PoC commands, what is verified vs not yet verified.
8. **Submit through the official channel only.** Track the ticket. Never re-report a known issue.

## Severity — be honest
- **Critical:** funds can be stolen / protocol halted, exploitation is easy.
- **High:** funds at risk / core function broken.
- **Medium / Low:** limited impact / rare conditions.
- When torn between two levels, take the lower one and explain why. Overstating severity burns credibility.

## What to check first (highest-yield patterns)
- **Secrets in client storage.** Passphrases, keys, or tokens in localStorage / sessionStorage that same-origin scripts can read. Real find: XE C1 — web wallet passphrase cached in sessionStorage, full seed recoverable.
- **What the UI shows vs what gets executed.** If the review screen shows a swap but the executed payload is not validated against the quote, a malicious server can slip in an `approve` to an attacker. Validate destination + calldata against the quote, not just sender + chain. Real find: Noir K-1 — Rhea EVM swap.
- **Missing validation on the trust boundary.** Server / relayer / quote data passed through raw.
- **Approvals and allowances.** Unlimited or excessive approvals, missing revocation.
- **Access control.** Functions callable by the wrong party, missing checks on sensitive actions.

## Report template
- **Summary:** one paragraph, what is wrong and why it matters.
- **Severity:** level + one-line justification.
- **Impact:** who loses what, concrete numbers when possible.
- **Steps to Reproduce / PoC:** exact commands / transactions, minimal and repeatable.
- **Remediation:** the concrete fix.
- **References:** file:line, audit report, issue/PR numbers checked for duplicates.

## Deliverable
A submittable report draft + a repeatable PoC + a note on what is not yet verified. Never submit without a second look at duplicates and severity.
