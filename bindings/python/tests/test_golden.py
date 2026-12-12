"""The tiny golden models: the Python engine's answers (crates/grayling/tests/golden/engine.json), through the Python API.

The runs that need no language model: the small model alone, and with the personal model beside it, each with the greedy and the
whole-word confidence. Every request of each run, in order, the same fields as `golden_engine.rs` checks.
"""

import pytest

from grayling import Engine

from conftest import GOLDEN


def close(a, b):
    return abs(a - b) <= 1e-6 or abs(a - b) <= 1e-4 * max(abs(a), abs(b))


def differences(want, got, word_conf):
    bad = []
    for k in ("word", "next", "plan"):
        if want[k] != got[k]:
            bad.append((k, want[k], got[k]))
    for k in ("conf", "conf_next", "theta"):
        if not close(want[k], got[k]):
            bad.append((k, want[k], got[k]))
    for k in ("show", "show_next"):
        if want[k] != got[k]:
            bad.append((k, want[k], got[k]))
    for k in ("lang", "model"):
        if want.get(k) != got.get(k):
            bad.append((k, want.get(k), got.get(k)))
    if word_conf == "marg" and want.get("rows", 0) != got.get("rows", 0):
        bad.append(("rows", want.get("rows", 0), got.get("rows", 0)))
    wf, gf = want.get("fix"), got.get("fix")
    if (wf is None) != (gf is None):
        bad.append(("fix", wf, gf))
    elif wf is not None:
        same = (
            wf["back"] == gf["back"]
            and wf["typed"] == gf["typed"]
            and wf["word"] == gf["word"]
            and wf.get("open", False) == gf.get("open", False)
            and close(wf["conf"], gf["conf"])
        )
        if not same:
            bad.append(("fix", wf, gf))
    return bad


RUNS = [("slm", "greedy"), ("slm", "marg"), ("personal-slm", "greedy"), ("personal-slm", "marg")]


@pytest.mark.parametrize("name,word_conf", RUNS)
def test_the_python_engines_answers(golden, name, word_conf):
    run = next(r for r in golden["runs"] if r["name"] == name and r["word_conf"] == word_conf)
    assert not run["llm"]
    engine = Engine.load(
        GOLDEN / "tiny",
        personal=GOLDEN / "personal" if run["personal"] else None,
        threads=1,
        fix=True,
        word_conf=word_conf,
        calibration=golden["calibration"],
        calibration_marg=golden["calibration_marg"],
    )
    assert engine.loaded == run["loaded"]
    assert engine.model == run["loaded"]["model"]
    assert engine.pinned is False
    # The answers were made with the misspellings the Python engine had; the engine's own list has grown since (as golden_engine.rs).
    engine._use_misspellings((GOLDEN / "misspellings_python.json").read_text(encoding="utf-8"))
    s = golden["session"]
    engine.session(s["id"], s["texts"], s["own"])
    answers = run["answers"]
    assert len(answers) == len(golden["requests"]) == 335
    bad = []
    for i, (req, want) in enumerate(zip(golden["requests"], answers)):
        got = engine.suggest(req)  # a dict in, a dict out
        bad += ["#%d %r: %s: want %r, got %r" % (i, req["text"], k, w, g) for k, w, g in differences(want, got, word_conf)]
    assert not bad, "%d differ; the first:\n%s" % (len(bad), "\n".join(bad[:20]))
    assert engine.requests == len(answers)


def test_keyword_arguments_give_the_same_answer_as_a_dict(golden):
    engine = Engine.load(GOLDEN / "tiny", threads=1, calibration_marg=golden["calibration_marg"])
    by_dict = engine.suggest({"surface": "text", "text": "the qu", "precision": 0.3, "fix": True})
    by_keywords = engine.suggest(text="the qu", precision=0.3, fix=True, after=None)
    by_both = engine.suggest({"text": "xx"}, text="the qu", precision=0.3, fix=True)  # keywords win
    for other in (by_keywords, by_both):
        assert {**other, "ms": 0} == {**by_dict, "ms": 0}
    assert set(by_dict) >= {"word", "next", "conf", "conf_next", "theta", "show", "show_next", "plan", "ms"}


def test_the_other_methods(golden):
    engine = Engine.load(GOLDEN / "tiny", threads=1, calibration_marg=golden["calibration_marg"])
    assert engine.percentile(0.5) is None
    ids = engine.encode("the quick brown fox")
    assert ids and all(isinstance(i, int) for i in ids)
    engine.suggest(text="the ")
    assert engine.percentile(0.5) is not None
    assert engine.calibration["slm"]
    assert engine.llm_error is None
    engine.set_llm(None)
    assert "Engine" in repr(engine)


def test_a_folder_that_is_not_the_pinned_release_uses_its_own_thresholds(golden):
    engine = Engine.load(GOLDEN / "tiny", threads=1, word_conf="greedy")
    assert engine.pinned is False
    assert engine.calibration == {"mix": {"0.3": 0.2, "0.4": 0.3, "0.5": 0.5}, "llm": {"0.3": 0.25, "0.4": 0.35, "0.5": 0.55}, "slm": {"0.3": 0.1, "0.4": 0.15, "0.5": 0.2}}
