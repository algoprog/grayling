import json
import os
import shutil
import sys
import tempfile
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[3]
GOLDEN = REPO / "crates" / "grayling" / "tests" / "golden"

#: A real release on this computer (read only), and the Python engine's answers on real requests: the tests that use them are skipped
#: where the two are not given.
REAL_RELEASE = Path(os.environ.get("GRAYLING_REAL_RELEASE") or "no-real-release")
REAL_JSON = Path(os.environ.get("GRAYLING_REAL_JSON") or REPO / "dev" / "real" / "real.json")

needs_unix_sockets = pytest.mark.skipif(sys.platform == "win32", reason="the fake host listens on a Unix socket")


@pytest.fixture(scope="session")
def golden():
    return json.loads((GOLDEN / "engine.json").read_text(encoding="utf-8"))


@pytest.fixture()
def home(monkeypatch):
    """A short data folder of its own (a Unix socket path must stay short), and the environment pointing at it."""
    h = tempfile.mkdtemp(prefix="gp-")
    monkeypatch.setenv("GRAYLING_HOME", h)
    for k in ("GRAYLING_BIN", "GRAYLING_MODEL_DIR", "HF_ENDPOINT", "GRAYLING_FAKE"):
        monkeypatch.delenv(k, raising=False)
    yield h
    import grayling

    sock = Path(grayling.paths()["socket"])
    if str(sock).startswith("/tmp/grayling-"):  # the fallback folder for a long path
        shutil.rmtree(sock.parent, ignore_errors=True)
    shutil.rmtree(h, ignore_errors=True)
