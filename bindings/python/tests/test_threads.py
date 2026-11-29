import threading

from grayling import Engine

from conftest import GOLDEN

TEXTS = ["the qu", "the ", "a b", "hello wor", "the quick brown", "x"]


def test_two_threads_at_once(golden):
    engine = Engine.load(GOLDEN / "tiny", threads=1, calibration_marg=golden["calibration_marg"])
    want = {t: engine.suggest(text=t, precision=0.3) for t in TEXTS}
    start = threading.Barrier(2)
    got, errors = [[], []], []

    def work(n):
        try:
            start.wait()
            for i in range(60):
                t = TEXTS[(i + n) % len(TEXTS)]
                got[n].append((t, engine.suggest(text=t, precision=0.3)))
        except BaseException as e:  # noqa: BLE001
            errors.append(e)

    threads = [threading.Thread(target=work, args=(n,)) for n in range(2)]
    for t in threads:
        t.start()
    for t in threads:
        t.join(60)
    assert not errors
    assert [len(g) for g in got] == [60, 60]
    for g in got:
        for text, a in g:
            assert {**a, "ms": 0} == {**want[text], "ms": 0}
    assert engine.requests == len(TEXTS) + 120


def test_the_interpreter_is_not_held_while_the_engine_waits_for_the_language_model(golden):
    """A llama-server that never answers holds the engine for its 2 s time limit: a thread that only counts goes on meanwhile."""
    import socket
    import time

    server = socket.socket()
    server.bind(("127.0.0.1", 0))
    server.listen(4)
    held = []
    threading.Thread(target=lambda: [held.append(server.accept()) for _ in range(4)], daemon=True).start()
    engine = Engine.load(
        GOLDEN / "tiny", llm_url="http://127.0.0.1:%d" % server.getsockname()[1], threads=1, calibration_marg=golden["calibration_marg"]
    )
    ticks = []
    stop = threading.Event()

    def tick():
        while not stop.is_set():
            ticks.append(1)
            time.sleep(0.005)

    t = threading.Thread(target=tick)
    t.start()
    t0 = time.time()
    try:
        a = engine.suggest(text="the qu")
    finally:
        took = time.time() - t0
        stop.set()
        t.join()
        server.close()
    assert a["word"] is not None  # the small model's answer is not lost
    assert took > 1.0, "the engine did not wait for the language model (%.2f s)" % took
    assert len(ticks) > 50, "the other thread was held for %.1f s: %d ticks" % (took, len(ticks))
    assert engine.llm_error
