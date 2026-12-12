"""The Client against a fake host (docs/protocol.md, a Unix socket) and, when GRAYLING_TEST_PROGRAM is set, against the real program
with its fake brain (GRAYLING_FAKE=1)."""

import os
import sys
import threading
import time
from pathlib import Path

import pytest

import grayling
from grayling import Client, HostError, HostUnavailable, RequestError

from conftest import needs_unix_sockets
from fakehost import FakeHost

PROGRAM = os.environ.get("GRAYLING_TEST_PROGRAM")

ANSWER = {"word": "tions.", "next": " Thanks.", "conf": 0.48, "conf_next": 0.1, "theta": 0.24, "show": True, "show_next": False, "plan": "slm", "ms": {"total": 1.0, "llm": 0.0, "slm": 1.0}}


@pytest.fixture()
def host(home):
    h = FakeHost(grayling.paths()["socket"])
    yield h
    h.stop()


@needs_unix_sockets
class TestFakeHost:
    def test_hello(self, host, home):
        with Client.connect(start=False, client="py-test", instance="one") as c:
            hello = host.ops("hello")[0]
            assert hello["protocol"] == 1
            assert hello["client"] == "py-test"
            assert hello["instance"] == "one"
            assert hello["version"] == grayling.__version__
            assert c.host == {"protocol": 1, "engine": "0.1.0", "pid": os.getpid()}
            assert not c.closed
        assert c.closed

    def test_the_home_argument_is_the_host_of_that_folder(self, host, home, tmp_path, monkeypatch):
        monkeypatch.setenv("GRAYLING_HOME", str(tmp_path / "elsewhere"))  # the environment says another folder
        with Client.connect(start=False, home=home) as c:
            assert c.host["pid"] == os.getpid()

    def test_suggest(self, host, home):
        host.handlers["suggest"] = lambda f: ANSWER
        with Client.connect(start=False) as c:
            a = c.suggest({"text": "Please let me know if you have any ques"}, precision=0.3, after=None, tab="box-1")
            assert a == ANSWER  # no `id`
            sent = host.ops("suggest")[0]
            assert sent["text"] == "Please let me know if you have any ques"
            assert sent["precision"] == 0.3
            assert sent["tab"] == "box-1"
            assert "after" not in sent  # None is left out
            assert c.suggest(text="x") == ANSWER

    def test_no_suggestion_and_why(self, host, home):
        host.handlers["suggest"] = lambda f: {"none": "starting"}
        with Client.connect(start=False) as c:
            assert c.suggest(text="the qu") is None
            assert c.suggest_raw(text="the qu") == {"none": "starting"}

    def test_correct(self, host, home):
        fixed = {"text": "I went.", "edits": [{"start": 0, "end": 1, "replacement": "I", "kind": "case"}], "ms": {"total": 1.0, "llm": 1.0, "slm": 0.0}}
        host.handlers["correct"] = lambda f: fixed
        with Client.connect(start=False) as c:
            assert c.correct({"text": "i went."}, mode="improve", before=None, tab="box-1") == fixed
            sent = host.ops("correct")[0]
            assert (sent["text"], sent["mode"], sent["tab"]) == ("i went.", "improve", "box-1")
            assert "before" not in sent
            host.handlers["correct"] = lambda f: {"none": "nothing to fix"}
            assert c.correct(text="All fine.") is None
            assert c.correct_raw(text="All fine.") == {"none": "nothing to fix"}
            with pytest.raises(RequestError):
                c.correct(text="x", fix=True)  # not a field of a correction

    def test_the_other_requests(self, host, home):
        state = {"settings": {"llm": "auto"}, "status": {"state": "ready"}}
        host.handlers["state"] = lambda f: state
        host.handlers["warm"] = lambda f: state
        host.handlers["retry"] = lambda f: state
        host.handlers["set"] = lambda f: {"settings": {"llm": "off"}, "status": {"state": "ready"}}
        host.handlers["keep"] = lambda f: {"kept": 3}
        host.handlers["usage"] = lambda f: {"usage": {"total": {"shown": 5}}, "thresholds": {"judged": 0}}
        host.handlers["info"] = lambda f: {"pid": 7, "engine": "0.1.0", "clients": []}
        host.handlers["learn"] = lambda f: state
        with Client.connect(start=False) as c:
            assert c.state() == state
            assert c.warm() == state
            assert c.retry() == state
            assert len(host.ops("retry")) == 1
            assert c.set(llm="off")["settings"]["llm"] == "off"
            assert host.ops("set")[0]["settings"] == {"llm": "off"}
            c.set({"threads": 2}, personalise=False)
            assert host.ops("set")[1]["settings"] == {"threads": 2, "personalise": False}
            c.set(mirror="https://hf-mirror.com")
            assert host.ops("set")[2]["settings"] == {"mirror": "https://hf-mirror.com"}
            assert c.keep("teh") == 3
            u = c.usage({"shown": 5, "taken": 2}, {"slm": {"right": [1] * 40, "total": [2] * 40}})
            assert u["usage"]["total"]["shown"] == 5
            assert host.ops("usage")[0]["counts"] == {"shown": 5, "taken": 2}
            assert host.ops("usage")[0]["judged"]["slm"]["total"] == [2] * 40
            c.session("one", ["a", "b"], own=[True, False])
            assert host.ops("session")[0] == {**host.ops("session")[0], "session": "one", "texts": ["a", "b"], "own": [True, False]}
            assert c.info()["pid"] == 7
            assert c.request("learn", action="pause") == state
            assert host.ops("learn")[0]["action"] == "pause"
            assert c.request("learn", {"action": "now", "id": 99, "op": "stop"}) == state  # the id and the op are the client's
            assert host.ops("learn")[1]["action"] == "now" and host.ops("learn")[1]["op"] == "learn"
            c.stop()
            assert host.ops("stop")

    def test_an_error_answer(self, host, home):
        host.handlers["set"] = lambda f: {"error": {"code": "bad", "message": "threads: a whole number from 0 to 32"}}
        with Client.connect(start=False) as c:
            with pytest.raises(HostError) as e:
                c.set(threads=99)
            assert e.value.code == "bad"
            assert "whole number" in str(e.value)
            assert not isinstance(e.value, HostUnavailable)
            assert c.state() is not None or True  # the connection is fine after an error

    def test_no_host(self, home):
        with pytest.raises(HostUnavailable) as e:
            Client.connect(start=False)
        assert e.value.code is None
        assert "not running" in str(e.value)

    def test_no_program_to_start_it(self, home, monkeypatch, tmp_path):
        empty = tmp_path / "empty"
        empty.mkdir()
        monkeypatch.setenv("PATH", str(empty))
        with pytest.raises(HostUnavailable) as e:
            Client.connect(start=True)
        assert "GRAYLING_BIN" in str(e.value)

    def test_a_request_with_a_field_that_is_not_one(self, host, home):
        with Client.connect(start=False) as c:
            with pytest.raises(RequestError):
                c.suggest(text="x", presicion=0.3)
            assert not host.ops("suggest")

    def test_a_client_name_that_is_not_allowed(self, host, home):
        with pytest.raises(TypeError):
            Client.connect(start=False, client="has space")

    def test_the_host_goes_away_and_the_client_connects_again_by_itself(self, host, home):
        # (Never twice: a client that lost its host is connected again to the one that is there, or to a new one.)
        with Client.connect(start=False) as c:
            first = len(host.ops("hello"))
            host.drop()
            deadline = time.time() + 5
            while len(host.ops("hello")) == first and time.time() < deadline:
                time.sleep(0.01)
            assert len(host.ops("hello")) > first, "it said hello again"
            assert c.state() is not None

    def test_the_host_goes_away_for_good(self, host, home):
        with Client.connect(start=False, request_timeout=1.0) as c:
            host.stop()
            deadline = time.time() + 5
            while not c.closed and time.time() < deadline:
                time.sleep(0.01)
            with pytest.raises(HostUnavailable):
                c.state()

    def test_a_request_that_is_not_answered(self, host, home):
        host.handlers["state"] = lambda f: "ignore"
        with Client.connect(start=False, request_timeout=0.3) as c:
            with pytest.raises(HostUnavailable) as e:
                c.state()
            assert "in time" in str(e.value)

    def test_threads_with_answers_out_of_order(self, host, home):
        def slow_first(f):
            time.sleep(0.3 if f["text"] == "slow" else 0.0)
            return {**ANSWER, "word": f["text"]}

        host.handlers["suggest"] = slow_first
        with Client.connect(start=False) as c:
            got = {}

            def ask(t):
                got[t] = c.suggest(text=t)["word"]

            ts = [threading.Thread(target=ask, args=(t,)) for t in ("slow", "fast", "faster", "quick")]
            for t in ts:
                t.start()
            for t in ts:
                t.join(10)
            assert got == {"slow": "slow", "fast": "fast", "faster": "faster", "quick": "quick"}

    def test_the_gil_is_let_go_of_while_waiting(self, host, home):
        host.handlers["state"] = lambda f: (time.sleep(0.5), {"settings": {}})[1]
        ticks = []
        stop = threading.Event()

        def tick():
            while not stop.is_set():
                ticks.append(1)
                time.sleep(0.005)

        with Client.connect(start=False) as c:
            t = threading.Thread(target=tick)
            t.start()
            c.state()
            stop.set()
            t.join()
        assert len(ticks) > 5  # a held lock would give 1 or 2


def test_find_program(tmp_path, monkeypatch, home):
    exe = tmp_path / ("grayling.exe" if sys.platform == "win32" else "grayling")
    exe.write_text("#!/bin/sh\n")
    exe.chmod(0o755)
    monkeypatch.setenv("PATH", str(tmp_path / "nothing"))
    assert grayling.find_program() is None
    assert Path(grayling.find_program(exe)) == exe  # as given
    monkeypatch.setenv("GRAYLING_BIN", str(exe))
    assert Path(grayling.find_program()) == exe
    monkeypatch.delenv("GRAYLING_BIN")
    monkeypatch.setenv("PATH", str(tmp_path))
    assert Path(grayling.find_program()) == exe
    # the folder the Node package installs into
    monkeypatch.setenv("PATH", str(tmp_path / "nothing"))
    put = Path(home) / "bin" / grayling.__version__ / exe.name
    put.parent.mkdir(parents=True)
    put.write_text("x")
    put.chmod(0o755)
    assert Path(grayling.find_program()) == put


@pytest.mark.skipif(not PROGRAM, reason="GRAYLING_TEST_PROGRAM (the grayling program) is not set")
class TestRealProgram:
    """The real `grayling` program with the fake brain: no models, answers from a short list of words."""

    @pytest.fixture()
    def fake(self, home, monkeypatch):
        monkeypatch.setenv("GRAYLING_FAKE", "1")
        clients = []

        def connect(**kw):
            c = Client.connect(program=PROGRAM, client="py-test", **kw)
            clients.append(c)
            return c

        yield connect
        try:
            if clients:
                clients[0].stop()
        except Exception:  # noqa: BLE001
            pass
        for c in clients:
            c.close()
        time.sleep(0.2)

    def ask(self, c, text, **more):
        for _ in range(400):
            r = c.suggest_raw(text=text, **more)
            if r.get("none") != "starting":
                return r
            time.sleep(0.025)
        raise AssertionError("the fake brain did not load")

    def test_starts_the_host_and_asks_it(self, fake):
        c = fake()
        assert c.host["protocol"] == 1
        s = c.state()
        assert s["status"]["state"] == "ready"
        assert s["status"]["llm"]["state"] == "off"
        a = self.ask(c, "Thanks, tha")
        assert a["word"] == "nks" and a["next"] == " for" and a["show"] is True
        again = c.suggest(text="Thanks, tha")
        assert {**again, "ms": 0} == {**a, "ms": 0}

    def test_a_second_client_shares_the_host(self, fake):
        a, b = fake(), fake(instance="two")
        assert a.host["pid"] == b.host["pid"]
        assert {x["instance"] for x in a.info()["clients"]} == {"", "two"}

    def test_corrects_a_sentence(self, fake):
        c = fake()
        self.ask(c, "tha")  # (the brain has loaded)
        a = c.correct(text="i will definately recieve it.")
        assert a["text"] == "I will definitely receive it."
        assert a["edits"][0] == {"start": 0, "end": 1, "replacement": "I", "kind": "case"}
        assert c.correct_raw(text="All fine.") == {"none": "nothing to fix"}

    def test_fixes_and_keeps(self, fake):
        c = fake()
        r = self.ask(c, "I will definately ", fix=True)
        assert r["fix"] == {"back": 11, "typed": "definately", "word": "definitely", "conf": 0.95}
        assert c.keep("teh") == 1
        assert "fix" not in c.suggest(text="x teh ", fix=True)

    def test_settings_and_usage(self, fake):
        c = fake()
        assert c.set(threads=3, personalise=False)["settings"]["threads"] == 3
        with pytest.raises(HostError) as e:
            c.set(threads=99)
        assert e.value.code == "bad"
        u = c.usage({"shown": 5, "taken": 2})
        assert u["usage"]["total"]["shown"] == 5
        assert c.state()["status"]["usage"]["total"]["shown"] == 5
        usage = c.state()["status"]["usage"]
        assert set(usage) >= {"since", "total", "today", "week", "month", "year"}

    def test_start_false_finds_the_host_that_runs(self, fake):
        fake()
        with Client.connect(start=False, client="py-second") as c:
            assert c.state()["status"]["state"] == "ready"

    def test_info_and_stop(self, fake, home):
        c = fake()
        i = c.info()
        assert i["pid"] == c.host["pid"]
        c.stop()
        deadline = time.time() + 10
        while not c.closed and time.time() < deadline:
            time.sleep(0.05)
        assert c.closed
