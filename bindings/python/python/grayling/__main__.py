"""`python -m grayling try "text"` prints a suggestion; `python -m grayling download` fetches the small model."""

import argparse
import json
import os
import sys
from typing import List, Optional

from . import Engine, GraylingError, __version__, download, is_downloaded, release_dir


def _progress(done: int, total: int, name: str) -> None:
    sys.stderr.write("\r%-24s %4d of %d MB" % (name[:24], done >> 20, total >> 20))
    sys.stderr.flush()


def _download(args: argparse.Namespace) -> int:
    folder = download(llm=args.llm, quant=args.quant, cache=args.cache, progress=_progress if sys.stderr.isatty() else None)
    sys.stderr.write("\r%s\r" % (" " * 50))
    print(folder)
    return 0


def _model(args: argparse.Namespace) -> Optional[str]:
    given = args.model or os.environ.get("GRAYLING_MODEL_DIR")
    if given:
        return given
    if is_downloaded():
        return str(release_dir())
    return None


def _try(args: argparse.Namespace) -> int:
    texts: List[str] = list(args.text)
    if not texts:
        if sys.stdin.isatty():
            print("Give a text: python -m grayling try \"Please let me know if you have any ques\"", file=sys.stderr)
            return 2
        reader = getattr(sys.stdin, "reconfigure", None)
        if reader is not None:
            reader(encoding="utf-8")
        texts = [line.rstrip("\r\n") for line in sys.stdin]
    model = _model(args)
    if model is None:
        print("The small model is not downloaded yet: run `python -m grayling download` (about 314 MB, once).", file=sys.stderr)
        return 1
    engine = Engine.load(model, llm_url=args.llm_url, threads=args.threads, fix=args.fix, word_conf="marg" if args.model is None else args.word_conf)
    for text in texts:
        a = engine.suggest(text=text, precision=args.precision, fix=args.fix)
        if args.json:
            print(json.dumps({"text": text, **a}, ensure_ascii=False))
            continue
        print(repr(text))
        print("   word=%r  confidence=%.2f  needed=%.2f  show=%s" % (a["word"], a["conf"], a["theta"], a["show"]))
        print("   next word=%r  show=%s" % (a["next"], a["show_next"]))
        if "fix" in a:
            f = a["fix"]
            print("   fix: %r -> %r  confidence=%.2f" % (f["typed"], f["word"], f["conf"]))
    return 0


def main(argv: Optional[List[str]] = None) -> int:
    p = argparse.ArgumentParser(prog="python -m grayling", description="Word suggestions as you type, on your own computer.")
    p.add_argument("--version", action="version", version="grayling %s" % __version__)
    sub = p.add_subparsers(dest="command", required=True)
    t = sub.add_parser("try", help="print the suggestion for a text (or for each line of the input)")
    t.add_argument("text", nargs="*", help="the text before the caret")
    t.add_argument("--model", help="a release folder (default: the downloaded one, or $GRAYLING_MODEL_DIR)")
    t.add_argument("--precision", type=float, default=0.3, help="the share of shown suggestions meant to be right (default 0.3)")
    t.add_argument("--fix", action="store_true", help="also look for a word typed wrong")
    t.add_argument("--llm-url", help="the address of a llama-server with Qwen3.5-0.8B-Base")
    t.add_argument("--threads", type=int, default=0)
    t.add_argument("--word-conf", choices=["marg", "greedy"], default="marg", help="for a folder of your own (the pinned release always uses marg)")
    t.add_argument("--json", action="store_true", help="one JSON line for each text")
    t.set_defaults(run=_try)
    d = sub.add_parser("download", help="download the small model into the cache folder of the engine host")
    d.add_argument("--llm", action="store_true", help="also the language model's GGUF file")
    d.add_argument("--quant", choices=["q8", "q4"], default="q8")
    d.add_argument("--cache", help="another cache folder")
    d.set_defaults(run=_download)
    args = p.parse_args(argv)
    for stream in (sys.stdout, sys.stderr):  # a Windows console or pipe is often cp1252: texts in other scripts must not stop the program
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is not None:
            reconfigure(encoding="utf-8", errors="replace")
    try:
        return int(args.run(args))
    except GraylingError as e:
        print("grayling: %s" % e, file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    sys.exit(main())
