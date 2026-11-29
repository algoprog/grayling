"""What can go wrong. Every error of this package is a `GraylingError`."""

from typing import Optional


class GraylingError(Exception):
    """Anything that goes wrong inside Grayling."""


class ModelError(GraylingError):
    """The folder is not a release of the small model, or a file of it cannot be used."""


class RequestError(GraylingError, ValueError):
    """The request does not make sense: a field that is not one, or a value of the wrong kind."""


class LlmError(GraylingError):
    """The language model (llama-server) gave no usable answer. The small model's answer is not lost: ask again."""


class DownloadError(GraylingError):
    """A download failed: no connection, a bad answer, a file that is not the pinned one, or no room on the disk."""


class HostError(GraylingError):
    """The engine host answered with an error. `code` is the protocol's: `bad`, `cannot`, `failed`, `busy`, `op`, `protocol`, `replaced`…"""

    code: Optional[str]

    def __init__(self, message: str, code: Optional[str] = None) -> None:
        super().__init__(message)
        self.code = code


class HostUnavailable(HostError):
    """The engine host is not running (and could not be started), the connection ended, or it did not answer in time."""
