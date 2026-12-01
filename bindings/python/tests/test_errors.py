import pytest

import grayling
from grayling import Engine, GraylingError, ModelError, RequestError

from conftest import GOLDEN


@pytest.fixture(scope="module")
def engine():
    return Engine.load(GOLDEN / "tiny", threads=1, word_conf="greedy")


def test_a_folder_that_is_not_a_release(tmp_path):
    with pytest.raises(ModelError) as e:
        Engine.load(tmp_path)
    assert "config.json" in str(e.value)
    assert isinstance(e.value, GraylingError)


def test_a_folder_that_is_not_there(tmp_path):
    with pytest.raises(ModelError):
        Engine.load(tmp_path / "nowhere")


def test_a_file_in_place_of_the_folder(tmp_path):
    f = tmp_path / "model.safetensors"
    f.write_bytes(b"nothing")
    with pytest.raises(ModelError):
        Engine.load(f)


def test_a_release_with_a_broken_file(tmp_path):
    import shutil

    shutil.copytree(GOLDEN / "tiny", tmp_path / "r")
    (tmp_path / "r" / "model.safetensors").write_bytes(b"not a model")
    with pytest.raises(ModelError):
        Engine.load(tmp_path / "r")


def test_a_broken_personal_model_does_not_stop_the_published_one(tmp_path):
    p = tmp_path / "personal"
    p.mkdir()
    (p / "model.safetensors").write_bytes(b"not a model")
    e = Engine.load(GOLDEN / "tiny", personal=p, threads=1, word_conf="greedy")
    assert e.model == "base"
    assert e.loaded["personal_error"]


def test_a_word_conf_that_is_none(tmp_path):
    with pytest.raises(RequestError):
        Engine.load(GOLDEN / "tiny", word_conf="both")


def test_a_table_of_thresholds_that_is_not_one():
    with pytest.raises(RequestError):
        Engine.load(GOLDEN / "tiny", calibration_marg={"slm": "high"})


def test_a_language_model_address_that_is_not_http():
    with pytest.raises(ModelError):
        Engine.load(GOLDEN / "tiny", llm_url="https://example.com")


def test_a_language_model_that_is_not_there_does_not_stop_the_small_one():
    e = Engine.load(GOLDEN / "tiny", llm_url="http://127.0.0.1:9", threads=1, word_conf="greedy")
    a = e.suggest(text="the qu")
    assert a["word"]
    assert a["plan"] == "slm" or a["plan"] in ("mix", "llm", "slm")


@pytest.mark.parametrize(
    "request_",
    [
        {"text": "the qu", "presicion": 0.3},  # a field that is not one
        {"text": "the qu", "precision": "high"},
        {"text": 7},
        {"text": "x", "surface": "newspaper"},
        {"text": "x", "fix": "yes"},
        {"text": "x", "theta": {"slm": "no"}},
        {"text": "x", "want": "everything"},
        {"text": "x", "typed_words": 1.5},
    ],
)
def test_a_bad_request(engine, request_):
    with pytest.raises(RequestError) as e:
        engine.suggest(request_)
    assert isinstance(e.value, ValueError)


def test_a_request_that_is_not_a_dict(engine):
    with pytest.raises(RequestError):
        engine.suggest(["the qu"])
    with pytest.raises(TypeError):
        engine.suggest({"text": object()})


def test_the_engine_is_whole_after_a_bad_request(engine):
    with pytest.raises(RequestError):
        engine.suggest(text="x", precision="no")
    assert engine.suggest(text="the qu")["word"]


def test_the_errors_are_in_the_package():
    for name in ("GraylingError", "ModelError", "RequestError", "LlmError", "DownloadError", "HostError", "HostUnavailable"):
        assert issubclass(getattr(grayling, name), GraylingError)
    assert issubclass(grayling.HostUnavailable, grayling.HostError)


def test_a_word_list_that_is_not_one_is_refused_and_a_words_request_without_a_list_changes_nothing(tmp_path):
    bad = tmp_path / "words.bin"
    bad.write_bytes(b"not a word list")
    with pytest.raises(ModelError):
        Engine.load(GOLDEN / "tiny", threads=1, word_conf="greedy", words=bad)
    e = Engine.load(GOLDEN / "tiny", threads=1, word_conf="greedy")
    plain = e.suggest(text="the qu")
    asked = e.suggest(text="the qu", words={"min_prefix": 1, "m": 5, "lam": 1.0})
    assert (plain["word"], plain["conf"]) == (asked["word"], asked["conf"])
    with pytest.raises(RequestError):
        e.suggest(text="the qu", words={"m": "many"})
