"""download() against a local HTTP server (HF_ENDPOINT) with fake pins: the files, their sizes and SHA-256, resuming, redirects, errors."""

import hashlib
import http.server
import os
import threading
from types import SimpleNamespace

import pytest

import grayling
from grayling import DownloadError, download, gguf_path, is_downloaded, release_dir
import grayling._download as dl

REV = "0123456789abcdef0123456789abcdef01234567"
GREV = "fedcba9876543210fedcba9876543210fedcba98"


def blob(name, size):
    seed = hashlib.sha256(name.encode()).digest()
    return (seed * (size // len(seed) + 1))[:size]


def pin(name, size, frm=None):
    b = blob(name, size)
    return {"from": frm or name, "name": name, "bytes": size, "sha256": hashlib.sha256(b).hexdigest()}


SMALL = [pin("config.json", 300), pin("model.safetensors", 700_000), pin("replay/index.json", 2_000, "replay/index.json"), pin("lid.bin", 50_000)]
GGUFS = {"q8": pin("m-Q8_0.gguf", 400_000), "q4": pin("m-Q4_0.gguf", 250_000)}
FILES = {"/algoprog/tiny/resolve/%s/%s" % (REV, f["from"]): f for f in SMALL}
FILES.update({"/org/gguf/resolve/%s/%s" % (GREV, f["from"]): f for f in GGUFS.values()})


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.log = []  # (path, range header)
        self.mode = {}  # path -> "norange" | "cut" | "wrong" | "404" | "500" | "redirect" | "elsewhere"
        self.cut_once = set()

    @property
    def url(self):
        return "http://127.0.0.1:%d" % self.server_address[1]


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def do_GET(self):
        s = self.server
        path = self.path
        s.log.append((path, self.headers.get("Range")))
        if path.startswith("/cdn"):
            path = path[len("/cdn"):]
        f = FILES.get(path)
        mode = s.mode.get(path)
        if f is None or mode == "404":
            return self.reply(404, b"no")
        if mode == "500":
            return self.reply(500, b"oops")
        if self.path == path and mode == "redirect":
            self.send_response(302)
            self.send_header("Location", "/cdn" + path)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if self.path == path and mode == "elsewhere":
            self.send_response(302)
            self.send_header("Location", "http://example.com/file")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        b = blob(f["name"], f["bytes"])
        if mode == "wrong":
            b = b[:-1] + bytes([b[-1] ^ 1])
        start = 0
        rng = self.headers.get("Range")
        status = 200
        if rng and mode != "norange":
            start = int(rng.split("=")[1].split("-")[0])
            if start >= len(b):
                return self.reply(416, b"")
            status = 206
        body = b[start:]
        self.send_response(status)
        if status == 206:
            self.send_header("Content-Range", "bytes %d-%d/%d" % (start, len(b) - 1, len(b)))
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if mode == "cut" and path not in s.cut_once:
            s.cut_once.add(path)
            self.wfile.write(body[: len(body) // 2])
            self.wfile.flush()
            self.close_connection = True
            return
        self.wfile.write(body)

    def reply(self, code, body):
        self.send_response(code)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


@pytest.fixture()
def server():
    s = Server()
    threading.Thread(target=s.serve_forever, daemon=True).start()
    yield s
    s.shutdown()
    s.server_close()


@pytest.fixture()
def pins(monkeypatch, tmp_path):
    fake = {
        "small": {"repo": "algoprog/tiny", "revision": REV, "files": SMALL, "needs": [], "folder": "suggest-49m-" + REV[:12]},
        "gguf": {"repo": "org/gguf", "revision": GREV, **GGUFS, "folder": "qwen3.5-0.8b-base-" + GREV[:12]},
    }
    monkeypatch.setattr(dl, "_grayling", SimpleNamespace(pins=lambda: fake, paths=lambda: {"cache": str(tmp_path / "default-cache")}))
    return fake


def count(server, path_part):
    return sum(1 for p, _ in server.log if path_part in p)


def test_downloads_every_file_and_checks_them(server, pins, tmp_path):
    seen = []
    d = download(cache=tmp_path / "c", endpoint=server.url, progress=lambda done, total, name: seen.append((done, total, name)))
    assert d == tmp_path / "c" / ("suggest-49m-" + REV[:12])
    for f in SMALL:
        assert (d / f["name"]).read_bytes() == blob(f["name"], f["bytes"])
    assert (d / ".complete").read_text() == REV
    assert not list(d.rglob("*.part"))
    total = sum(f["bytes"] for f in SMALL)
    assert seen[-1][:2] == (total, total)
    assert [s[0] for s in seen] == sorted(s[0] for s in seen)
    assert {s[2] for s in seen} == {f["name"] for f in SMALL}
    assert is_downloaded(tmp_path / "c")
    assert release_dir(tmp_path / "c") == d


def test_what_is_there_is_not_downloaded_again(server, pins, tmp_path):
    download(cache=tmp_path, endpoint=server.url)
    n = len(server.log)
    assert download(cache=tmp_path, endpoint=server.url) == release_dir(tmp_path)
    assert len(server.log) == n


def test_one_file_missing_downloads_only_that_one(server, pins, tmp_path):
    d = download(cache=tmp_path, endpoint=server.url)
    (d / "lid.bin").unlink()
    (d / ".complete").unlink()
    server.log.clear()
    download(cache=tmp_path, endpoint=server.url)
    assert [p.rsplit("/", 1)[1] for p, _ in server.log] == ["lid.bin"]


def test_a_file_with_the_wrong_content_is_replaced(server, pins, tmp_path):
    d = release_dir(tmp_path)
    d.mkdir(parents=True)
    (d / "config.json").write_bytes(b"x" * 300)  # the right size, the wrong content
    download(cache=tmp_path, endpoint=server.url)
    assert (d / "config.json").read_bytes() == blob("config.json", 300)


def test_a_download_that_stopped_is_resumed(server, pins, tmp_path):
    d = release_dir(tmp_path)
    d.mkdir(parents=True)
    f = next(f for f in SMALL if f["name"] == "model.safetensors")
    (d / "model.safetensors.part").write_bytes(blob(f["name"], f["bytes"])[:123_456])
    download(cache=tmp_path, endpoint=server.url)
    assert (d / "model.safetensors").read_bytes() == blob(f["name"], f["bytes"])
    assert [r for p, r in server.log if p.endswith("model.safetensors")] == ["bytes=123456-"]


def test_a_server_that_cannot_resume_starts_the_file_over(server, pins, tmp_path):
    d = release_dir(tmp_path)
    d.mkdir(parents=True)
    f = next(f for f in SMALL if f["name"] == "model.safetensors")
    (d / "model.safetensors.part").write_bytes(b"garbage garbage")
    server.mode["/algoprog/tiny/resolve/%s/model.safetensors" % REV] = "norange"
    download(cache=tmp_path, endpoint=server.url)
    assert (d / "model.safetensors").read_bytes() == blob(f["name"], f["bytes"])


def test_a_connection_that_ends_halfway_is_tried_again(server, pins, tmp_path):
    server.mode["/algoprog/tiny/resolve/%s/model.safetensors" % REV] = "cut"
    d = download(cache=tmp_path, endpoint=server.url)
    f = next(f for f in SMALL if f["name"] == "model.safetensors")
    assert (d / "model.safetensors").read_bytes() == blob(f["name"], f["bytes"])
    assert count(server, "model.safetensors") == 2


def test_a_file_that_is_not_the_pinned_one_is_not_kept(server, pins, tmp_path):
    server.mode["/algoprog/tiny/resolve/%s/lid.bin" % REV] = "wrong"
    with pytest.raises(DownloadError, match="not the file that is pinned"):
        download(cache=tmp_path, endpoint=server.url)
    d = release_dir(tmp_path)
    assert not (d / "lid.bin").exists() and not (d / "lid.bin.part").exists()
    assert not (d / ".complete").exists()
    assert not is_downloaded(tmp_path)


def test_a_missing_file_is_an_error(server, pins, tmp_path):
    server.mode["/algoprog/tiny/resolve/%s/config.json" % REV] = "404"
    with pytest.raises(DownloadError, match="HTTP 404"):
        download(cache=tmp_path, endpoint=server.url)


def test_a_server_that_fails_is_tried_three_times(server, pins, tmp_path, monkeypatch):
    monkeypatch.setattr(dl.time, "sleep", lambda s: None)
    server.mode["/algoprog/tiny/resolve/%s/config.json" % REV] = "500"
    with pytest.raises(DownloadError, match="HTTP 500"):
        download(cache=tmp_path, endpoint=server.url)
    assert count(server, "config.json") == 3


def test_a_redirect_to_another_place_on_this_computer_is_followed(server, pins, tmp_path):
    for f in SMALL:
        server.mode["/algoprog/tiny/resolve/%s/%s" % (REV, f["from"])] = "redirect"
    download(cache=tmp_path, endpoint=server.url)
    assert is_downloaded(tmp_path)
    assert count(server, "/cdn/") == len(SMALL)


def test_a_redirect_to_plain_http_elsewhere_is_refused(server, pins, tmp_path):
    server.mode["/algoprog/tiny/resolve/%s/config.json" % REV] = "elsewhere"
    with pytest.raises(DownloadError, match="only https"):
        download(cache=tmp_path, endpoint=server.url)


def test_only_https_is_downloaded_from(pins, tmp_path):
    with pytest.raises(DownloadError, match="only https"):
        download(cache=tmp_path, endpoint="http://example.com")
    with pytest.raises(DownloadError, match="only https"):
        download(cache=tmp_path, endpoint="ftp://example.com")


def test_hf_endpoint_is_the_mirror(server, pins, tmp_path, monkeypatch):
    monkeypatch.setenv("HF_ENDPOINT", server.url + "/")
    download(cache=tmp_path)
    assert is_downloaded(tmp_path)


def test_the_language_model_too(server, pins, tmp_path):
    download(cache=tmp_path, endpoint=server.url, llm=True)
    p = gguf_path("q8", tmp_path)
    assert p == tmp_path / ("qwen3.5-0.8b-base-" + GREV[:12]) / "m-Q8_0.gguf"
    assert p.read_bytes() == blob("m-Q8_0.gguf", 400_000)
    assert not gguf_path("q4", tmp_path).exists()
    server.log.clear()
    download(cache=tmp_path, endpoint=server.url, llm=True, quant="q4")
    assert gguf_path("q4", tmp_path).read_bytes() == blob("m-Q4_0.gguf", 250_000)
    assert [p.rsplit("/", 1)[1] for p, _ in server.log] == ["m-Q4_0.gguf"]
    with pytest.raises(ValueError):
        download(cache=tmp_path, endpoint=server.url, llm=True, quant="q5")


def test_the_default_cache_is_the_hosts(server, pins, tmp_path):
    d = download(endpoint=server.url)
    assert d == tmp_path / "default-cache" / ("suggest-49m-" + REV[:12])


def test_not_enough_room(server, pins, tmp_path, monkeypatch):
    import collections

    usage = collections.namedtuple("usage", "total used free")
    monkeypatch.setattr(dl.shutil, "disk_usage", lambda p: usage(10**9, 10**9, 1000))
    with pytest.raises(DownloadError, match="disk space"):
        download(cache=tmp_path, endpoint=server.url)
    assert not server.log


def test_the_real_pins_are_whole():
    p = grayling.pins()
    assert p["small"]["repo"] == "algoprog/hydor-suggest-49m"
    assert len(p["small"]["revision"]) == 40
    assert p["small"]["folder"] == "suggest-49m-" + p["small"]["revision"][:12]
    names = {f["name"] for f in p["small"]["files"]}
    assert len(names) == 14 and set(p["small"]["needs"]) <= names
    for f in p["small"]["files"] + [p["gguf"]["q8"], p["gguf"]["q4"]]:
        assert len(f["sha256"]) == 64 and int(f["sha256"], 16) >= 0 and f["bytes"] > 0
    assert sum(f["bytes"] for f in p["small"]["files"]) == 314_127_459 or sum(f["bytes"] for f in p["small"]["files"]) > 300_000_000
    assert p["calibration_marg"]["slm"]["0.3"] == 0.2397


def test_the_default_cache_folder_follows_grayling_home(home):
    assert grayling.cache_dir() == __import__("pathlib").Path(home) / "cache"
    assert release_dir().parent == grayling.cache_dir()
    assert not is_downloaded()
