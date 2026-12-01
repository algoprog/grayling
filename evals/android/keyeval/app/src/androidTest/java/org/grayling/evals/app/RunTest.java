package org.grayling.evals.app;

import android.os.Bundle;
import android.os.SystemClock;
import android.util.Log;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.inputmethod.InputMethodManager;

import androidx.test.platform.app.InstrumentationRegistry;

import org.json.JSONArray;
import org.json.JSONObject;
import org.junit.Test;

import java.io.File;
import java.io.FileWriter;
import java.text.Normalizer;
import java.util.*;

/**
 * Types each text by tapping the keyboard's own keys and records the suggestion strip before every character.
 * Arguments (am instrument -e): system, texts (file readable by the shell), out (name under files/), ids, lang, set, limit, wait (ms, 150), max (ms, 1000).
 * Output files (in the app's files/): <out>.jsonl  {"id","n","s":[...]} or {"id","error"};  <out>.raw.jsonl  what the strip showed, raw, and timings;
 * <out>.stats.json counters.
 */
public class RunTest {
    static final String TAG = "keyeval";
    Dev d;
    Profile prof;
    long waitMs, maxMs;
    int keyEventChars, taps, timeouts, retapped;
    final List<Long> readMs = new ArrayList<>();

    static class Snap {
        List<Dev.N> ns; List<Profile.Cand> strip; String sig; android.graphics.Bitmap crop;
    }

    Snap read() {
        List<Dev.N> ns = d.ime();
        if (ns == null) {
            try { d.showKeyboard(); } catch (Exception e) { }
            SystemClock.sleep(300);
            ns = d.ime();
        }
        Snap s = new Snap();
        s.ns = ns == null ? new ArrayList<>() : ns;
        s.strip = prof.strip(s.ns);
        StringBuilder sb = new StringBuilder();
        for (Profile.Cand c : s.strip) sb.append(c.slot).append(':').append(c.text).append('|');
        s.sig = sb.toString();
        if (prof.pixelStrip()) {
            android.graphics.Rect r = prof.stripRect(s.ns);
            android.graphics.Bitmap full = r == null ? null : d.ua.takeScreenshot();
            if (full != null) {
                android.graphics.Bitmap sw = full.copy(android.graphics.Bitmap.Config.ARGB_8888, false);
                prof.observe(sw);
                s.crop = android.graphics.Bitmap.createBitmap(sw, r.left, r.top, r.width(), r.height());
                int[] px = new int[s.crop.getWidth() * s.crop.getHeight()];
                s.crop.getPixels(px, 0, s.crop.getWidth(), 0, 0, s.crop.getWidth(), s.crop.getHeight());
                s.sig = "px" + java.util.Arrays.hashCode(px);
                sw.recycle(); full.recycle();
            }
        }
        return s;
    }

    /** Waits until the strip has not changed for waitMs (at most maxMs). Fills lastChange (ms since t0). */
    long lastChangeMs;
    Snap stable(long t0) {
        Snap prev = read();
        long changed = SystemClock.uptimeMillis();
        lastChangeMs = 0;
        while (true) {
            SystemClock.sleep(25);
            long now = SystemClock.uptimeMillis();
            Snap s = read();
            if (!s.sig.equals(prev.sig)) { changed = now; lastChangeMs = now - t0; }
            prev = s;
            if (now - changed >= waitMs) return s;
            if (now - t0 >= maxMs) { timeouts++; return s; }
        }
    }

    boolean tapNode(Dev.N n) {
        if (n == null) return false;
        d.tap(n.cx(), n.cy());
        taps++;
        return true;
    }

    /** Waits for a keyboard page whose keys satisfy ok (up to ~1.2 s). */
    Snap waitPage(boolean wantSymbols) {
        Snap s = null;
        for (int i = 0; i < 24; i++) {
            SystemClock.sleep(50);
            s = read();
            if (prof.onSymbols(s.ns) == wantSymbols && !prof.chars(s.ns).isEmpty()) return s;
        }
        return s;
    }

    void keyEvent(char c) {
        KeyCharacterMap m = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD);
        KeyEvent[] es = m.getEvents(new char[]{c});
        if (es == null) throw new IllegalStateException("no key event for " + c);
        for (KeyEvent e : es) d.ua.injectInputEvent(e, true);
        keyEventChars++;
    }

    /** Types one character with the keyboard's keys, given a fresh snapshot of its window. Returns false when it could not. */
    static boolean isBasicLatin(int cp) { return cp < 128; }

    boolean typeChar(int cp, Snap s) {
        String ch = new String(Character.toChars(cp));
        if (cp == ' ') return tapNode(prof.special(s.ns, "space"));
        int lower = Character.toLowerCase(cp);
        boolean upper = lower != cp;
        Map<Integer, Dev.N> m = prof.chars(s.ns);
        boolean sym = prof.onSymbols(s.ns);
        if (upper && !(prof.chars(s.ns).containsKey(cp)) && !(cp < 128) && !prof.chars(s.ns).containsKey(lower) ) { if (longPress(cp, s)) return true; }
        if (upper) {
            if (sym) { tapNode(prof.special(s.ns, "letters")); s = waitPage(false); sym = false; m = prof.chars(s.ns); }
            Dev.N key = m.get(lower);
            Dev.N shift = prof.special(s.ns, "shift");
            if (key == null || shift == null) return false;
            tapNode(shift);
            SystemClock.sleep(120);
            Snap s2 = read();
            Dev.N k2 = prof.chars(s2.ns).get(cp);
            if (k2 == null) k2 = prof.chars(s2.ns).get(lower);
            if (k2 == null) k2 = key;
            return tapNode(k2);
        }
        Dev.N key = m.get(cp);
        if (key == null && cp > 127 && !isBasicLatin(cp)) {
            if (sym) { tapNode(prof.special(s.ns, "letters")); s = waitPage(false); sym = false; }
            if (longPress(cp, s)) return true;
        }
        if (key == null) {
            Dev.N sw = sym ? prof.special(s.ns, "letters") : prof.special(s.ns, "symbols");
            if (sw == null) return false;
            tapNode(sw);
            s = waitPage(!sym);
            key = prof.chars(s.ns).get(cp);
        }
        if (key == null) return false;
        return tapNode(key);
    }

    /** Long-press the key of the base letter and take the accented character from the popup. */
    boolean longPress(int cp, Snap s) {
        String d = Normalizer.normalize(new String(Character.toChars(cp)), Normalizer.Form.NFD);
        int base = d.codePointAt(0);
        switch (cp) { case 0x142: base = 'l'; break; case 0x141: base = 'L'; break; case 0x131: base = 'i'; break; case 0xdf: base = 's'; break; case 0x3c2: base = 0x3c3; break; case 0x153: base = 'o'; break; case 0x152: base = 'O'; break; }
        boolean upper = Character.toLowerCase(cp) != cp;
        int lowBase = Character.toLowerCase(base);
        if (prof.onSymbols(s.ns)) { tapNode(prof.special(s.ns, "letters")); s = waitPage(false); }
        Dev.N key = prof.chars(s.ns).get(lowBase);
        if (key == null) return false;
        if (upper) { Dev.N sh = prof.special(s.ns, "shift"); if (sh == null) return false; tapNode(sh); SystemClock.sleep(150); }
        d_down(key.cx(), key.cy());
        SystemClock.sleep(700 * slow);
        // wait until the popup has stopped moving: the target's bounds are the same on two reads
        Dev.N target = null; android.graphics.Rect last = null;
        for (int tries = 0; tries < 12; tries++) {
            Snap p = read();
            Dev.N t = null;
            for (Dev.N n : p.ns) {
                if (n.b.isEmpty() || !n.visible) continue;
                // a popup cell is a small square: not a suggestion on the strip (which can hold the same word), not a key row
                if (n.b.width() > 140 || n.b.height() > 140 || n.click) continue;
                String tt = n.desc != null ? n.desc : n.text;
                if (tt != null && tt.equals(new String(Character.toChars(cp))) && n != key && !(n.b.centerX() == key.cx() && n.b.centerY() == key.cy())) { t = n; break; }
            }
            if (t != null && last != null && last.equals(t.b)) { target = t; break; }
            last = t == null ? null : new android.graphics.Rect(t.b);
            SystemClock.sleep(100);
        }
        if (target == null) { Log.w(TAG, "longpress: no target for " + cp + " on key " + key.desc); d_up(key.cx(), key.cy()); return false; }
        Log.i(TAG, "longpress " + new String(Character.toChars(cp)) + " key=" + key.desc + key.b + " target=" + target.desc + "/" + target.text + target.b);
        int sx = key.cx(), sy = key.cy();
        for (int k = 1; k <= 4; k++) { d_move(sx + (target.cx() - sx) * k / 4, sy + (target.cy() - sy) * k / 4); SystemClock.sleep(40); }
        SystemClock.sleep(150L * slow);
        d_up(target.cx(), target.cy());
        taps++;
        return true;
    }
    int slow = 1;
    long downT;
    void d_ev(int action, int x, int y) {
        long t = SystemClock.uptimeMillis();
        android.view.MotionEvent e = android.view.MotionEvent.obtain(action == 0 ? t : downT, t, action, x, y, 0);
        e.setSource(android.view.InputDevice.SOURCE_TOUCHSCREEN);
        d.ua.injectInputEvent(e, true);
        if (action == 0) downT = t;
        e.recycle();
    }
    void d_down(int x, int y) { d_ev(0, x, y); }
    void d_move(int x, int y) { d_ev(2, x, y); }
    void d_up(int x, int y) { d_ev(1, x, y); }

    /** Switches the keyboard to the subtype with this hash code, with the system's switcher button (as a person would). */
    void switchSubtype(String hash) throws Exception {
        for (int i = 0; i < 14; i++) {
            String cur = d.sh("settings get secure selected_input_method_subtype").trim();
            if (cur.equals(hash)) { SystemClock.sleep(500); return; }
            List<Dev.N> ns = read().ns;
            Dev.N sw = null;
            for (Dev.N n : ns) if (n.id != null && n.id.endsWith("input_method_nav_ime_switcher")) sw = n;
            if (sw == null) throw new IllegalStateException("no switcher button");
            tapNode(sw);
            SystemClock.sleep(900);
        }
        throw new IllegalStateException("could not switch to subtype " + hash);
    }

    static String shown(String text, int n) { return text.substring(0, n); }

    /** What a person would call the word being typed: the text since the last space. */
    static String partial(String box) {
        int i = Math.max(box.lastIndexOf(' '), box.lastIndexOf('\n'));
        return box.substring(i + 1);
    }

    static String unquote(String s) {
        return s.replaceAll("^[\\u201c\\u201d\\u2018\\u2019\"'\\u00ab\\u00bb]+|[\\u201c\\u201d\\u2018\\u2019\"'\\u00ab\\u00bb]+$", "");
    }

    /** A suggestion that is a word or a few: letters, digits and the inner punctuation of words; no emoji, no icons. */
    static boolean isWord(String s) {
        if (s.isEmpty()) return false;
        boolean letter = false;
        for (int i = 0; i < s.length(); ) {
            int cp = s.codePointAt(i); i += Character.charCount(cp);
            if (Character.isLetterOrDigit(cp)) letter = true;
            else if (cp == '\'' || cp == '\u2019' || cp == '-' || cp == ' ' || cp == '.' || cp == ',' || cp == '?' || cp == '!' || cp == ':' || cp == ';' || cp == '(' || cp == ')' || cp == '"') continue;
            else return false;
        }
        return letter;
    }

    JSONArray clean(List<Profile.Cand> strip, String box) {
        // order of importance: middle, left, right
        List<Profile.Cand> o = new ArrayList<>();
        for (int slot : new int[]{1, 0, 2}) for (Profile.Cand c : strip) if (c.slot == slot) o.add(c);
        String part = partial(box);
        JSONArray a = new JSONArray();
        for (Profile.Cand c : o) {
            String t = c.text;
            if (!isWord(t)) continue;
            if (!part.isEmpty() && unquote(t).equals(part)) continue;
            a.put(t);
        }
        return a;
    }

    /** Types text; returns the lines to write (states), or null on a failure (reason in err[0]). */
    String outName = "x";
    int stopAt = -1; String shotName = null;   // replay up to character stopAt and take a screenshot

    void shot(String name) throws Exception {
        android.graphics.Bitmap b = d.ua.takeScreenshot();
        File dir = new File(d.ctx.getFilesDir(), "shots"); dir.mkdirs();
        try (java.io.FileOutputStream o = new java.io.FileOutputStream(new File(dir, name + ".png"))) { b.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, o); }
    }

    List<String> typeText(String id, String text, String[] err, FileWriter raw) throws Exception {
        d.setBox("");
        d.inst.runOnMainSync(() -> ((InputMethodManager) d.ctx.getSystemService(android.content.Context.INPUT_METHOD_SERVICE)).restartInput(d.act.box));
        d.showKeyboard();
        SystemClock.sleep(400);
        prof.reset();
        List<String> lines = new ArrayList<>();
        int[] cps = text.codePoints().toArray();
        long t0 = SystemClock.uptimeMillis();
        Snap s = stable(t0 - 0);
        int n = 0; // characters typed
        long tTap = SystemClock.uptimeMillis();
        for (int i = 0; i <= cps.length; i++) {
            String box = d.boxText();
            String want = new String(cps, 0, i);
            if (!box.equals(want)) { err[0] = "box '" + box + "' != '" + want + "'"; return null; }
            JSONObject o = new JSONObject();
            o.put("id", id); o.put("n", i);
            o.put("s", clean(s.strip, box));
            if (s.crop != null) {
                String f = Integer.toHexString(id.hashCode()) + "_" + i + ".png";
                File sd = new File(d.ctx.getFilesDir(), "strip_" + outName); sd.mkdirs();
                try (java.io.FileOutputStream fo = new java.io.FileOutputStream(new File(sd, f))) { s.crop.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, fo); }
                o.put("crop", f);
            }
            lines.add(o.toString());
            JSONObject r = new JSONObject();
            r.put("id", id); r.put("n", i); r.put("lat_ms", lastChangeMs);
            JSONArray rs = new JSONArray();
            for (Profile.Cand c : s.strip) rs.put(new JSONArray().put(c.slot).put(c.text));
            r.put("strip", rs);
            raw.write(r.toString() + "\n");
            if (i == cps.length) break;
            if (stopAt == i) { shot(shotName); return lines; }
            // type the next character
            int cp = cps[i];
            boolean ok = typeChar(cp, s);
            long t1 = SystemClock.uptimeMillis();
            String after = new String(cps, 0, i + 1);
            if (ok) {
                // the box must now hold the text so far; allow the keyboard a moment
                for (int k = 0; k < 8 && !d.boxText().equals(after); k++) SystemClock.sleep(40);
                if (!d.boxText().equals(after) && d.boxText().equals(want)) { // tap missed: once more
                    retapped++;
                    ok = typeChar(cp, read());
                    for (int k = 0; k < 8 && !d.boxText().equals(after); k++) SystemClock.sleep(40);
                }
            }
            if (!ok || !d.boxText().equals(after)) {
                // fallback: a key event the keyboard has to notice
                if (d.boxText().equals(want) && cp < 128) {
                    keyEvent((char) cp);
                    SystemClock.sleep(100);
                    Log.w(TAG, "key event for " + new String(Character.toChars(cp)) + " in " + id);
                    lines.add(null); // marker: key-event character at this position
                    lines.remove(lines.size() - 1);
                    keyEventPositions.add(id + ":" + i);
                }
            }
            s = stable(t1);
        }
        String fin = d.boxText();
        if (!fin.equals(text)) { err[0] = "final '" + fin + "'"; return null; }
        return lines;
    }
    final List<String> keyEventPositions = new ArrayList<>();

    /** Types text; after every character reads the tree strip at several delays and the strip's pixels, writes them side by side. */
    void staleTest(String text, String out) throws Exception {
        d.setBox("");
        d.inst.runOnMainSync(() -> ((InputMethodManager) d.ctx.getSystemService(android.content.Context.INPUT_METHOD_SERVICE)).restartInput(d.act.box));
        d.showKeyboard();
        SystemClock.sleep(500);
        Snap s = stable(SystemClock.uptimeMillis());
        JSONArray res = new JSONArray();
        for (int i = 0; i < text.length(); i++) {
            typeChar(text.charAt(i), s);
            JSONObject o = new JSONObject();
            o.put("n", i + 1);
            JSONArray at = new JSONArray();
            for (long delay : new long[]{50, 300, 800, 1500, 3000}) {
                SystemClock.sleep(delay - (at.length() == 0 ? 0 : new long[]{50, 300, 800, 1500, 3000}[at.length() - 1]));
                Snap x = read();
                JSONArray r = new JSONArray();
                for (Profile.Cand c : x.strip) r.put(c.slot + ":" + c.text);
                at.put(new JSONObject().put("t", delay).put("tree", r));
            }
            o.put("reads", at);
            shot("stale_" + (i + 1));
            res.put(o);
            s = read();
        }
        try (FileWriter w = new FileWriter(new File(d.ctx.getFilesDir(), out + ".stale.json"))) { w.write(res.toString()); }
    }

    /** Takes the first suggestion by touching it, after a few letters and after a space; records what the box holds. */
    void autoSpace(String out) throws Exception {
        JSONArray res = new JSONArray();
        for (String start : new String[]{"I thin", "I think that the weath", "I think "}) {
            d.setBox("");
            d.inst.runOnMainSync(() -> ((InputMethodManager) d.ctx.getSystemService(android.content.Context.INPUT_METHOD_SERVICE)).restartInput(d.act.box));
            d.showKeyboard();
            SystemClock.sleep(500);
            Snap s = stable(SystemClock.uptimeMillis());
            for (int i = 0; i < start.length(); i++) {
                typeChar(start.charAt(i), s);
                s = stable(SystemClock.uptimeMillis());
            }
            String before = d.boxText();
            JSONArray strip = clean(s.strip, before);
            Profile.Cand pick = null;
            String part = partial(before);
            for (int slot : new int[]{1, 0, 2}) for (Profile.Cand c : s.strip) if (pick == null && c.slot == slot && isWord(c.text) && !(unquote(c.text).equals(part) && !part.isEmpty())) pick = c;
            if (pick == null && prof.pixelStrip()) {   // words not in the tree: the first suggestion is the middle slot
                android.graphics.Rect r = prof.stripRect(s.ns);
                d.tap(r.left + 416, r.centerY()); taps++;
                pick = new Profile.Cand("(middle slot)", 1, r.left + 416, null);
            } else if (pick == null) { res.put(new JSONObject().put("before", before).put("tapped", JSONObject.NULL)); continue; }
            else tapNode(pick.node);
            SystemClock.sleep(800);
            String after = d.boxText();
            // does the next letter come with a space the keyboard puts in by itself?  (typed with its own key)
            Snap s2 = stable(SystemClock.uptimeMillis());
            typeChar('x', s2);
            SystemClock.sleep(600);
            res.put(new JSONObject().put("before", before).put("strip", strip).put("tapped", pick.text).put("after", after).put("after_next_letter_x", d.boxText()));
        }
        try (FileWriter w = new FileWriter(new File(d.ctx.getFilesDir(), out + ".autospace.json"))) { w.write(res.toString()); }
    }

    /** Replays states "id:n,id:n" and takes a screenshot at each (files/shots/<out>_<k>.png) with the strip as read now. */
    void shots(String list, String all, String out) throws Exception {
        Map<String, String> texts = new HashMap<>();
        for (String line : all.split("\n")) { if (line.trim().isEmpty()) continue; JSONObject t = new JSONObject(line); texts.put(t.getString("id"), t.getString("text")); }
        JSONArray res = new JSONArray();
        int k = 0;
        try (FileWriter raw = new FileWriter(new File(d.ctx.getFilesDir(), out + ".shotraw.jsonl"), true)) {
            for (String item : list.split(",")) {
                int c = item.lastIndexOf(':');
                String id = item.substring(0, c); int n = Integer.parseInt(item.substring(c + 1));
                stopAt = n; shotName = out + "_" + k;
                String[] err = new String[1];
                List<String> lines = typeText(id, texts.get(id), err, raw);
                if (lines == null) { res.put(new JSONObject().put("shot", shotName).put("id", id).put("n", n).put("error", err[0])); }
                else res.put(new JSONObject(lines.get(lines.size() - 1)).put("shot", shotName).put("typed", texts.get(id).substring(0, n)));
                k++;
            }
        }
        try (FileWriter w = new FileWriter(new File(d.ctx.getFilesDir(), out + ".shots.json"))) { w.write(res.toString()); }
    }

    @Test public void run() throws Exception {
        Bundle a = InstrumentationRegistry.getArguments();
        String system = a.getString("system", "gboard");
        prof = Profile.of(system);
        waitMs = Long.parseLong(a.getString("wait", "150"));
        maxMs = Long.parseLong(a.getString("max", "1000"));
        String out = a.getString("out", system);
        outName = out;
        d = new Dev();
        d.launch();
        SystemClock.sleep(1500);
        if (a.getString("subtype") != null) switchSubtype(a.getString("subtype"));
        String textsPath = a.getString("texts", "/data/local/tmp/texts.jsonl");
        Set<String> ids = a.getString("ids") == null ? null : new HashSet<>(Arrays.asList(a.getString("ids").split(",")));
        String lang = a.getString("lang"), set = a.getString("set");
        int limit = Integer.parseInt(a.getString("limit", "1000000"));
        String all = d.sh("cat " + textsPath);
        File dir = d.ctx.getFilesDir();
        Set<String> done = new HashSet<>();
        File res = new File(dir, out + ".jsonl");
        if (res.exists()) {
            try (Scanner sc = new Scanner(res, "UTF-8")) {
                while (sc.hasNextLine()) { String l = sc.nextLine(); if (l.isEmpty()) continue; done.add(new JSONObject(l).getString("id")); }
            }
        }
        String mode = a.getString("mode", "run");
        if (mode.equals("autospace")) { autoSpace(out); return; }
        if (mode.equals("stale")) { staleTest(a.getString("text", "What_are_your_thought").replace('_', ' '), out); return; }
        if (mode.equals("shots")) { shots(a.getString("shots"), all, out); return; }
        int count = 0, ok = 0, bad = 0;
        long tStart = SystemClock.uptimeMillis();
        try (FileWriter w = new FileWriter(res, true); FileWriter raw = new FileWriter(new File(dir, out + ".raw.jsonl"), true)) {
            for (String line : all.split("\n")) {
                if (line.trim().isEmpty()) continue;
                JSONObject t = new JSONObject(line);
                String id = t.getString("id");
                if (ids != null && !ids.contains(id)) continue;
                if (lang != null && !lang.equals(t.optString("lang"))) continue;
                if (set != null && !set.equals(t.optString("set"))) continue;
                if (done.contains(id)) continue;
                if (count++ >= limit) break;
                String text = t.getString("text");
                List<String> lines = null;
                String[] err = new String[1];
                for (int attempt = 0; attempt < 2 && lines == null; attempt++) {
                    slow = attempt + 1;
                    try { lines = typeText(id, text, err, raw); } catch (Exception e) { err[0] = e.toString(); }
                    if (lines == null) Log.w(TAG, id + " attempt " + attempt + ": " + err[0]);
                }
                if (lines == null) {
                    w.write(new JSONObject().put("id", id).put("error", err[0]).toString() + "\n");
                    bad++;
                } else {
                    for (String l : lines) w.write(l + "\n");
                    ok++;
                }
                w.flush(); raw.flush();
                Bundle st = new Bundle();
                st.putString("stream", id + (lines == null ? " ERROR " + err[0] : " ok") + "\n");
                d.inst.sendStatus(0, st);
                Log.i(TAG, "done " + id + " " + (lines == null ? "ERROR " + err[0] : "ok") + " " + ok + "/" + (ok + bad));
            }
        }
        JSONObject stats = new JSONObject().put("typed", ok).put("errors", bad).put("taps", taps).put("key_event_chars", keyEventChars)
                .put("retapped", retapped).put("timeouts", timeouts).put("seconds", (SystemClock.uptimeMillis() - tStart) / 1000)
                .put("key_event_at", new JSONArray(keyEventPositions));
        try (FileWriter w = new FileWriter(new File(dir, out + ".stats.json"))) { w.write(stats.toString()); }
    }
}
