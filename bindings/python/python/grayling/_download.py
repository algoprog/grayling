"""Downloading the small model (and, when asked, the language model's file) into the folder the engine host uses.

Plain `urllib`: the extension has no network code. What is fetched, and how big it is and what its SHA-256 is, comes from the extension
(`grayling._grayling.pins()`, the same numbers the `grayling` program checks), so that there is one list.
"""

import hashlib
import http.client
import os
import shutil
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any, Callable, Dict, List, Optional, Union

from . import _grayling
from ._errors import DownloadError

_Path = Union[str, "os.PathLike[str]"]
#: `progress(done, total, name)`: bytes of all the files so far, bytes of all of them, and the file being fetched.
Progress = Callable[[int, int, str], None]

_MARGIN = 200 * 1024 * 1024
_CHUNK = 256 * 1024


def _is_loopback(host: str) -> bool:
    host = host.strip("[]").lower()
    if host == "localhost":
        return True
    try:
        import ipaddress

        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


def _check_url(url: str) -> None:
    """https only; http to this computer too (for tests and mirrors on it)."""
    u = urllib.parse.urlsplit(url)
    if u.scheme == "https" and u.hostname:
        return
    if u.scheme == "http" and u.hostname and _is_loopback(u.hostname):
        return
    raise DownloadError("only https addresses are downloaded from (%s)" % (u.hostname or "no host"))


class _Redirects(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req: Any, fp: Any, code: int, msg: str, headers: Any, newurl: str) -> Any:
        _check_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def _opener(url: str) -> urllib.request.OpenerDirector:
    handlers: List[Any] = [_Redirects()]
    if _is_loopback(urllib.parse.urlsplit(url).hostname or ""):
        handlers.append(urllib.request.ProxyHandler({}))  # this computer's own addresses never go through a proxy
    return urllib.request.build_opener(*handlers)


def cache_dir(cache: Optional[_Path] = None) -> Path:
    """The folder the models are kept in: `cache`, else the engine host's (`GRAYLING_HOME`, `XDG_CACHE_HOME`, `~/Library/Caches/Grayling`…)."""
    return Path(os.fspath(cache)) if cache is not None else Path(_grayling.paths()["cache"])


def release_dir(cache: Optional[_Path] = None) -> Path:
    """The folder of the pinned release of the small model in the cache (it is there once `download()` has run)."""
    return cache_dir(cache) / str(_grayling.pins()["small"]["folder"])


def gguf_path(quant: str = "q8", cache: Optional[_Path] = None) -> Path:
    """Where the language model's GGUF file of a size (`q8` or `q4`) is kept."""
    p = _grayling.pins()["gguf"]
    return cache_dir(cache) / str(p["folder"]) / str(_pin(p, quant)["name"])


def _pin(gguf: Dict[str, Any], quant: str) -> Dict[str, Any]:
    if quant not in ("q8", "q4"):
        raise ValueError('quant: "q8" or "q4"')
    return gguf[quant]  # type: ignore[no-any-return]


def is_downloaded(cache: Optional[_Path] = None) -> bool:
    """Whether the pinned release of the small model is in the cache, whole."""
    pins = _grayling.pins()["small"]
    d = release_dir(cache)
    try:
        if (d / ".complete").read_text() != pins["revision"]:
            return False
    except OSError:
        return False
    return all((d / f["name"]).is_file() for f in pins["files"])


def _sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


class _Tally:
    def __init__(self, total: int, progress: Optional[Progress]) -> None:
        self.total, self.done, self.progress = total, 0, progress

    def add(self, n: int, name: str) -> None:
        self.done += n
        if self.progress is not None:
            self.progress(min(self.done, self.total), self.total, name)


class _Transient(Exception):
    """A try that failed in a way another try may mend."""


def _transfer(url: str, part: Path, size: int, tally: _Tally, timeout: float, label: str) -> None:
    """Fetches the rest of `part` (a Range request when some of it is there). Raises `_Transient`, or `DownloadError` when it is no use."""
    have = part.stat().st_size if part.exists() else 0
    if have > size:
        part.unlink()
        have = 0
    if have == size:
        return
    req = urllib.request.Request(url, headers={"User-Agent": "grayling"})
    if have:
        req.add_header("Range", "bytes=%d-" % have)
    try:
        res = _opener(url).open(req, timeout=timeout)
    except urllib.error.HTTPError as e:
        if e.code == 416:
            part.unlink()
            raise _Transient("%s: the server cannot resume the download (HTTP 416)" % url)
        if e.code >= 500 or e.code == 429:
            raise _Transient("%s: HTTP %d" % (url, e.code))
        raise DownloadError("%s: HTTP %d" % (url, e.code))
    except (OSError, urllib.error.URLError, http.client.HTTPException) as e:  # includes timeouts and refused connections
        raise _Transient("%s: %s" % (url, getattr(e, "reason", e)))
    try:
        with res:
            resumed = have > 0 and res.status == 206 and (res.headers.get("Content-Range") or "").startswith("bytes %d-" % have)
            with open(part, "ab" if resumed else "wb") as out:
                while True:
                    block = res.read(_CHUNK)
                    if not block:
                        break
                    out.write(block)
                    tally.add(len(block), label)
    except (OSError, http.client.HTTPException) as e:
        raise _Transient("%s: %s" % (url, e))
    got = part.stat().st_size
    if got < size:
        raise _Transient("%s: the connection ended after %d of %d bytes" % (url, got, size))


def _fetch(url: str, dest: Path, size: int, sha256: str, tally: _Tally, timeout: float, label: str) -> None:
    """One file to `dest`: into `<dest>.part` (resumed when it is there, up to three tries), renamed when its size and SHA-256 are right."""
    _check_url(url)
    part = dest.with_name(dest.name + ".part")
    dest.parent.mkdir(parents=True, exist_ok=True)
    for attempt in range(1, 4):
        try:
            _transfer(url, part, size, tally, timeout, label)
            break
        except _Transient as e:
            if attempt == 3:
                raise DownloadError("could not download %s: %s" % (dest.name, e))
            time.sleep(attempt * 0.5)
    if part.stat().st_size != size or _sha256(part) != sha256:
        part.unlink()
        raise DownloadError("%s is not the file that is pinned (its size or SHA-256 differ): it was not kept" % dest.name)
    os.replace(part, dest)


def _have_file(path: Path, f: Dict[str, Any], trust_size: bool) -> bool:
    try:
        if path.stat().st_size != f["bytes"]:
            return False
    except OSError:
        return False
    return trust_size or _sha256(path) == f["sha256"]


def download(
    *,
    llm: bool = False,
    quant: str = "q8",
    cache: Optional[_Path] = None,
    progress: Optional[Progress] = None,
    endpoint: Optional[str] = None,
    timeout: float = 60.0,
) -> Path:
    """Downloads the small model (about 314 MB) at the revision this version of Grayling is pinned to, into the cache folder of the
    engine host (so the host and the apps find it too), checking every file's size and SHA-256. A download that stopped is resumed, and
    what is there already is not fetched again. Returns the release folder: `Engine.load(download())`.

    `llm=True` also downloads the language model's file (Qwen3.5-0.8B-Base as GGUF, `quant` "q8": 834 MB or "q4": 563 MB), which llama.cpp's
    llama-server serves to `Engine.load(llm_url=…)`. `progress(done, total, name)` is called as bytes arrive. `endpoint` (or the
    `HF_ENDPOINT` variable) is a mirror of huggingface.co. Only https is used (http to this computer for tests). `cache`: another folder.

    It blocks: from asyncio, call it in a thread (`await asyncio.to_thread(grayling.download)`).
    """
    pins = _grayling.pins()
    small, gguf = pins["small"], pins["gguf"]
    base = (endpoint or os.environ.get("HF_ENDPOINT") or "https://huggingface.co").rstrip("/")
    root = cache_dir(cache)

    def url(repo: str, revision: str, name: str) -> str:
        return "%s/%s/resolve/%s/%s" % (base, repo, revision, urllib.parse.quote(name))

    small_dir = root / small["folder"]
    todo: List[Any] = []  # (url, dest, bytes, sha256)
    all_small = sum(f["bytes"] for f in small["files"])
    whole = is_downloaded(cache)
    if not whole:
        for f in small["files"]:
            if not _have_file(small_dir / f["name"], f, trust_size=False):
                todo.append((url(small["repo"], small["revision"], f["from"]), small_dir / f["name"], f["bytes"], f["sha256"], f["name"]))
    quant_pin = _pin(gguf, quant) if llm else None
    gguf_file = root / gguf["folder"] / quant_pin["name"] if quant_pin else None
    if quant_pin and gguf_file and not _have_file(gguf_file, quant_pin, trust_size=True):
        todo.append((url(gguf["repo"], gguf["revision"], quant_pin["from"]), gguf_file, quant_pin["bytes"], quant_pin["sha256"], quant_pin["name"]))

    total = (all_small if not whole else 0) + (quant_pin["bytes"] if quant_pin else 0)
    tally = _Tally(total, progress)
    # what is there counts as done
    tally.done = total - sum(t[2] for t in todo)
    need = sum(t[2] for t in todo)
    if need:
        root.mkdir(parents=True, exist_ok=True)
        free = shutil.disk_usage(root).free
        if free < need + _MARGIN:
            raise DownloadError("not enough disk space for the download (%d MB needed, %d MB free)" % (need >> 20, free >> 20))
    if progress is not None and tally.done:
        progress(tally.done, total, "")
    for u, dest, size, sha, label in todo:
        _fetch(u, dest, size, sha, tally, timeout, label)
    if not whole:
        missing = [f["name"] for f in small["files"] if not (small_dir / f["name"]).is_file()]
        if missing:
            raise DownloadError("the small model's %s is missing after the download" % missing[0])
        (small_dir / ".complete").write_text(small["revision"])
    return Path(small_dir)
