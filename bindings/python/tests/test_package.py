import json
import subprocess
import sys
from pathlib import Path

import grayling

from conftest import GOLDEN


def test_the_package_is_typed():
    here = Path(grayling.__file__).parent
    assert (here / "py.typed").exists()
    assert (here / "_grayling.pyi").exists()


def test_the_version_is_the_crates():
    root = Path(__file__).resolve().parents[3] / "Cargo.toml"
    if root.exists():  # not in an unpacked sdist
        line = next(l for l in root.read_text().splitlines() if l.startswith("version = "))
        assert grayling.__version__ == line.split('"')[1]


def run(*args, env=None, input=None):
    import os

    return subprocess.run([sys.executable, "-m", "grayling", *args], capture_output=True, text=True, input=input, env={**os.environ, **(env or {})}, timeout=120)


def test_try_prints_a_suggestion(golden):
    # a folder of one's own with its thresholds from calibration.json: greedy
    r = run("try", "the qu", "--model", str(GOLDEN / "tiny"), "--word-conf", "greedy", "--precision", "0.3")
    assert r.returncode == 0, r.stderr
    assert r.stdout.startswith("'the qu'\n   word=")
    assert "next word=" in r.stdout


def test_try_json_and_stdin():
    r = run("try", "--json", "--model", str(GOLDEN / "tiny"), "--word-conf", "greedy", input="the qu\nthe \n")
    assert r.returncode == 0, r.stderr
    lines = [json.loads(l) for l in r.stdout.splitlines()]
    assert [l["text"] for l in lines] == ["the qu", "the "]
    assert all("word" in l for l in lines)


def test_try_without_the_model_says_what_to_do(tmp_path):
    r = run("try", "hello", env={"GRAYLING_HOME": str(tmp_path), "GRAYLING_MODEL_DIR": ""})
    assert r.returncode == 1
    assert "python -m grayling download" in r.stderr


def test_try_with_a_folder_that_is_not_a_release(tmp_path):
    r = run("try", "hello", "--model", str(tmp_path))
    assert r.returncode == 1
    assert r.stderr.startswith("grayling: ")


def test_version():
    r = run("--version")
    assert r.stdout.strip() == "grayling " + grayling.__version__
