package org.grayling.evals.app;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** What differs between keyboards: where the keys and the suggestion strip are in the accessibility tree. */
public abstract class Profile {
    /** One suggestion on the strip. slot: 0 left, 1 middle, 2 right (by position on the strip). */
    public static class Cand {
        public String text; public int slot; public int x; public Dev.N node;
        Cand(String t, int s, int x, Dev.N n) { text = t; slot = s; this.x = x; node = n; }
    }

    public abstract String name();
    /** Candidates on the strip as the keyboard shows them (nothing filtered). */
    public abstract List<Cand> strip(List<Dev.N> ns);
    /** Special keys by role: shift, symbols (to the symbols page), letters (back), space. */
    public abstract Dev.N special(List<Dev.N> ns, String role);

    /** True when the strip's words are not in the accessibility tree: they are then read from a screenshot of stripRect (and OCR'd later). */
    public boolean pixelStrip() { return false; }
    /** Called with every full screenshot taken for a pixel-read strip (a keyboard whose accessibility tree is stale can find its page from it). */
    public void observe(android.graphics.Bitmap full) { }
    public android.graphics.Rect stripRect(List<Dev.N> ns) { return null; }

    public boolean onSymbols(List<Dev.N> ns) { return special(ns, "letters") != null; }
    public void reset() { }

    private static final java.util.regex.Pattern NAMED = java.util.regex.Pattern.compile("^([A-Za-z]), ([a-z ]+)$");
    private static final Map<String, String> MARKS = new HashMap<>();
    static {
        MARKS.put("cedilla", "\u0327"); MARKS.put("breve", "\u0306"); MARKS.put("diaeresis", "\u0308"); MARKS.put("circumflex", "\u0302");
        MARKS.put("acute", "\u0301"); MARKS.put("grave", "\u0300"); MARKS.put("caron", "\u030c"); MARKS.put("ogonek", "\u0328");
        MARKS.put("dot above", "\u0307"); MARKS.put("macron", "\u0304"); MARKS.put("tilde", "\u0303"); MARKS.put("ring above", "\u030a");
        MARKS.put("double acute", "\u030b");
    }
    private static final java.util.regex.Pattern CORRECTS = java.util.regex.Pattern.compile("^(.) corrects .+$", java.util.regex.Pattern.DOTALL);

    /** The character a key types, from its description ("q", or "l corrects la to LA" on HeliBoard); -1 when it is no character key. */
    protected static int keyChar(String d) {
        if (d == null) return -1;
        if (d.codePointCount(0, d.length()) == 1) return d.codePointAt(0);
        // Gboard names its direct accent keys: "S, cedilla", "G, breve", "Dotless I"
        if (d.equals("Dotless I")) return 0x131;
        java.util.regex.Matcher nm = NAMED.matcher(d);
        if (nm.matches()) {
            String mark = MARKS.get(nm.group(2).toLowerCase());
            if (mark != null) {
                String c = java.text.Normalizer.normalize(nm.group(1).toLowerCase() + mark, java.text.Normalizer.Form.NFC);
                if (c.codePointCount(0, c.length()) == 1) return c.codePointAt(0);
            }
        }
        java.util.regex.Matcher m = CORRECTS.matcher(d);
        if (m.matches() && m.group(1).codePointCount(0, m.group(1).length()) == 1) return m.group(1).codePointAt(0);
        return -1;
    }

    protected static Dev.N byDesc(List<Dev.N> ns, String regex) {
        for (Dev.N n : ns) if (n.visible && n.desc != null && n.desc.matches(regex) && !n.b.isEmpty()) return n;
        return null;
    }

    /** The keys of the page now shown, by the character they type. */
    public Map<Integer, Dev.N> chars(List<Dev.N> ns) {
        Map<Integer, Dev.N> m = new HashMap<>();
        for (Dev.N n : ns) {
            if (!n.visible || n.b.isEmpty() || n.desc == null) continue;
            int cp = keyChar(n.desc);
            if (cp < 0) continue;
            if (n.b.top < inputTop(ns)) continue;
            m.putIfAbsent(cp, n);
        }
        return m;
    }

    /** y of the first key row (below the strip). */
    protected int inputTop(List<Dev.N> ns) { return 0; }

    /** Items inside the subtree of the first node whose id ends with idSuffix. */
    protected static List<Dev.N> subtree(List<Dev.N> ns, String idSuffix) {
        List<Dev.N> out = new ArrayList<>();
        int d = -1;
        for (Dev.N n : ns) {
            if (d < 0) { if (n.id != null && n.id.endsWith(idSuffix)) d = n.depth; continue; }
            if (n.depth <= d) break;
            out.add(n);
        }
        return out;
    }

    protected static Dev.N byId(List<Dev.N> ns, String idSuffix) {
        for (Dev.N n : ns) if (n.id != null && n.id.endsWith(idSuffix) && n.visible) return n;
        return null;
    }

    protected static List<Cand> bySlots(List<Dev.N> items, int left, int right) {
        List<Cand> out = new ArrayList<>();
        int w = Math.max(1, right - left);
        for (Dev.N n : items) {
            int c = n.cx();
            int slot = (c - left) * 3 / w;
            out.add(new Cand(n.label(), Math.max(0, Math.min(2, slot)), c, n));
        }
        out.sort((a, b) -> a.x - b.x);
        return out;
    }

    public static Profile of(String system) {
        if (system.startsWith("gboard")) return new Gboard();
        if (system.startsWith("heliboard")) return new Heli();
        if (system.startsWith("futo")) return new Futo();
        if (system.startsWith("aosp")) return new Aosp();
        throw new IllegalArgumentException("no profile for " + system);
    }

    public static class Gboard extends Profile {
        public String name() { return "gboard"; }
        @Override protected int inputTop(List<Dev.N> ns) {
            Dev.N h = byId(ns, "keyboard_header_view_holder");
            return h == null ? 0 : h.b.bottom;
        }
        public List<Cand> strip(List<Dev.N> ns) {
            Dev.N box = byId(ns, "softkey_holder_fixed_candidates");
            List<Dev.N> items = new ArrayList<>();
            if (box == null) return new ArrayList<>();
            for (Dev.N n : subtree(ns, "softkey_holder_fixed_candidates"))
                if (n.click && n.visible && n.desc != null && !n.desc.isEmpty()) items.add(n);
            return bySlots(items, box.b.left, box.b.right);
        }
        public Dev.N special(List<Dev.N> ns, String role) {
            switch (role) {
                case "shift": return byId(ns, "key_pos_shift");
                case "symbols": return byId(ns, "key_pos_switch_to_symbol");
                case "letters": return byId(ns, "key_pos_back_to_prime");
                case "space": return byId(ns, "key_pos_space");
            }
            return null;
        }
    }

    /** HeliBoard 4.x: strip items are TextViews in suggestions_strip; keys are virtual nodes of keyboard_view. */
    public static class Heli extends Profile {
        public String name() { return "heliboard"; }
        @Override protected int inputTop(List<Dev.N> ns) {
            Dev.N k = byId(ns, "/keyboard_view_wrapper");
            return k == null ? 0 : k.b.top;
        }
        public List<Cand> strip(List<Dev.N> ns) {
            Dev.N box = byId(ns, "/suggestions_strip");
            List<Dev.N> items = new ArrayList<>();
            if (box == null) return new ArrayList<>();
            for (Dev.N n : subtree(ns, "/suggestions_strip")) {
                if (!n.click || !n.visible || !n.enabled) continue;
                String t = n.text != null && !n.text.isEmpty() ? n.text : n.desc;
                if (t == null || t.isEmpty() || t.equals("No suggestion")) continue;
                n.text = t;
                items.add(n);
            }
            return bySlots(items, box.b.left, box.b.right);
        }
        public Dev.N special(List<Dev.N> ns, String role) {
            switch (role) {
                case "shift": return byDesc(ns, "Shift( .*)?");
                case "symbols": return byDesc(ns, "Symbols( .*)?");
                case "letters": return byDesc(ns, "Letters( .*)?");
                case "space": return byDesc(ns, "Space( .*)?");
            }
            return null;
        }
    }

    /** The AOSP keyboard (LatinIME of the Android 17 image): the strip's items are clickable nodes left of the voice key. */
    public static class Aosp extends Profile {
        public String name() { return "aosp"; }
        @Override protected int inputTop(List<Dev.N> ns) {
            Dev.N v = byId(ns, "suggestions_strip_voice_key");
            return v == null ? 0 : v.b.bottom;
        }
        public List<Cand> strip(List<Dev.N> ns) {
            Dev.N v = byId(ns, "suggestions_strip_voice_key");
            List<Dev.N> items = new ArrayList<>();
            if (v == null) return new ArrayList<>();
            for (Dev.N n : ns) {
                if (!n.click || !n.visible || n == v) continue;
                if (n.b.top < v.b.top - 8 || n.b.bottom > v.b.bottom + 8 || n.b.right > v.b.left + 4) continue;
                String t = n.text != null && !n.text.isEmpty() ? n.text : n.desc;
                if (t == null || t.isEmpty() || t.equals("No suggestion")) continue;
                n.text = t;
                items.add(n);
            }
            return bySlots(items, 95, v.b.left);
        }
        public Dev.N special(List<Dev.N> ns, String role) {
            switch (role) {
                case "shift": return byDesc(ns, "Shift( .*)?");
                case "symbols": return byDesc(ns, "Symbols( .*)?");
                case "letters": return byDesc(ns, "Letters( .*)?");
                case "space": return byDesc(ns, "Space( .*)?");
            }
            return null;
        }
    }

    /**
     * FUTO Keyboard 0.1.x. Its accessibility tree is stale after a page change (it keeps listing the letter keys on the symbols page) and
     * does not hold the strip's words, so: the page is found from a screenshot (the bottom-left key reads "?123" or "ABC"), the symbols
     * page has fixed key positions (measured from a screenshot, see README), the letters page uses the tree (its keys never move).
     */
    public static class Futo extends Profile {
        private boolean symbols = false;
        private int[] ref;
        public String name() { return "futo"; }
        @Override protected int inputTop(List<Dev.N> ns) {
            Dev.N k = byId(ns, "main_keyboard_frame");
            return k == null ? 0 : k.b.top;
        }
        public List<Cand> strip(List<Dev.N> ns) { return new ArrayList<>(); }
        @Override public boolean pixelStrip() { return true; }
        @Override public android.graphics.Rect stripRect(List<Dev.N> ns) {
            Dev.N bar = byId(ns, "ActionBar");
            if (bar == null) return null;
            return new android.graphics.Rect(125, bar.b.top + 2, 955, bar.b.bottom - 2);
        }
        @Override public void observe(android.graphics.Bitmap full) {
            int[] d = new int[16 * 16];
            android.graphics.Bitmap k = android.graphics.Bitmap.createBitmap(full, 10, 2116, 150, 150);
            android.graphics.Bitmap sm = android.graphics.Bitmap.createScaledBitmap(k, 16, 16, true);
            sm.getPixels(d, 0, 16, 0, 0, 16, 16);
            for (int i = 0; i < d.length; i++) d[i] = (((d[i] >> 16) & 255) + ((d[i] >> 8) & 255) + (d[i] & 255)) / 3;
            if (ref == null) { ref = d; symbols = false; return; }   // the first look is at the letters page
            long diff = 0;
            for (int i = 0; i < d.length; i++) diff += Math.abs(d[i] - ref[i]);
            symbols = diff > 600;
        }
        @Override public void reset() { symbols = false; }
        @Override public boolean onSymbols(List<Dev.N> ns) { return symbols; }
        private static Dev.N at(String ch, int x, int y) {
            Dev.N n = new Dev.N(); n.desc = ch; n.visible = true; n.enabled = true; n.click = true;
            n.b.set(x - 40, y - 60, x + 40, y + 60);
            return n;
        }
        private static final int[] COL = {58, 165, 272, 379, 486, 593, 700, 807, 914, 1021};
        @Override public Map<Integer, Dev.N> chars(List<Dev.N> ns) {
            if (!symbols) return super.chars(ns);
            Map<Integer, Dev.N> m = new HashMap<>();
            String r1 = "1234567890", r2 = "@#$_%&-+()";
            for (int i = 0; i < 10; i++) { m.put((int) r1.charAt(i), at(r1.substring(i, i + 1), COL[i], 1706)); m.put((int) r2.charAt(i), at(r2.substring(i, i + 1), COL[i], 1863)); }
            String r3 = "*\"':;!?"; int[] x3 = {219, 326, 432, 540, 646, 753, 860};
            for (int i = 0; i < 7; i++) m.put((int) r3.charAt(i), at(r3.substring(i, i + 1), x3[i], 2020));
            m.put((int) ',', at(",", 218, 2180)); m.put((int) '/', at("/", 753, 2180)); m.put((int) '.', at(".", 860, 2180));
            return m;
        }
        public Dev.N special(List<Dev.N> ns, String role) {
            if (symbols) {
                switch (role) {
                    case "letters": return at("ABC", 85, 2180);
                    case "space": return at(" ", 540, 2180);
                }
                return null;
            }
            switch (role) {
                case "shift": return byDesc(ns, "Shift");
                case "symbols": return byDesc(ns, "Symbols");
                case "space": return byDesc(ns, "Space");
            }
            return null;
        }
    }
}
