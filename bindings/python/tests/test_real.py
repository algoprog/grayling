"""The real release of the small model (this computer only): the model card's seven texts, and the Python engine's answers
(dev/real/real.json, the run "slm marg", the first 200 requests)."""

import json

import pytest

from grayling import Engine, pins

from conftest import REAL_JSON, REAL_RELEASE

pytestmark = pytest.mark.skipif(not REAL_RELEASE.exists(), reason="the real release is not on this computer")

CARD = [
    ("Please let me know if you have any ques", "tions.", 0.48, " Thanks.", False),
    ("Buenos días, quería preguntarte si podrías enviarme el docu", "mento", 0.77, " de", False),
    ("Können Sie mir bitte die Unterla", "gen", 0.86, " für", False),
    ("Je vous remercie pour votre réponse rapi", "de.", 0.49, " Je", True),
    ("Hvala vam na pomoći, javit ću vam se uskoro s više informa", "cija", 0.40, " o", False),
    ("Dziękuję bardzo za pomo", "cą", 0.45, " tego", False),
    ("Thank you for your ", "help.", 0.06, "", False),
]


@pytest.fixture(scope="module")
def marg():
    return Engine.load(REAL_RELEASE, threads=2)


@pytest.fixture(scope="module")
def greedy():
    return Engine.load(REAL_RELEASE, threads=2, word_conf="greedy")


def test_the_release_is_the_pinned_one(marg):
    assert marg.pinned
    assert marg.model == "base"
    assert marg.calibration == pins()["calibration_marg"]


def test_the_model_cards_seven_texts_the_card_way(greedy):
    """The card's confidences are along the decoded tokens ("greedy") at the thresholds of calibration.json (0.3: 0.2391)."""
    assert greedy.calibration["slm"]["0.3"] == 0.2391
    for text, word, conf, nxt, show_next in CARD:
        a = greedy.suggest({"surface": "text", "text": text, "precision": 0.3})
        assert a["word"] == word, text
        assert round(a["conf"], 2) == conf, text
        assert a["theta"] == 0.2391
        assert a["show"] is (text != "Thank you for your "), text
        assert a["next"] == nxt, text
        assert a["show_next"] is show_next, text


def test_the_model_cards_seven_texts_the_default_way(marg):
    for text, word, _, _, _ in CARD:
        a = marg.suggest(text=text, precision=0.3)
        assert a["word"] == word, text
        assert a["theta"] == 0.2397


def test_a_word_typed_wrong(marg):
    a = marg.suggest(text="I will definately ", fix=True)
    assert a["fix"]["typed"] == "definately" and a["fix"]["word"] == "definitely"
    assert a["fix"]["back"] == 11


@pytest.mark.skipif(not REAL_JSON.exists(), reason="real.json is not on this computer")
def test_the_python_engines_answers_on_real_requests():
    g = json.loads(REAL_JSON.read_text(encoding="utf-8"))
    run = next(r for r in g["runs"] if r["name"] == "slm" and r["word_conf"] == "marg")
    engine = Engine.load(REAL_RELEASE, threads=2, fix=True, word_conf="marg")
    s = g["session"]
    engine.session(s["id"], s["texts"], s["own"])

    def close(a, b, rel=1e-3, abs_=1e-7):
        return abs(a - b) <= abs_ or abs(a - b) <= rel * max(abs(a), abs(b))

    bad = []
    n = 200
    for i, (req, want) in enumerate(zip(g["requests"][:n], run["answers"][:n])):
        got = engine.suggest(req)
        for k in ("word", "next", "plan", "show", "show_next"):
            if want[k] != got[k]:
                bad.append("#%d %r %s: want %r got %r" % (i, req["text"], k, want[k], got[k]))
        for k in ("conf", "conf_next"):
            if not close(want[k], got[k]):
                bad.append("#%d %r %s: want %r got %r" % (i, req["text"], k, want[k], got[k]))
        if not close(want["theta"], got["theta"], 0, 1e-9):
            bad.append("#%d theta: want %r got %r" % (i, want["theta"], got["theta"]))
        for k in ("lang", "model", "rows"):
            if want.get(k, 0 if k == "rows" else None) != got.get(k, 0 if k == "rows" else None):
                bad.append("#%d %r %s: want %r got %r" % (i, req["text"], k, want.get(k), got.get(k)))
        wf, gf = want.get("fix"), got.get("fix")
        if (wf is None) != (gf is None) or (wf and (wf["back"], wf["typed"], wf["word"]) != (gf["back"], gf["typed"], gf["word"])):
            bad.append("#%d %r fix: want %r got %r" % (i, req["text"], wf, gf))
    assert not bad, "%d differences in %d requests:\n%s" % (len(bad), n, "\n".join(bad[:20]))
