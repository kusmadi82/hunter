#!/usr/bin/env python3
"""Dangling DNS Scout — a small agent that checks whether a hostname's CNAME
target still resolves, traced with Sentry Agent Tracing.

Modes:
  --mode v1   first version: re-queries DNS for every step and feeds the raw
              DNS-over-HTTPS JSON back to the model (verbose, wasteful).
  --mode v2   fixed version: caches DNS answers per run and feeds the model a
              compact one-line tool result.

Model: Gemini via the Google Gen AI SDK when GEMINI_API_KEY is set.
Without a key it runs an offline planner that emits the same tool calls, so
the DNS tools and the span tree can be exercised with zero API keys. Offline
runs are labelled scout.model_mode=offline in Sentry and never pretend to be
model calls: their token counts are character-based estimates, flagged as such.

Tracing: manual Sentry Agent Tracing spans (gen_ai.invoke_agent /
gen_ai.execute_tool) plus GoogleGenAIIntegration for real model calls.
Set SENTRY_DSN to send traces; without it, spans are captured locally and a
summary is printed (and written with --out).
"""
import argparse
import json
import os
import sys
import time
import urllib.parse
import urllib.request
import uuid

AGENT_NAME = "Dangling DNS Scout"
MODEL = os.environ.get("SCOUT_MODEL", "gemini-3.5-flash-lite")
DOH = "https://dns.google/resolve"


# ---------------------------------------------------------------- DNS tools
def doh_query(name, rtype):
    """One DNS-over-HTTPS query. Returns (status, answers list)."""
    qs = urllib.parse.urlencode({"name": name, "type": rtype})
    req = urllib.request.Request(
        f"{DOH}?{qs}", headers={"accept": "application/dns-json"}
    )
    with urllib.request.urlopen(req, timeout=10) as resp:
        data = json.loads(resp.read().decode())
    return data.get("Status", -1), data.get("Answer", []), data


def tool_dns_cname(host, cache):
    """Tool: what does `host` CNAME to (if anything)?"""
    if cache is not None and ("CNAME", host) in cache:
        return cache[("CNAME", host)], True
    status, answers, raw = doh_query(host, "CNAME")
    target = None
    for a in answers:
        if a.get("type") == 5:  # CNAME
            target = a["data"].rstrip(".")
            break
    result = {"host": host, "cname": target, "dns_status": status, "raw": raw}
    if cache is not None:
        cache[("CNAME", host)] = result
    return result, False


def tool_dns_resolves(host, cache):
    """Tool: does `host` resolve to an address (A/AAAA) at all?"""
    if cache is not None and ("A", host) in cache:
        return cache[("A", host)], True
    status, answers, raw = doh_query(host, "A")
    addrs = [a["data"] for a in answers if a.get("type") == 1]
    result = {
        "host": host,
        "resolves": bool(addrs),
        "addresses": addrs,
        "dns_status": status,  # 3 = NXDOMAIN
        "raw": raw,
    }
    if cache is not None:
        cache[("A", host)] = result
    return result, False


def classify(cname_result, target_result):
    """Deterministic verdict, so the model never invents the finding."""
    if not cname_result["cname"]:
        return "no-cname", "host has no CNAME record"
    if target_result and not target_result["resolves"]:
        return (
            "dangling-candidate",
            f"CNAME target {cname_result['cname']} does not resolve "
            f"(DNS status {target_result['dns_status']})",
        )
    return "healthy", f"CNAME target {cname_result['cname']} resolves"


# ------------------------------------------------------------------- model
def est_tokens(text):
    return max(1, len(text) // 4)


def model_summarize(findings_text, mode):
    """One model call that turns tool findings into a short report.

    Returns (text, usage dict, is_real_model_call).
    """
    prompt = (
        "You are a DNS security scout. Summarize these findings in at most "
        "120 words. A 'dangling-candidate' means a CNAME points at a name "
        "that no longer resolves — flag it for manual verification, do not "
        "claim a takeover is proven.\n\n" + findings_text
    )
    if os.environ.get("SCOUT_MODEL_VIA_CONNECTOR"):
        # Live run through a credential surrogate: the real Gemini key never
        # enters this process; the platform swaps it in on the approved host.
        sys.path.insert(0, "/opt/muse/skills/custom-connector-setup/bin")
        from dynamic_credentials import add_surrogate_to_request, read_json_response

        body = json.dumps(
            {"contents": [{"parts": [{"text": prompt}]}]}
        ).encode()
        req = urllib.request.Request(
            "https://generativelanguage.googleapis.com/v1beta"
            f"/models/{MODEL}:generateContent",
            data=body, method="POST",
        )
        req.add_header("Content-Type", "application/json")
        add_surrogate_to_request(
            req, "custom.gemini", allowed_hosts=["generativelanguage.googleapis.com"]
        )
        with urllib.request.urlopen(req, timeout=60) as resp:
            out = read_json_response(resp)
        parts = out["candidates"][0]["content"]["parts"]
        usage = out.get("usageMetadata", {})
        return "".join(p.get("text", "") for p in parts), {
            "input_tokens": usage.get("promptTokenCount", 0),
            "output_tokens": usage.get("candidatesTokenCount", 0),
            "estimated": False,
        }, True

    api_key = os.environ.get("GEMINI_API_KEY")
    if not api_key:
        lines = [l for l in findings_text.splitlines() if "dangling" in l]
        text = (
            "[offline planner] "
            + (f"{len(lines)} dangling candidate(s) need manual verification: "
               + "; ".join(lines) if lines else "no dangling candidates found.")
        )
        return text, {
            "input_tokens": est_tokens(prompt),
            "output_tokens": est_tokens(text),
            "estimated": True,
        }, False

    from google import genai  # imported lazily; offline mode needs no SDK

    client = genai.Client(api_key=api_key)
    resp = client.models.generate_content(model=MODEL, contents=prompt)
    usage = getattr(resp, "usage_metadata", None)
    return resp.text, {
        "input_tokens": getattr(usage, "prompt_token_count", 0) or 0,
        "output_tokens": getattr(usage, "candidates_token_count", 0) or 0,
        "estimated": False,
    }, True


# ------------------------------------------------------------------- agent
def run(hosts, mode):
    import sentry_sdk

    dsn = os.environ.get("SENTRY_DSN")
    integrations = []
    if os.environ.get("GEMINI_API_KEY"):
        from sentry_sdk.integrations.google_genai import GoogleGenAIIntegration

        integrations.append(GoogleGenAIIntegration())
    sentry_sdk.init(
        dsn=dsn,
        traces_sample_rate=1.0,
        data_collection={"gen_ai": {"inputs": True, "outputs": True}},
        integrations=integrations,
    )
    conversation_id = f"scout-{uuid.uuid4().hex[:12]}"
    try:
        sentry_sdk.ai.set_conversation_id(conversation_id)
    except Exception:
        pass

    cache = {} if mode == "v2" else None
    stats = {"tool_calls": 0, "cache_hits": 0, "tool_seconds": 0.0,
             "model_seconds": 0.0, "payload_chars": 0}
    findings = []

    def traced_tool(name, fn, arg):
        with sentry_sdk.start_span(
            name=f"execute_tool {name}",
            attributes={
                "sentry.op": "gen_ai.execute_tool",
                "gen_ai.operation.name": "execute_tool",
                "gen_ai.tool.name": name,
                "gen_ai.agent.name": AGENT_NAME,
                "gen_ai.tool.call.arguments": json.dumps({"host": arg}),
            },
        ) as span:
            t0 = time.time()
            result, cached = fn(arg, cache)
            stats["tool_seconds"] += time.time() - t0
            stats["tool_calls"] += 1
            stats["cache_hits"] += int(cached)
            span.set_attribute("scout.cache_hit", cached)
            compact = {k: v for k, v in result.items() if k != "raw"}
            span.set_attribute(
                "gen_ai.tool.call.result", json.dumps(compact)
            )
            return result

    with sentry_sdk.start_span(
        name=f"invoke_agent {AGENT_NAME}",
        attributes={
            "sentry.op": "gen_ai.invoke_agent",
            "gen_ai.operation.name": "invoke_agent",
            "gen_ai.agent.name": AGENT_NAME,
            "gen_ai.provider.name": "google",
            "gen_ai.request.model": MODEL,
            "scout.mode": mode,
            "scout.model_mode": "gemini"
            if (os.environ.get("GEMINI_API_KEY")
                or os.environ.get("SCOUT_MODEL_VIA_CONNECTOR"))
            else "offline",
        },
    ) as agent_span:
        for host in hosts:
            cname = traced_tool("dns_cname", tool_dns_cname, host)
            target = None
            if cname["cname"]:
                target = traced_tool("dns_resolves", tool_dns_resolves,
                                     cname["cname"])
                if mode == "v1":
                    # v1 bug: re-verify the same host again "to be sure",
                    # and ship the full raw DoH JSON to the model each time.
                    traced_tool("dns_cname", tool_dns_cname, host)
                    traced_tool("dns_resolves", tool_dns_resolves,
                                cname["cname"])
            verdict, why = classify(cname, target)
            if mode == "v1":
                payload = json.dumps(
                    {"cname": cname, "target": target}, default=str
                )
            else:
                payload = f"{host}: {verdict} — {why}"
            stats["payload_chars"] += len(payload)
            findings.append(payload)

        findings_text = "\n".join(findings)
        t0 = time.time()
        if os.environ.get("SCOUT_MODEL_VIA_CONNECTOR"):
            # No SDK integration on this path, so the chat span is manual:
            # same gen_ai.* attributes Sentry Agent Tracing reads.
            with sentry_sdk.start_span(
                name=f"chat {MODEL}",
                attributes={
                    "sentry.op": "gen_ai.chat",
                    "gen_ai.operation.name": "chat",
                    "gen_ai.provider.name": "google",
                    "gen_ai.request.model": MODEL,
                    "gen_ai.agent.name": AGENT_NAME,
                    "gen_ai.input.messages": json.dumps(
                        [{"role": "user", "content": findings_text}]
                    ),
                },
            ) as chat_span:
                summary, usage, real = model_summarize(findings_text, mode)
                chat_span.set_attribute(
                    "gen_ai.usage.input_tokens", usage["input_tokens"])
                chat_span.set_attribute(
                    "gen_ai.usage.output_tokens", usage["output_tokens"])
                chat_span.set_attribute(
                    "gen_ai.output.messages",
                    json.dumps([{"role": "assistant", "content": summary}]),
                )
        else:
            summary, usage, real = model_summarize(findings_text, mode)
        stats["model_seconds"] = time.time() - t0
        agent_span.set_attribute("gen_ai.usage.input_tokens",
                                 usage["input_tokens"])
        agent_span.set_attribute("gen_ai.usage.output_tokens",
                                 usage["output_tokens"])
        agent_span.set_attribute("scout.tokens_estimated", usage["estimated"])
        agent_span.set_attribute("scout.tool_calls", stats["tool_calls"])
        agent_span.set_attribute("scout.cache_hits", stats["cache_hits"])

    sentry_sdk.flush(timeout=5)
    return {
        "mode": mode,
        "conversation_id": conversation_id,
        "hosts": hosts,
        "findings": findings,
        "summary": summary,
        "usage": usage,
        "real_model_call": real,
        "stats": stats,
        "traces_sent_to_sentry": bool(dsn),
    }


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("hosts", nargs="+", help="hostnames to check")
    ap.add_argument("--mode", choices=["v1", "v2"], default="v2")
    ap.add_argument("--out", help="write JSON result to this path")
    args = ap.parse_args(argv)
    result = run(args.hosts, args.mode)
    print(result["summary"])
    print(
        f"[{args.mode}] tool_calls={result['stats']['tool_calls']} "
        f"cache_hits={result['stats']['cache_hits']} "
        f"payload_chars={result['stats']['payload_chars']} "
        f"input_tokens={result['usage']['input_tokens']}"
        f"{' (est.)' if result['usage']['estimated'] else ''} "
        f"traces_sent={result['traces_sent_to_sentry']}"
    )
    if args.out:
        with open(args.out, "w") as f:
            json.dump(result, f, indent=2)
    return 0


if __name__ == "__main__":
    sys.exit(main())
