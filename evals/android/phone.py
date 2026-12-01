"""Small helper to drive the phone's settings screens through adb (uiautomator dump + input tap).
usage as module:  p = Phone("gray-emu1"); p.show(); p.click("Text correction")
The adb runs inside the docker container CONTAINER (see README)."""
import re, subprocess, sys, time
import xml.etree.ElementTree as ET


class Phone:
    def __init__(self, container, adb="/work/sdk/platform-tools/adb"):
        self.c, self.adb = container, adb

    def run(self, *args, check=True, timeout=120):
        r = subprocess.run(["docker", "exec", self.c, self.adb, *args], capture_output=True, text=True, timeout=timeout)
        if check and r.returncode:
            raise RuntimeError(r.stderr or r.stdout)
        return r.stdout

    def sh(self, cmd):
        return self.run("shell", cmd)

    def dump(self):
        for _ in range(5):
            out = self.sh("uiautomator dump /sdcard/u.xml >/dev/null 2>&1; cat /sdcard/u.xml")
            if "<hierarchy" in out:
                break
            time.sleep(1)
        root = ET.fromstring(out[out.index("<hierarchy"):])
        nodes = []
        for e in root.iter("node"):
            m = re.match(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", e.get("bounds", ""))
            if not m:
                continue
            x1, y1, x2, y2 = map(int, m.groups())
            nodes.append(dict(text=e.get("text", ""), desc=e.get("content-desc", ""), id=e.get("resource-id", ""),
                              cls=e.get("class", ""), checked=e.get("checked") == "true", checkable=e.get("checkable") == "true",
                              click=e.get("clickable") == "true", b=(x1, y1, x2, y2), cx=(x1 + x2) // 2, cy=(y1 + y2) // 2,
                              pkg=e.get("package", "")))
        return nodes

    def show(self, nodes=None):
        for n in nodes or self.dump():
            if n["text"] or n["desc"] or n["checkable"]:
                print(f'{n["cx"]:5d},{n["cy"]:5d} {"[x]" if n["checked"] else "[ ]" if n["checkable"] else "   "} {n["text"]!r} {n["desc"]!r} {n["id"].split("/")[-1]}')

    def find(self, pattern, nodes=None):
        rx = re.compile(pattern, re.I)
        return [n for n in (nodes or self.dump()) if rx.fullmatch(n["text"]) or rx.fullmatch(n["desc"])]

    def tap(self, x, y):
        self.sh(f"input tap {x} {y}")

    def click(self, pattern, wait=1.0):
        hit = self.find(pattern)
        if not hit:
            raise RuntimeError("not found: " + pattern)
        self.tap(hit[0]["cx"], hit[0]["cy"])
        time.sleep(wait)

    def swipe_up(self):
        self.sh("input swipe 540 1900 540 700 300")
        time.sleep(0.8)

    def scan(self, pages=8):
        """Every labelled row of the current list, scrolled through from the top: [(title, summary, switch state or None)]."""
        for _ in range(4):
            self.sh("input swipe 540 600 540 1900 200")
        time.sleep(0.5)
        rows, seen = [], set()
        for _ in range(pages):
            nodes = self.dump()
            texts = sorted([n for n in nodes if n["id"].endswith("/title") or n["id"].endswith("/summary")], key=lambda n: n["cy"])
            sw = [n for n in nodes if n["checkable"] and n["cx"] > 800]
            for n in texts:
                if n["id"].endswith("/title"):
                    st = None
                    for w in sw:
                        if abs(w["cy"] - n["cy"]) < 60:
                            st = w["checked"]
                    summ = next((m["text"] for m in texts if m["id"].endswith("/summary") and 0 < m["cy"] - n["cy"] < 130), "")
                    key = (n["text"], summ)
                    if key not in seen:
                        seen.add(key)
                        rows.append((n["text"], summ, st))
            before = len(seen)
            self.swipe_up()
            if before == len(seen) and len(rows) and _ > 0:
                after = self.dump()
                if not any(r for r in after if r["id"].endswith("/title") and (r["text"], "") not in seen and r["text"] not in [x[0] for x in rows]):
                    break
        return rows

    def set_switch(self, title, want, scrolls=6):
        """Turn the switch of the row titled TITLE (regex) on or off, scrolling down to find it. Returns the state found before."""
        for _ in range(4):
            self.sh("input swipe 540 600 540 1900 200")
        rx = re.compile(title, re.I)
        for i in range(scrolls):
            nodes = self.dump()
            rows = [n for n in nodes if n["id"].endswith("/title") and rx.fullmatch(n["text"])] or \
                   [n for n in nodes if not n["checkable"] and rx.fullmatch(n["text"])]
            sws = [n for n in nodes if n["checkable"] and n["cx"] > 800]
            if rows and sws:
                r = rows[0]
                sw = min(sws, key=lambda w: abs(w["cy"] - r["cy"]))
                if abs(sw["cy"] - r["cy"]) < 100 and 150 < r["cy"] < 2300:
                    before = sw["checked"]
                    if before != want:
                        self.tap(sw["cx"], sw["cy"])
                        time.sleep(0.8)
                        ok = self.find(r"OK", self.dump())  # a confirmation (e.g. "this clears learned data")
                        if ok and not want is None and any("Warning" in n["text"] for n in self.dump()):
                            self.tap(ok[0]["cx"], ok[0]["cy"])
                            time.sleep(0.8)
                        now = [n for n in self.dump() if n["checkable"] and abs(n["cy"] - sw["cy"]) < 20 and n["cx"] > 800]
                        if not now or now[0]["checked"] != want:
                            raise RuntimeError(f"could not set {title}")
                    return before
            self.swipe_up()
        raise RuntimeError("row not found: " + title)

    def back(self):
        self.sh("input keyevent 4")
        time.sleep(0.8)


if __name__ == "__main__":
    p = Phone(sys.argv[1])
    for a in sys.argv[2:]:
        if a == "show": p.show()
        elif a == "back": p.back()
        elif a == "up": p.swipe_up()
        else: p.click(a)
