"""Grayling: word suggestions as you type, in about 200 languages, on your own computer.

    from grayling import Engine, download

    engine = Engine.load(download())          # the small model, about 314 MB, once
    answer = engine.suggest(text="Please let me know if you have any ques", precision=0.3)
    answer["word"], answer["show"]            # ("tions.", True)

`Client.connect()` is the other way in: it talks to the one engine host that every program of this computer that uses Grayling
shares (docs/protocol.md), and starts it when it is not running. See the README for both.
"""

from . import _grayling
from ._download import Progress, cache_dir, download, gguf_path, is_downloaded, release_dir
from ._errors import DownloadError, GraylingError, HostError, HostUnavailable, LlmError, ModelError, RequestError
from ._grayling import Client, Engine, find_program, paths, pins

__version__: str = _grayling.__version__

__all__ = [
    "Client",
    "DownloadError",
    "Engine",
    "GraylingError",
    "HostError",
    "HostUnavailable",
    "LlmError",
    "ModelError",
    "Progress",
    "RequestError",
    "__version__",
    "cache_dir",
    "download",
    "find_program",
    "gguf_path",
    "is_downloaded",
    "paths",
    "pins",
    "release_dir",
]
