#!/usr/bin/env python3
"""Presage (libpresage 0.9.1 of Debian trixie) driven through its own C++ API (drive_presage.cpp), as a program that suggests words
would be used: each n of each text, with nothing learnt. Runs inside the container of run_linux.sh.

Presage ships databases for English, Spanish and Italian: for a text of another language it shows nothing (what a person would see
with no database for their language), and the header says so.
"""
import json, os, platform, subprocess, sys, datetime

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import cur_word, texts_of, write_run  # noqa: E402

LANGS = {"en": "en", "es": "es", "it": "it"}


def main():
    texts, out, date = texts_of(sys.argv)
    os.makedirs("/tmp/home/.presage", exist_ok=True)
    cfg = open("/etc/presage.xml", encoding="utf-8").read()
    cfg = cfg.replace("<ONLINE_LEARNING>yes</ONLINE_LEARNING>", "<ONLINE_LEARNING>no</ONLINE_LEARNING>")
    open("/tmp/presage.xml", "w", encoding="utf-8").write(cfg)
    subprocess.run(["g++", "-O2", "-o", "/tmp/drive_presage", os.path.join(os.path.dirname(os.path.abspath(__file__)), "drive_presage.cpp"), "-lpresage"], check=True)
    todo = [t for t in texts if t["lang"] in LANGS]
    inp = "".join("%s\t%s\n" % (LANGS[t["lang"]], t["text"]) for t in todo)
    env = dict(os.environ, HOME="/tmp/home")
    # Presage works on bytes: after a letter outside ASCII it may give half of a UTF-8 character; those bytes are read as U+FFFD
    r = subprocess.run(["/tmp/drive_presage", "/tmp/presage.xml"], input=inp.encode("utf-8"), capture_output=True, env=env, check=True)
    r.stdout = r.stdout.decode("utf-8", errors="replace")
    runs = {}
    cur_t = -1
    for line in r.stdout.split("\n"):
        if line == "#text":
            cur_t += 1
            runs[todo[cur_t]["id"]] = {}
        elif line.startswith("#error"):
            raise SystemExit("presage error: " + line)
        elif line:
            f = line.split("\t")
            n, ms, prefix, comps = int(f[0]), float(f[1]), f[2], f[3:]
            runs[todo[cur_t]["id"]][n] = (ms, prefix, comps)
    recs = []
    for t in texts:
        T = t["text"]
        for n in range(len(T)):
            typed = T[:n]
            cur = cur_word(typed)
            ms, s = None, []
            if t["id"] in runs:
                ms, prefix, comps = runs[t["id"]][n]
                tp = typed[len(typed) - len(prefix):] if prefix and typed.lower().endswith(prefix.lower()) else ""
                left = cur[: len(cur) - len(tp)] if cur.endswith(tp) else cur
                for c in comps:
                    x = (left + tp + c).rstrip()  # Presage's completion ends with a space of its own (auto_space)
                    if x and x != cur and x not in s:
                        s.append(x)
            recs.append({"id": t["id"], "n": n, "s": s, **({"ms": round(ms, 3)} if ms is not None else {})})
    ver = subprocess.run(["dpkg-query", "-W", "-f", "${Package} ${Version}\n", "presage", "libpresage1v5", "libpresage-data"], capture_output=True, text=True).stdout.split("\n")
    header = {
        "system": "presage", "version": "; ".join(v for v in ver if v) + " (Debian 13 trixie, apt)",
        "device": "docker debian:trixie on %s" % open("/host_cpu").read().strip() if os.path.exists("/host_cpu") else "docker debian:trixie",
        "os": "Debian GNU/Linux 13 (trixie) in a container on " + platform.release(), "date": date, "auto_space": True, "wait_ms": 0,
        "settings": {"api": "libpresage C++ API (Presage::predict, Presage::completion), driven by drive_presage.cpp; 6 suggestions in the order returned",
                     "config": "/etc/presage.xml of the Debian package: predictors DefaultAbbreviationExpansionPredictor, DefaultSmoothedNgramPredictor, "
                               "UserSmoothedNgramPredictor, DefaultRecencyPredictor; ONLINE_LEARNING changed to no; HOME is an empty scratch folder (no user database)",
                     "databases": "/usr/share/presage/database_{en,es,it}.db for the text's language; other languages: nothing shown (no database)",
                     "learning": "off", "new_engine_per_text": True},
        "notes": "A suggestion is the typed beginning of the word + Presage's completion of the prediction (case of what was typed kept). Suggestions "
                 "equal to what is typed are left out. Time: predict() + completion() inside the program, not a key to the screen. The completion Presage "
                 "gives ends with a space of its own: it is taken off the suggestion and `auto_space` is true.",
    }
    write_run(out, "presage", header, recs)


if __name__ == "__main__":
    main()
