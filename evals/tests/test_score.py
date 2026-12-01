"""Tests of evals/score.py with small made-up texts and runs; every expected number is worked out by hand in the comment above it."""
import json, os, sys

import numpy as np
import pytest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import score as S  # noqa: E402


def sg(d):
    """suggestions {n: [..]} -> the function the walk wants"""
    return lambda n: d.get(n, [])


# ---- the rule of the right suggestion

def test_cur_word():
    assert S.cur_word("any ques") == "ques"
    assert S.cur_word("any ") == ""
    assert S.cur_word("") == ""
    assert S.cur_word("it is (hel") == "hel"
    assert S.cur_word("say 'hello") == "hello"          # a quote that begins it is not part of the word
    assert S.cur_word("I don'") == "don'"               # an apostrophe at the end is
    assert S.cur_word("a mother-in-") == "mother-in-"
    assert S.cur_word("end.") == ""
    assert S.cur_word("año 20") == "20"


def test_right_add_boundary_and_changed_letter():
    T = "Thanks, bye"
    assert S.right_add(T, 2, "Thanks") == 4        # adds anks; the comma after is no letter
    assert S.right_add(T, 2, "Thanks,") == 5       # punctuation may be part of it
    assert S.right_add(T, 2, "Thank") == 0         # an s follows: no boundary
    assert S.right_add(T, 2, "Thanx") == 0         # a letter would change
    assert S.right_add(T, 2, "Th") == 0            # adds nothing
    assert S.right_add(T, 2, "Thanks, bye") == 9   # the end of the text is a boundary
    assert S.right_add("don't go", 3, "don't") == 2  # n=3: typed don, adds 't
    assert S.right_add("don't go", 4, "don't") == 1  # typed don', adds t


# ---- keys saved

def test_saved_with_and_without_auto_space():
    T = "hello world"  # 11 characters
    s = sg({2: ["hello"]})
    # h e typed (2 keys), take (1) adds llo -> position 5; the space and world typed: 1 + 5 keys: 9 keys, saved 2/11
    assert S.walk(T, s, 1, False)[0] == 9
    # with the space free after the taken word: 2 + 1 + 5 = 8 keys, saved 3/11
    assert S.walk(T, s, 1, True)[0] == 8


def test_auto_space_only_when_the_text_goes_on_with_a_space():
    T = "hello, world"  # the comma follows: no space to be free
    assert S.walk(T, sg({2: ["hello"]}), 1, True)[0] == 2 + 1 + len(", world")


def test_one_character_rule():
    T = "to be"  # typing t, the suggestion "to" adds one character: not taken, 5 keys
    k, mom = S.walk(T, sg({1: ["to"]}), 1, False)
    assert k == 5
    assert mom[1] == (True, True)  # but it is right


def test_a_suggestion_that_changes_a_letter_is_wrong():
    T = "hello"
    k, mom = S.walk(T, sg({2: ["hallo"], 3: ["help"]}), 1, False)
    assert k == 5                                     # nothing saved
    assert [m for m in mom if m[0]] == [(True, False), (True, False)]


def test_capitals():
    T = "Hello there"  # 11
    s = sg({1: ["hello"]})
    assert S.walk(T, s, 1, False, fold=False)[0] == 11   # as they are: "hello" would change the H
    # folded: H typed (1), take (1) adds ello -> position 5, " there" 6 keys: 8 keys
    assert S.walk(T, s, 1, False, fold=True)[0] == 8


def test_punctuation_at_the_boundary_and_the_longest_right_one():
    T = "Thanks, bye"  # 11
    s = sg({2: ["Thanks", "Thanks,"]})
    # first suggestion alone: T h typed (2), take Thanks (1) -> 6; ", bye" is 5 keys: 8 keys
    assert S.walk(T, s, 1, False)[0] == 8
    # first three: the one that adds most (Thanks, adds 5) -> position 7; " bye" 4 keys: 2 + 1 + 4 = 7
    assert S.walk(T, s, 3, False)[0] == 7


def test_saved_at_3_takes_the_third_suggestion():
    T = "hello world"
    s = sg({0: ["xx", "yy", "hello"]})
    assert S.walk(T, s, 1, False)[0] == 11             # the first suggestion is wrong
    # the third is right at n=0: take (1) -> position 5, then " world" 6 keys
    assert S.walk(T, s, 3, False)[0] == 7


def test_shown_right_first_at_k():
    T = "hello world"
    s = sg({0: ["hello"], 3: ["help"], 6: ["world"]})
    m = S.metrics_s(T, s, False, False)
    # walk: n=0 take hello (1 key) -> 5; n=5 nothing, type the space (1) -> 6; n=6 take world (1): 3 keys, saved 8/11
    assert m["saved@1"] == (8, 11)
    # moments: n=0 shown and right, n=5 not shown, n=6 shown and right
    assert m["right@1"] == (2, 2) and m["shown"] == (2, 3)
    # first@k: both words have 5 letters; right after 0 letters twice; after 1 and 2 letters nothing is shown; after 3 "help" is wrong
    assert m["first@0"] == (2, 2) and m["first@1"] == (0, 2) and m["first@2"] == (0, 2) and m["first@3"] == (0, 2)
    assert m["first@4"] == (0, 0)  # words of at least 6 letters: none


# ---- the bounds

def test_bounds():
    T = "the cat sat"  # 11 characters, three words of three letters
    f1, f0 = S.oracle_first(T), S.oracle_before(T)
    # completed after the first letter: t, take (adds he) | space | c, take | space | s, take: 8 keys
    assert S.walk(T, f1, 1, False)[0] == 8
    # with the space free after a taken word: t, take | c, take | s, take: 6 keys
    assert S.walk(T, f1, 1, True)[0] == 6
    # predicted before typed: take, space, take, space, take: 5 keys; with the space free: 3
    assert S.walk(T, f0, 1, False)[0] == 5
    assert S.walk(T, f0, 1, True)[0] == 3
    assert S.metrics_bound(T, "first_letter", False)["saved@1"] == (3, 11)
    assert S.metrics_bound(T, "before", True)["saved@1"] == (8, 11)


# ---- Grayling: what Tab does

def rec(n, word="", nxt="", show=False, show_next=False, p5=None):
    """a record of Grayling's run: the answer at precision 0.2, and at 0.5 (`p5`: another dict, or the same as 0.2 when None)"""
    base = {"word": word, "next": nxt, "show": show, "show_next": show_next, "conf": 0.5, "conf_next": 0.3}
    r = {"id": "t", "n": n, "theta": {"0.2": 0.1, "0.3": 0.2, "0.4": 0.3, "0.5": 0.5}, **base}
    r["p"] = {"0.3": dict(base), "0.4": dict(base), "0.5": dict(p5 if p5 is not None else base)}
    return r


def recs_for(T, special, p5=None):
    return [special.get(n, rec(n)) if p5 is None else special.get(n, rec(n)) for n in range(len(T))]


def test_tab_takes_the_word_then_the_next_word():
    T = "any questions please"  # 20 characters
    r5 = rec(5, "uestions", " please", True, True)
    recs = recs_for(T, {5: r5})
    # any q typed (5 keys), Tab (1) puts in uestions -> 13; the next word shows with its space: Tab (1) takes " please": 7 keys, saved 13/20
    assert S.walk_tab(T, recs, "0.2") == 7
    m = S.metrics_g(T, recs, "0.2", False)
    assert m["saved@1"] == (13, 20) and m["saved@3"] == (13, 20)
    # the first suggestion alone (no second Tab): 5 + 1 + " please" typed (7) = 13 keys
    assert m["saved_word_only"] == (7, 20)
    # moments of that walk: n=0..4 nothing, n=5 shown and right, then n=13..19 nothing
    assert m["right@1"] == (1, 1) and m["shown"] == (1, 13)


def test_tab_next_word_not_shown_or_wrong_is_not_taken():
    T = "any questions please"
    # the next word is not shown (show_next false): " please" typed, 5 + 1 + 7 = 13 keys
    recs = recs_for(T, {5: rec(5, "uestions", " please", True, False)})
    assert S.walk_tab(T, recs, "0.2") == 13
    # shown but wrong (" plea": an s follows): the engine is asked again at the new place (nothing there): 13 keys
    recs = recs_for(T, {5: rec(5, "uestions", " plea", True, True)})
    assert S.walk_tab(T, recs, "0.2") == 13
    # shown and wrong, but the engine's answer at the new place is right: " please" taken from there (n=13): 5 + 1 + 1 keys
    recs = recs_for(T, {5: rec(5, "uestions", " plea", True, True), 13: rec(13, "", " please", True, True)})
    assert S.walk_tab(T, recs, "0.2") == 7


def test_tab_after_a_space_and_with_an_empty_word():
    T = "any questions"  # 13
    # after "any " (4 keys) the word shows without a space: Tab: 5 keys
    recs = recs_for(T, {4: rec(4, "questions", " please", True, True)})
    assert S.walk_tab(T, recs, "0.2") == 5
    # a word that begins with a space after a typed space loses it (never a second space)
    recs = recs_for(T, {4: rec(4, " questions", "", True, False)})
    assert S.walk_tab(T, recs, "0.2") == 5
    # the word is whole: the next word is what Tab puts in, with the space it begins with
    T2 = "hello there"
    recs = recs_for(T2, {5: rec(5, "", " there", True, True)})
    assert S.walk_tab(T2, recs, "0.2") == 6        # hello typed (5), Tab (1)
    # one character is not taken
    T3 = "a bc"
    recs = recs_for(T3, {0: rec(0, "a", "", True, False)})
    assert S.walk_tab(T3, recs, "0.2") == 4


def test_grayling_rows_as_it_comes_surer_always():
    T = "any questions"
    answer = {"word": "uestions", "next": "", "show": True, "show_next": False, "conf": 0.3, "conf_next": 0.0}
    surer = dict(answer, show=False)                  # at 0.5 the word does not clear the threshold
    r5 = rec(5, **{"word": "uestions", "nxt": "", "show": True}, p5=surer)
    recs = recs_for(T, {5: r5})
    assert S.walk_tab(T, recs, "0.2") == 6            # any q (5) + Tab
    assert S.walk_tab(T, recs, "0.5") == 13           # not shown: everything typed
    # always: shown whatever the confidence
    r5b = rec(5, "uestions", "", False, False)
    assert S.walk_tab(T, recs_for(T, {5: r5b}), "0.2") == 13
    assert S.walk_tab(T, recs_for(T, {5: r5b}), None) == 6


def test_grayling_first_at_k_counts_what_is_not_shown_as_not_right():
    T = "any questions"
    recs = recs_for(T, {5: rec(5, "uestions", "", True, False)})
    m = S.metrics_g(T, recs, "0.2", False)
    # words: any (3), questions (9). k=0: nothing shown at n=0 and n=4; k=1: n=1 (any: a typed) nothing, n=5 right: 1 of 2
    assert m["first@0"] == (0, 2) and m["first@1"] == (1, 2)
    m5 = S.metrics_g(T, recs_for(T, {5: rec(5, "uestions", "", True, False, p5={"word": "uestions", "next": "", "show": False, "show_next": False})}), "0.5", False)
    assert m5["first@1"] == (0, 2)


# ---- the bootstrap

def test_bootstrap_point_and_interval():
    C = S.boot_counts(2, 10000)
    c = S.ratio_ci([1, 3], [2, 2], C)
    # resamples of two texts: both the first (p 1/4): 2/4, mixed (1/2): 4/4, both the second (1/4): 6/4
    assert c["value"] == 1.0 and c["lo"] == 0.5 and c["hi"] == 1.5
    # no spread, no interval
    c = S.ratio_ci([2, 2, 2], [4, 4, 4], S.boot_counts(3, 10000))
    assert c["value"] == c["lo"] == c["hi"] == 0.5
    # deterministic
    assert S.ratio_ci([1, 3, 2], [2, 2, 4], S.boot_counts(3, 500)) == S.ratio_ci([1, 3, 2], [2, 2, 4], S.boot_counts(3, 500))


def test_paired_difference_uses_the_same_texts():
    C = S.boot_counts(2, 10000)
    # a = (1/2, 3/2), b = the same: no difference whatever the resample
    d = S.diff_ci([1, 3], [2, 2], [1, 3], [2, 2], C)
    assert d["value"] == d["lo"] == d["hi"] == 0
    # a = (2/2, 2/2), b = (0/2, 2/2): the difference of the means is 1/2; per resample: both first 1 - 0 = 1; mixed 1 - 1/2; both second 1 - 1 = 0
    d = S.diff_ci([2, 2], [2, 2], [0, 2], [2, 2], C)
    assert d["value"] == 0.5 and d["lo"] == 0.0 and d["hi"] == 1.0


# ---- whole runs: the checks and a text one system could not type

def header(name, **kw):
    h = {"system": name, "version": "1", "device": "d", "os": "o", "settings": {}, "date": "2026-01-01", "auto_space": False, "wait_ms": 0, "notes": ""}
    h.update(kw)
    return h


def write_run(root, name, hdr, lines):
    d = os.path.join(root, name)
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, "2026-01-01.jsonl"), "w", encoding="utf-8") as f:
        for r in [hdr] + lines:
            f.write(json.dumps(r) + "\n")


TEXTS = [{"id": "a", "set": "messages", "lang": "en", "text": "hello world"},
         {"id": "b", "set": "messages", "lang": "en", "text": "to be or not"}]


def write_texts(tmp_path):
    p = tmp_path / "texts.jsonl"
    p.write_text("".join(json.dumps(t) + "\n" for t in TEXTS))
    return str(p)


def lines_for(text_id, text, d):
    return [{"id": text_id, "n": n, "s": d.get(n, [])} for n in range(len(text))]


def test_end_to_end_numbers_and_a_text_one_system_could_not_type(tmp_path):
    runs = str(tmp_path / "runs")
    # system X types both texts; Y could not type b: b is left out for both
    xa = {2: ["hello"], 6: ["world"]}  # a: he + take (hello) | space | w? no: n=6 is before w: "world" taken at once
    write_run(runs, "X", header("X"), lines_for("a", TEXTS[0]["text"], xa) + lines_for("b", TEXTS[1]["text"], {}))
    write_run(runs, "Y", header("Y"), lines_for("a", TEXTS[0]["text"], {0: ["hello"]}) + [{"id": "b", "error": "could not type it"}])
    res = S.compute(runs, write_texts(tmp_path), boot=200)
    assert res["problems"] == [] and res["texts_used"] == 1 and list(res["texts_left_out"]) == ["b"]
    t = res["tables"]["messages_en"]["strict"]
    # X on a: h e typed (2), take hello (1) -> 5, space (1), take world at n=6 (1): 5 keys: saved 6/11
    assert t["X"]["saved@1"]["value"] == pytest.approx(6 / 11)
    assert res["systems"]["X"]["path"] == "runs/X/2026-01-01.jsonl"   # relative: no folder of this computer
    # Y on a: take hello at n=0 (1), space (1), world typed (5): 7 keys: saved 4/11
    assert t["Y"]["saved@1"]["value"] == pytest.approx(4 / 11)
    # the paired difference is only for Grayling's row as reference: none here
    assert res["diffs"] == {}


def test_checks_name_the_missing_n_and_the_header(tmp_path):
    runs = str(tmp_path / "runs")
    lines = lines_for("a", TEXTS[0]["text"], {})
    del lines[4]  # n = 4 missing
    h = header("X")
    del h["wait_ms"]
    write_run(runs, "X", h, lines + lines_for("b", TEXTS[1]["text"], {}))
    res = S.compute(runs, write_texts(tmp_path), boot=50)
    joined = "\n".join(res["problems"])
    assert "text a misses n = [4]" in joined and "no 'wait_ms'" in joined
    assert S.main(["--runs", runs, "--texts", write_texts(tmp_path), "--out", str(tmp_path)]) == 1   # strict: exit 1


def test_grayling_rows_and_difference_in_a_run(tmp_path):
    runs = str(tmp_path / "runs")
    T = TEXTS[0]["text"]  # hello world
    g = []
    for n in range(len(T)):
        if n == 2:  # he: the word llo, next " world" shown; sure enough for 0.5 too
            g.append(dict(rec(n, "llo", " world", True, True), id="a"))
        else:
            g.append(dict(rec(n), id="a"))
    gb = [dict(rec(n), id="b") for n in range(len(TEXTS[1]["text"]))]
    write_run(runs, "grayling", header("grayling"), g + gb)
    write_run(runs, "X", header("X"), lines_for("a", T, {2: ["hello"]}) + lines_for("b", TEXTS[1]["text"], {}))
    res = S.compute(runs, write_texts(tmp_path), boot=200)
    assert res["problems"] == []
    t = res["tables"]["messages_en"]["strict"]
    # a: he (2), Tab llo (1) -> 5, Tab " world" (1) -> 11: 4 keys. b: nothing shown: 12 keys. saved (7 + 0) / 23
    assert t["grayling:as_it_comes"]["saved@1"]["value"] == pytest.approx(7 / 23)
    # X: a: 2 + 1 + 6 = 9 keys saved 2; b 0: 2/23
    assert t["X"]["saved@1"]["value"] == pytest.approx(2 / 23)
    d = res["diffs"]["messages_en"]["X"]["saved@1"]
    assert d["value"] == pytest.approx(5 / 23)
    # the rows of the three kinds exist, and the bounds
    assert {"grayling:as_it_comes", "grayling:surer", "grayling:always"} <= set(res["rows"]) and "bound:before:no_auto_space" in res["rows"]
    md = S.render(res, {})
    assert "grayling, Tab without a space, Surer (0.5)" in md and "grayling, space after Tab, Surer (0.5)" in md and "bound: every word predicted before it is typed" in md


def test_gzipped_runs_are_read(tmp_path):
    import gzip
    runs = str(tmp_path / "runs")
    write_run(runs, "X", header("X"), lines_for("a", TEXTS[0]["text"], {2: ["hello"]}) + lines_for("b", TEXTS[1]["text"], {}))
    p = os.path.join(runs, "X", "2026-01-01.jsonl")
    with open(p, "rb") as f, gzip.open(p + ".gz", "wb") as g:
        g.write(f.read())
    os.remove(p)
    res = S.compute(runs, write_texts(tmp_path), boot=50)
    assert res["problems"] == [] and res["tables"]["messages_en"]["strict"]["X"]["saved@1"]["value"] > 0


# ---- systems that ran only some of the texts (an English-only keyboard), and the totals

TEXTS3 = [{"id": "a", "set": "messages", "lang": "en", "text": "hello world"},
          {"id": "b", "set": "messages", "lang": "en", "text": "to be or not"},
          {"id": "c", "set": "sentences", "lang": "es", "text": "hola mundo bonito"}]


def write_texts3(tmp_path):
    p = tmp_path / "texts3.jsonl"
    p.write_text("".join(json.dumps(t) + "\n" for t in TEXTS3))
    return str(p)


def test_a_system_with_only_some_groups_has_na_for_the_others(tmp_path):
    runs = str(tmp_path / "runs")
    full = [r for t in TEXTS3 for r in lines_for(t["id"], t["text"], {})]
    write_run(runs, "full", header("full"), full)
    # only the English messages: a and b, none of the Spanish sentence c
    eng = lines_for("a", TEXTS3[0]["text"], {2: ["hello"]}) + lines_for("b", TEXTS3[1]["text"], {})
    write_run(runs, "eng", header("eng"), eng)
    res = S.compute(runs, write_texts3(tmp_path), boot=50)
    assert res["problems"] == [] and res["texts_used"] == 3
    # the English messages: both systems have numbers; the Spanish group: "eng" has none (n/a), "full" has
    assert res["tables"]["messages_en"]["strict"]["eng"]["saved@1"]["value"] == pytest.approx(2 / 23)
    assert res["tables"]["sentences_es"]["strict"]["eng"]["saved@1"] is None
    assert res["tables"]["sentences_es"]["strict"]["full"]["saved@1"]["value"] == 0
    assert res["systems"]["eng"]["texts"] == 2 and res["systems"]["full"]["texts"] == 3
    assert "n/a" in S.render(res, {})


def test_a_group_run_in_part_is_a_problem(tmp_path):
    runs = str(tmp_path / "runs")
    # the two English messages are one group: a system with a but not b has the group in part
    write_run(runs, "part", header("part"), lines_for("a", TEXTS3[0]["text"], {}))
    res = S.compute(runs, write_texts3(tmp_path), boot=50)
    assert any("has 1 of the 2 texts of messages/en" in p for p in res["problems"])
    # a run in progress (lenient) is read: the texts it has count
    res = S.compute(runs, write_texts3(tmp_path), boot=50, lenient=True)
    assert res["tables"]["messages_en"]["strict"]["part"]["saved@1"] is not None


def test_a_text_one_system_could_not_type_is_left_out_for_every_system(tmp_path):
    runs = str(tmp_path / "runs")
    write_run(runs, "x", header("x"), lines_for("a", TEXTS3[0]["text"], {}) + lines_for("b", TEXTS3[1]["text"], {}))
    write_run(runs, "y", header("y"), lines_for("a", TEXTS3[0]["text"], {}) + [{"id": "b", "error": "could not type it"}])
    res = S.compute(runs, write_texts3(tmp_path), boot=50)
    assert res["problems"] == [] and res["texts_used"] == 1
    assert res["tables"]["messages_en"]["texts"] == 1 and res["tables"]["messages_en"]["chars"] == 11
    # the run's own totals are what the file holds, before that: x has 2 texts (23 states), y 1 text and one error line
    assert res["systems"]["x"]["totals"] == {"texts": 2, "error_texts": 0, "states": 23, "states_shown": 0}
    assert res["systems"]["y"]["totals"] == {"texts": 1, "error_texts": 1, "states": 11, "states_shown": 0}


def test_totals_count_states_and_states_with_something_shown():
    s = {"whole": {"a"}, "errors": [], "recs": {"a": {0: {"s": ["x"]}, 1: {"s": []}, 2: {"s": ["y", "z"]}}}}
    assert S.totals_of(s) == {"texts": 1, "error_texts": 0, "states": 3, "states_shown": 2}
    g = {"whole": {"a"}, "errors": [], "recs": {"a": {0: {"word": "ab", "next": "", "show": True}, 1: {"word": "", "next": "", "show": True}, 2: {"word": "c", "next": "", "show": False}}}}
    assert S.totals_of(g)["states_shown"] == 1


def test_one_grey_suggestion_saves_the_same_with_one_or_three():
    # a system with one grey suggestion: the first three are the first
    T = "hello world"
    s = sg({2: ["hello"]})
    assert S.walk(T, s, 1, True)[0] == S.walk(T, s, 3, True)[0] == 8


def test_the_space_typed_by_the_person_for_every_program(tmp_path):
    """Hand-worked: "hello world" (11 characters), a program with auto_space that gives "hello" after "he" and "world" before "w".
    With the free space: he (2) + take hello (1) -> 5, the space is free -> 6; take world (1): 4 keys, saved 7/11.
    With the space typed: he (2) + take (1) -> 5, the space (1), take world (1): 5 keys, saved 6/11. Grayling's "hello" after "he" with its next
    word " world" shown: he (2) + Tab (1) + Tab (1): 4 keys, saved 7/11 in both (its next word brings its own space)."""
    runs = str(tmp_path / "runs")
    T = "hello world"
    sug = {2: ["hello"], 6: ["world"]}
    write_run(runs, "kbd", header("kbd", auto_space=True), lines_for("a", T, sug))
    write_run(runs, "kbd_typed", header("kbd_typed", auto_space=False), lines_for("a", T, sug))
    g = [dict(rec(n, "llo", " world", True, True), id="a") if n == 2 else dict(rec(n), id="a") for n in range(len(T))]
    write_run(runs, "grayling", header("grayling"), g)
    p = tmp_path / "t.jsonl"
    p.write_text(json.dumps({"id": "a", "set": "messages", "lang": "en", "text": T}) + "\n")
    res = S.compute(runs, str(p), boot=50)
    assert res["problems"] == []
    t = res["tables"]["messages_en"]
    assert t["strict"]["kbd"]["saved@1"]["value"] == pytest.approx(7 / 11)       # as it works: the space is free
    assert t["nospace"]["kbd"]["saved@1"]["value"] == pytest.approx(6 / 11)      # the space typed by the person
    assert t["nospace"]["kbd_typed"]["saved@1"]["value"] == pytest.approx(6 / 11)  # a program without auto_space: the same in both
    assert t["strict"]["grayling:as_it_comes"]["saved@1"]["value"] == pytest.approx(7 / 11)
    assert t["nospace"]["grayling:as_it_comes"]["saved@1"]["value"] == pytest.approx(7 / 11)
    d = res["diffs_nospace"]["messages_en"]["kbd"]["saved@1"]["value"]
    assert d == pytest.approx(1 / 11)                                           # Grayling minus the keyboard, the space typed
    assert "the space typed by the person, for every program" in S.render(res, {})


# ---- Grayling's Tab with a space after the word (rules A to C of walk_tab)

def tabs(T, special, space=True, lang="en"):
    """keys of the Tab walk; `special` {n: record}"""
    return S.walk_tab(T, recs_for(T, special), "0.2", space=space, lang=lang)


def test_space_a_and_free_when_the_text_goes_on_with_a_space():
    T = "any questions please"                    # 20 characters; Tab at n = 5 takes "uestions" (no next word shown)
    r = {5: rec(5, "uestions", "", True, False)}
    # without the space: any q (5) + Tab (1) + " please" typed (7) = 13 keys
    assert tabs(T, r, space=False) == 13
    # with it: the added space is the text's own: free; "please" typed (6): 5 + 1 + 6 = 12
    assert tabs(T, r) == 12


def test_space_b_the_next_word_loses_its_space_and_a_second_tab_takes_it():
    T = "any questions please now"                # 24 characters
    r = {5: rec(5, "uestions", " please", True, True)}
    # without the space: 5 + Tab (1) + Tab " please" (1) + " now" typed (4) = 11
    assert tabs(T, r, space=False) == 11
    # with it: 5 + Tab (1) -> space free -> Tab "please" (1) -> its space free -> "now" typed (3) = 10
    assert tabs(T, r) == 10
    # the next word shown is wrong ("plea" + more letters follow): no second Tab, "pleat" typed: 5 + 1 + 5 = 11 for "any questions pleat"
    assert tabs("any questions pleat", {5: rec(5, "uestions", " please", True, True)}) == 11
    # the next word shown (" plea") is not right: the engine is asked again at the new place (its record at n = 14, after the free space,
    # which shows "please": Tab takes it): 5 + Tab (1) + Tab (1) = 7
    r2 = {5: rec(5, "uestions", " plea", True, True), 14: rec(14, "please", "", True, False)}
    assert tabs("any questions please", r2) == 7


def test_space_c_end_of_text_and_a_character_that_removes_the_space():
    # the end of the text: no cost
    assert tabs("any questions", {5: rec(5, "uestions", "", True, False)}) == 6
    # a comma follows: the person types it, the app removes the space: no cost (the same keys as without the space)
    T = "any questions, please"                   # 5 + Tab + ", please" typed (8) = 14
    r = {5: rec(5, "uestions", "", True, False)}
    assert tabs(T, r) == tabs(T, r, space=False) == 14
    # every character of rule C does the same
    for c in ".,;:!?)]}…%'’-":
        assert tabs("any questions" + c + "x", r) == 5 + 1 + 2, c


def test_space_one_key_more_for_any_other_character_and_the_french_exception():
    r = {5: rec(5, "uestion", "", True, False)}
    # a quotation mark follows: Backspace for the wrong space (1), then '"s' typed (2): 5 + 1 + 1 + 2 = 9 (without the space: 8)
    assert tabs('any question"s', r) == 9 and tabs('any question"s', r, space=False) == 8
    # a slash too
    assert tabs("any question/s", r) == 9
    # French: ? with no space before it keeps the space: one key more; in English it removes it
    rf = {5: rec(5, "uestions", "", True, False)}
    assert tabs("any questions?", rf, lang="fr") == 5 + 1 + 1 + 1
    assert tabs("any questions?", rf, lang="en") == 5 + 1 + 1
    # French with a space before the ?: the space is the text's own: free
    assert tabs("any questions ?", rf, lang="fr") == 5 + 1 + 1   # Tab, space free, ? typed


def test_space_a_not_added_after_other_endings_and_after_punctuation_that_ends_the_text():
    # the text Tab put in ends in ")": no space is added (A), so the space is typed: 5 + Tab + " ok" (3) = 9
    assert tabs("any questions) ok", {5: rec(5, "uestions)", "", True, False)}) == 9
    # the text Tab put in ends in "." (one of . , ! ? ; :): a space is added and the text goes on with one: free
    assert tabs("any questions. Ok", {5: rec(5, "uestions.", "", True, False)}) == 5 + 1 + 2     # Ok typed


def test_grayling_space_rows_in_a_run(tmp_path):
    runs = str(tmp_path / "runs")
    T = TEXTS[0]["text"]  # hello world
    g = [dict(rec(n, "llo", "", True, False), id="a") if n == 2 else dict(rec(n), id="a") for n in range(len(T))]
    gb = [dict(rec(n), id="b") for n in range(len(TEXTS[1]["text"]))]
    write_run(runs, "grayling", header("grayling"), g + gb)
    res = S.compute(runs, write_texts(tmp_path), boot=50)
    t = res["tables"]["messages_en"]
    # a: he (2) + Tab (1) -> 5; the space is free (with) / typed (without); "world" 5: with = 8 keys, without = 9; b nothing: 12 keys
    assert t["strict"]["grayling:as_it_comes"]["saved@1"]["value"] == pytest.approx((11 - 9 + 0) / 23)
    assert t["strict"]["grayling:space_as_it_comes"]["saved@1"]["value"] == pytest.approx((11 - 8) / 23)
    assert "grayling:space_as_it_comes" not in t["nospace"] and "grayling:as_it_comes" in t["nospace"]
    assert res["diffs_space"]["messages_en"]["grayling:as_it_comes"]["saved@1"]["value"] == pytest.approx(1 / 23)
