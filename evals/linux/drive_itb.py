#!/usr/bin/env python3
"""ibus-typing-booster (Debian trixie package 2.27.46) driven through its own engine class, as the ibus-typing-booster test suite does.

Runs inside the container of run_linux.sh, in a private D-Bus session (`dbus-run-session`), with GSETTINGS_BACKEND=memory (the
settings are the package's defaults; nothing is kept) and an empty user database (`:memory:`): nothing is learnt.

How: `hunspell_table.TypingBoosterEngine` (the engine class the ibus daemon runs) is made with a private connection, in its own
unit-test mode (candidates are made at once, not after a timeout). The engine's calls to IBus (commit, preedit, lookup table) are
caught on `IBus.Engine`. Every character of a text is sent as a key press (`do_process_key_event`, the character's key symbol and a
key code of the US layout). Before each key the box is what the engine committed plus its preedit text, and the suggestions are the
candidates of its lookup table (the first page: 6) when the table is shown: what a person sees. The box is checked to be the typed
text; a text for which it is not is recorded as an error.

Settings that differ from the defaults, and why: the dictionary of the text's language (a person has theirs set; en_US, es_ES,
de_DE, fr_FR, pt_BR, it_IT, el_GR, pl_PL, tr_TR of the hunspell packages of Debian); automatic capitals off (SPEC: no automatic
change); emoji predictions off (they are not words; the default is off here too); off the record (nothing is learnt).
"""
import json, os, platform, sys, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, "/usr/share/ibus-typing-booster/engine")
os.environ.setdefault("GSETTINGS_BACKEND", "memory")
from common import cur_word, texts_of, write_run  # noqa: E402
import gi  # noqa: E402

gi.require_version("IBus", "1.0")
from gi.repository import IBus, Gio  # noqa: E402
import itb_util, tabsqlitedb, hunspell_table  # noqa: E402

DICT = {"en": "en_US", "es": "es_ES", "de": "de_DE", "fr": "fr_FR", "pt": "pt_BR", "it": "it_IT", "el": "el_GR", "pl": "pl_PL", "tr": "tr_TR"}
PAGE = 6
ST = {"committed": "", "preedit": "", "visible": False}


def _commit(self, text):
    ST["committed"] += text.get_text()


def _pre(self, text, cursor, visible, *a):
    ST["preedit"] = text.get_text() if visible else ""


def _hide_pre(self, *a):
    ST["preedit"] = ""


def _ult(self, table, visible):
    ST["visible"] = visible


def _hlt(self):
    ST["visible"] = False


def _slt(self):
    ST["visible"] = True


for _n, _f in (("commit_text", _commit), ("update_preedit_text_with_mode", _pre), ("update_preedit_text", _pre), ("hide_preedit_text", _hide_pre),
               ("update_lookup_table", _ult), ("hide_lookup_table", _hlt), ("show_lookup_table", _slt)):
    setattr(IBus.Engine, _n, _f)


class Bus:
    def __init__(self):
        self.c = Gio.bus_get_sync(Gio.BusType.SESSION, None)

    def get_connection(self):
        return self.c


KC = itb_util.KeyvalsToKeycodes()


def press(e, ch):
    v = IBus.unicode_to_keyval(ch)
    codes = KC.keyvals_to_keycodes.get(v) or [0]
    return e.do_process_key_event(v, codes[0], 0)


def candidates(e):
    if not ST["visible"]:
        return []
    t = e.get_lookup_table()
    return [t.get_candidate(i).get_text().strip("‪‬‎‏") for i in range(min(t.get_number_of_candidates(), PAGE))]


def main():
    texts, out, date = texts_of(sys.argv)
    db = tabsqlitedb.TabSqliteDb(user_db_file=":memory:")
    e = hunspell_table.TypingBoosterEngine(Bus(), "/com/redhat/IBus/engines/typing_booster/engine/1", db, unit_test=True)
    e.set_auto_capitalize(False, update_gsettings=False)
    e.set_emoji_prediction_mode(False, update_gsettings=False)
    e.set_off_the_record_mode(True, update_gsettings=False)
    e.set_word_prediction_mode(True, update_gsettings=False)
    recs, errors = [], []
    for t in texts:
        T = t["text"]
        e.set_dictionary_names([DICT[t["lang"]]], update_gsettings=False)
        e.do_reset()
        ST.update(committed="", preedit="", visible=False)
        rows, bad, key_ms = [], None, []
        for n in range(len(T)):
            box = ST["committed"] + ST["preedit"]
            if box != T[:n]:
                bad = "the box is %r after %d characters, not %r" % (box, n, T[:n])
                break
            s = []
            for c in candidates(e):
                if c and c != cur_word(T[:n]) and c not in s:
                    s.append(c)
            row = {"id": t["id"], "n": n, "s": s}
            if n:
                row["ms"] = key_ms[n - 1]  # the time the engine took for the key that made this state
            rows.append(row)
            t0 = time.perf_counter()
            press(e, T[n])
            key_ms.append(round((time.perf_counter() - t0) * 1000, 3))
        if bad is None and ST["committed"] + ST["preedit"] != T:
            bad = "the box is %r at the end, not %r" % (ST["committed"] + ST["preedit"], T)
        if bad:
            errors.append((t["id"], bad))
        else:
            recs += rows
    ver = os.popen("dpkg-query -W -f '${Package} ${Version}; ' ibus-typing-booster ibus python3-gi 'hunspell-*' 2>/dev/null").read()
    header = {
        "system": "ibus-typing-booster", "version": ver.strip() + " (Debian 13 trixie, apt)",
        "device": "docker debian:trixie", "os": "Debian GNU/Linux 13 (trixie) in a container on " + platform.release(), "date": date,
        "auto_space": True, "wait_ms": 200,
        "settings": {"how": "TypingBoosterEngine (hunspell_table.py) in its unit-test mode, keys by do_process_key_event, candidates from its lookup table",
                     "suggestions": "the first page of the lookup table (6), in table order, when the table is shown; the typed word itself left out",
                     "dictionary": "the text's language: " + ", ".join("%s=%s" % kv for kv in DICT.items()),
                     "changed": "auto-capitalisation off, emoji predictions off, off the record (nothing learnt, empty user database); all else as shipped "
                                "(minimum 1 letter before candidates, candidate delay 200 ms, inline completion off, add space on commit on, no candidate auto-selected)",
                     "take": "F1..F6 (or the digit) takes a candidate: it is put in and a space is added (auto_space)"},
        "notes": "`ms` is the time of do_process_key_event for the key that made the state (the candidates are made inside it in unit-test mode); "
                 "the display of the lookup table is not included. The shipped setting delays the table by 200 ms (`candidatesdelaymilliseconds`); in the engine's "
                 "unit-test mode the candidates are made at once, and the states are read without that delay (`wait_ms` 200 says where a person's would be).",
    }
    write_run(out, "ibus-typing-booster", header, recs, errors)


if __name__ == "__main__":
    main()
