import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import agent  # noqa: E402


def test_classify_dangling():
    verdict, _ = agent.classify(
        {"host": "a.example", "cname": "gone.example.net"},
        {"host": "gone.example.net", "resolves": False, "dns_status": 3},
    )
    assert verdict == "dangling-candidate"


def test_classify_healthy():
    verdict, _ = agent.classify(
        {"host": "a.example", "cname": "live.example.net"},
        {"host": "live.example.net", "resolves": True, "dns_status": 0},
    )
    assert verdict == "healthy"


def test_classify_no_cname():
    verdict, _ = agent.classify({"host": "a.example", "cname": None}, None)
    assert verdict == "no-cname"


def test_offline_summary_is_labelled_estimate(monkeypatch):
    monkeypatch.delenv("GEMINI_API_KEY", raising=False)
    text, usage, real = agent.model_summarize(
        "x.example: dangling-candidate — target gone", "v2"
    )
    assert real is False
    assert usage["estimated"] is True
    assert "offline" in text
