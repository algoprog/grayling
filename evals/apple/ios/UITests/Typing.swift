// Types each text, one character at a time, through the software keyboard, and reads the suggestion bar of the keyboard (the
// accessibility tree: the bar is `Typing Predictions` in the keyboard) before every character. The app writes the text of the box
// after every change (texts.jsonl) so that the records can be checked against what was meant to be typed.
import XCTest

struct Job: Decodable {
    struct T: Decodable { let id: String; let text: String }
    let texts: [T]
    var keyboard_dir: String? = nil     // the simulator's Library/Keyboard, emptied before every text
    var wait_ms: Int? = nil
    var shot_every: Int? = nil          // a picture of the first text at these states
    var dump: Bool? = nil               // the accessibility tree at a few states of the first text
    var inline: Bool? = nil
    var delay_ms: Int? = nil
    var chars: [String]? = nil          // letters that are not on the first layer of the keyboard (typed by press and hold)
    var reset_handshake: Bool? = nil   // ask the script that runs the simulator to reset the keyboard before every text
    var mode: String? = nil             // "taps" (taps on the keys, the default) or "text" (typeText)
    var traits_default: Bool? = nil
}

final class Typing: XCTestCase {
    let dir = "/tmp/evals-apple"
    func readAck() -> String { (try? String(contentsOfFile: "\(dir)/ack", encoding: .utf8)) ?? "" }
    func waitAck(_ want: String, _ secs: Double) -> Bool {
        let end = Date().addingTimeInterval(secs)
        while Date() < end {
            if readAck() == want { return true }
            usleep(5000)
        }
        return false
    }
    func shot(_ name: String) {
        let png = XCUIScreen.main.screenshot().pngRepresentation
        try? FileManager.default.createDirectory(atPath: "\(dir)/shots", withIntermediateDirectories: true)
        try? png.write(to: URL(fileURLWithPath: "\(dir)/shots/\(name).png"))
    }
    func log(_ s: String) { NSLog("%@", s) }
    func append(_ path: String, _ s: String) {
        guard let d = (s + "\n").data(using: .utf8) else { return }
        if let h = FileHandle(forWritingAtPath: path) { h.seekToEndOfFile(); h.write(d); try? h.close() } else { try? d.write(to: URL(fileURLWithPath: path)) }
    }
    func jsonString(_ o: Any) -> String {
        let d = try! JSONSerialization.data(withJSONObject: o, options: [.withoutEscapingSlashes, .sortedKeys])
        return String(data: d, encoding: .utf8)!
    }

    // The items of the bar: the labelled elements below the one labelled `Typing Predictions`, left to right.
    func collect(_ s: XCUIElementSnapshot, _ out: inout [[String: Any]]) {
        for c in s.children {
            if !c.label.isEmpty {
                out.append(["t": c.label, "x": Int(c.frame.minX), "w": Int(c.frame.width), "k": c.elementType.rawValue])
            } else { collect(c, &out) }
        }
    }
    var barQuery: XCUIElement!
    func readBar(_ app: XCUIApplication) -> [[String: Any]]? {
        guard let s = try? barQuery.snapshot() else { return nil }
        var out: [[String: Any]] = []
        collect(s, &out)
        out.sort { ($0["x"] as! Int) < ($1["x"] as! Int) }
        return out
    }
    func sig(_ b: [[String: Any]]?) -> String { b.map { jsonString($0) } ?? "nil" }


    // ---- typing by touching the keys of the software keyboard
    var accentMap: [String: [Double]] = [:]  // accented letter -> where to drag to from the middle of its base key
    func loadAccents() {
        if let d = try? Data(contentsOf: URL(fileURLWithPath: "\(dir)/accents.json")), let m = try? JSONDecoder().decode([String: [Double]].self, from: d) { accentMap = m }
    }
    func baseOf(_ ch: String) -> String {
        let special = ["ł": "l", "ß": "s", "œ": "o", "æ": "a", "ø": "o", "đ": "d"]
        if let b = special[ch] { return b }
        return baseLetter(ch)
    }
    var curIndex = "calib"
    // the last line the app wrote for this text: {"n", "text" (typed), "grey" (the inline prediction)}
    func lastRecord() -> [String: Any] {
        let lines = ((try? String(contentsOfFile: "\(dir)/texts-\(curIndex).jsonl", encoding: .utf8)) ?? "").split(separator: "\n")
        guard let l = lines.last, let d = try? JSONSerialization.jsonObject(with: Data(l.utf8)) as? [String: Any] else { return [:] }
        return d
    }
    func lastText() -> String {
        let lines = ((try? String(contentsOfFile: "\(dir)/texts-\(curIndex).jsonl", encoding: .utf8)) ?? "").split(separator: "\n")
        guard let l = lines.last, let d = try? JSONSerialization.jsonObject(with: Data(l.utf8)) as? [String: Any] else { return "" }
        return (d["text"] as? String) ?? ""
    }
    // Finds, for every letter of the job that needs press and hold, where the accent popup puts it: sweeps a drag from the base key over
    // the strip above it and sees what the box says (the box is read from the app), then deletes it again.
    func testCalibrate() throws {
        let job = try JSONDecoder().decode(Job.self, from: Data(contentsOf: URL(fileURLWithPath: "\(dir)/job.json")))
        let app = XCUIApplication()
        app.launchEnvironment = ["EVALS_DIR": dir, "TEXT_INDEX": "calib", "TEXT_ID": "calib", "INLINE": "0", "TRAITS": "plain"]
        try? FileManager.default.removeItem(atPath: "\(dir)/ack")
        app.launch()
        _ = waitAck("calib:0", 30)
        sleep(1)
        let cont = app.buttons["Continue"]
        if cont.waitForExistence(timeout: 0.3) { cont.tap() }
        refreshKeys(app)
        var groups: [String: Set<String>] = [:]
        var found: [String: [Double]] = [:]
        for c in job.chars ?? [] {
            let l = c.lowercased()
            if l.unicodeScalars.first!.value < 128 { continue }
            if let p = keymap[l], let del = keymap["id:delete"] {     // a key that says so: does it type it?
                let before = lastText()
                touch(app, p); usleep(350_000)
                let now = lastText()
                if now.count == before.count + 1, now.hasSuffix(l) { found[l] = [999, 999]; touch(app, del); usleep(250_000); continue }
                if now.count > before.count { touch(app, del); usleep(250_000) }
            }
            groups[baseOf(l), default: []].insert(l)
        }
        let c0 = app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0))
        for (base, targets) in groups.sorted(by: { $0.key < $1.key }) {
            guard let bk = keymap[base], let del = keymap["id:delete"] else { log("calibrate: no key for \(base)"); continue }
            var seen: [String: [Double]] = [:]
            for dx in stride(from: -260.0, through: 260.0, by: 20.0) {
                let before = lastText()
                pressDrag(c0.withOffset(CGVector(dx: bk.x, dy: bk.y)), c0.withOffset(CGVector(dx: bk.x + dx, dy: bk.y - 60)))
                usleep(350_000)
                let now = lastText()
                if now.count == before.count + 1, let ch = now.last.map(String.init), ch != base { seen[ch, default: []].append(dx) }
                if now.count > before.count { touch(app, del); usleep(250_000) }
            }
            for t in targets {
                if let xs = seen[t], let lo = xs.min(), let hi = xs.max() { found[t] = [(lo + hi) / 2, -60] } else { log("calibrate: \(t) (from \(base)) not found; seen \(seen.mapValues { $0.count })") }
            }
            log("calibrate \(base): \(seen)")
        }
        let d = try JSONSerialization.data(withJSONObject: found, options: [.sortedKeys])
        try d.write(to: URL(fileURLWithPath: "\(dir)/accents.json"))
        app.terminate()
    }

    var keymap: [String: CGPoint] = [:]      // label of the key on the layer that is showing -> its centre
    var longPressed: [String: CGPoint] = [:]
    // The keys that show now, from the accessibility tree of the app (`Key, 0x…, {{x, y}, {w, h}}, identifier: '…', label: '…'`;
    // asking for the keyboard's snapshot takes ten seconds and fails).
    func refreshKeys(_ app: XCUIApplication) {
        let d = app.debugDescription
        var m: [String: CGPoint] = [:]
        let re = try! NSRegularExpression(pattern: "(?:Key|Button), 0x[0-9a-f]+, \\{\\{([0-9.\\-]+), ([0-9.\\-]+)\\}, \\{([0-9.]+), ([0-9.]+)\\}\\}(.*)$")
        for line in d.split(separator: "\n") {
            let l = String(line)
            guard let r = re.firstMatch(in: l, range: NSRange(l.startIndex..., in: l)) else { continue }
            func g(_ i: Int) -> String { String(l[Range(r.range(at: i), in: l)!]) }
            let w = Double(g(3))!, h = Double(g(4))!
            if w <= 0 || h <= 0 { continue }
            let p = CGPoint(x: Double(g(1))! + w / 2, y: Double(g(2))! + h / 2)
            let rest = g(5)
            if let i = rest.range(of: "identifier: '") {
                var id = String(rest[i.upperBound...])
                if let e = id.range(of: "', label: '") { id = String(id[..<e.lowerBound]) } else { id = String(id.dropLast()) }
                m["id:" + id] = p
            }
            if let i = rest.range(of: "label: '") {
                var lab = String(rest[i.upperBound...])
                if let e = lab.range(of: "', ") { lab = String(lab[..<e.lowerBound]) } else if lab.hasSuffix("'") { lab = String(lab.dropLast()) }
                if !lab.isEmpty { m[lab] = p }
            }
        }
        keymap = m
    }
    // a final sigma turns into a sigma when a letter follows it
    func sameText(_ a: String, _ b: String) -> Bool { a.replacingOccurrences(of: "ς", with: "σ") == b.replacingOccurrences(of: "ς", with: "σ") }
    func pressDrag(_ from: XCUICoordinate, _ to: XCUICoordinate) {
        from.press(forDuration: 0.9, thenDragTo: to, withVelocity: .default, thenHoldForDuration: 0.25)
    }
    func touch(_ app: XCUIApplication, _ p: CGPoint, hold: Double = 0) {
        let c = app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0)).withOffset(CGVector(dx: p.x, dy: p.y))
        if hold > 0 { c.press(forDuration: hold) } else { c.tap() }
    }
    func onLetters() -> Bool { keymap["a"] != nil || keymap["q"] != nil || keymap["α"] != nil || keymap["ε"] != nil }
    func baseLetter(_ ch: String) -> String {
        let d = ch.decomposedStringWithCanonicalMapping
        return String(d.unicodeScalars.first!).lowercased()
    }
    // Types one character; false if it cannot be done.
    func tapChar(_ app: XCUIApplication, _ ch: String) -> Bool {
        if ch == "ς" { return tapChar(app, "σ") }   // the Greek keyboard makes the final sigma itself, at the end of a word
        if keymap.isEmpty { refreshKeys(app) }
        if keymap.isEmpty { return false }
        let key = ch == " " ? "id:space" : ch
        if ch.unicodeScalars.first!.value > 127, ch.count == 1, accentMap[ch.lowercased()] != nil, !onLetters(), let l = keymap["letters"] ?? keymap["id:more"] {
            touch(app, l); usleep(100_000); refreshKeys(app)    // back to the letters (after a digit or a punctuation mark)
        }
        if ch.unicodeScalars.first!.value > 127, ch.count == 1, onLetters(), let off = accentMap[ch.lowercased()] {
            let lowerCh = ch.lowercased()
            let c0 = app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0))
            if off[0] > 900 {      // a key of its own
                if lowerCh != ch { guard let sh = keymap["id:shift"] else { return false }; touch(app, sh); usleep(60_000) }
                guard let p = keymap[lowerCh] else { return false }
                touch(app, p)
                return true
            }
            for attempt in 0..<3 {
                let before = lastText()
                if lowerCh != ch { guard let sh = keymap["id:shift"] else { return false }; touch(app, sh); usleep(60_000) }
                // press and hold on the base letter, drag to the accent, stay a moment, let go
                guard let bk = keymap[baseOf(lowerCh)] else { return false }
                pressDrag(c0.withOffset(CGVector(dx: bk.x, dy: bk.y)), c0.withOffset(CGVector(dx: bk.x + off[0], dy: bk.y + off[1])))
                let end = Date().addingTimeInterval(1.5)
                var now = lastText()
                while now.count == before.count && Date() < end { usleep(50_000); now = lastText() }
                if sameText(now, before + ch) { return true }
                log("accent \(ch): attempt \(attempt) gave [\(now.suffix(2))] after [\(before.suffix(2))]")
                if now.count > before.count, let del = keymap["id:delete"] { touch(app, del); usleep(300_000) }
            }
            return false
        }
        for _ in 0..<4 {
            if let p = keymap[key] {
                touch(app, p)
                if !onLetters() || ch.lowercased() != ch { refreshKeys(app) }
                return true
            }
            // Turkish: I is shift + the dotless key, İ is shift + the dotted one
            var lower = ch.lowercased()
            if ch == "I", keymap["ı"] != nil { lower = "ı" }
            if ch == "İ" { lower = "i" }
            if lower != ch, ch.count == 1 {       // a capital: the shift key, then the key (same place as the small letter)
                if keymap[lower] == nil && onLetters() == false { if let l = keymap["letters"] ?? keymap["id:more"] { touch(app, l); usleep(100_000); refreshKeys(app) }; continue }
                guard let sh = keymap["id:shift"], let p = keymap[lower] else { break }
                for _ in 0..<3 {     // the shift has to have taken: else the small letter is in the box; delete it and try again
                    let before = lastText()
                    touch(app, sh); usleep(120_000); touch(app, p)
                    let end = Date().addingTimeInterval(1.5)
                    var now = lastText()
                    while now.count == before.count && Date() < end { usleep(50_000); now = lastText() }
                    if sameText(now, before + ch) { return true }
                    log("capital \(ch): gave [\(now.suffix(2))] after [\(before.suffix(2))]")
                    if now.count > before.count, let del = keymap["id:delete"] { touch(app, del); usleep(300_000) }
                }
                return false
            }
            if onLetters() { if let n = keymap["numbers"] ?? keymap["id:more"] { touch(app, n); refreshKeys(app); continue } }
            else if let sy = keymap["symbols"] ?? keymap["more, symbols"], keymap["letters"] != nil, keymap["1"] != nil, keymap[ch] == nil, keymap["["] == nil {
                touch(app, sy); refreshKeys(app); continue
            } else if let l = keymap["letters"] ?? keymap["id:more"] { touch(app, l); refreshKeys(app); continue }
            break
        }
        log("keys: \(keymap.keys.sorted().joined(separator: " "))")
        return false
    }

    func testTypeTexts() throws {
        let job = try JSONDecoder().decode(Job.self, from: Data(contentsOf: URL(fileURLWithPath: "\(dir)/job.json")))
        loadAccents()
        continueAfterFailure = true
        let wait = Double(job.wait_ms ?? 150) / 1000
        var errors = 0
        let t0 = Date()
        for (i, t) in job.texts.enumerated() {
            if FileManager.default.fileExists(atPath: "\(dir)/done-\(i)") { continue }   // done before a restart of the test
            curIndex = String(i)
            try? FileManager.default.removeItem(atPath: "\(dir)/states-\(i).jsonl")
            try? FileManager.default.removeItem(atPath: "\(dir)/texts-\(i).jsonl")
            if let kd = job.keyboard_dir { try? FileManager.default.removeItem(atPath: kd); try? FileManager.default.createDirectory(atPath: kd, withIntermediateDirectories: true) }
            if job.reset_handshake == true {
                let token = "\(i)-\(Int(Date().timeIntervalSince1970))"
                try? token.write(toFile: "\(dir)/reset-req", atomically: true, encoding: .utf8)
                let end = Date().addingTimeInterval(120)
                while Date() < end, ((try? String(contentsOfFile: "\(dir)/reset-ack", encoding: .utf8)) ?? "") != token { usleep(100_000) }
            }
            try? FileManager.default.removeItem(atPath: "\(dir)/ack")
            let app = XCUIApplication()
            app.launchEnvironment = ["EVALS_DIR": dir, "TEXT_INDEX": String(i), "TEXT_ID": t.id, "INLINE": (job.inline ?? false) ? "1" : "0", "TRAITS": (job.traits_default ?? false) ? "default" : "plain"]
            app.launch()
            keymap = [:]
            barQuery = app.descendants(matching: .other).matching(NSPredicate(format: "label == %@", "Typing Predictions")).firstMatch
            let chars = Array(t.text.unicodeScalars).map { String($0) }
            var ok = waitAck("\(i):0", 20)
            if !ok { log("text \(i): no keyboard"); shot("fail-\(i)-start") }
            if ok {
                let cont = app.buttons["Continue"]
                if cont.waitForExistence(timeout: 0.3) { cont.tap(); log("text \(i): closed the keyboard intro sheet") }
                Thread.sleep(forTimeInterval: 1.0)   // the bar of an empty box needs a moment after the keyboard comes up
                for k in 0...chars.count {
                    // state with k characters typed: read the bar until it has been the same for wait_ms
                    let start = Date()
                    var last = readBar(app), lastChange = Date(), reads = 1
                    if k == 0 {   // a keyboard that has just started needs a while before it offers anything
                        while (last ?? []).isEmpty && Date().timeIntervalSince(start) < 6 { Thread.sleep(forTimeInterval: 0.3); last = readBar(app); reads += 1; lastChange = Date() }
                    }
                    while Date().timeIntervalSince(lastChange) < wait && Date().timeIntervalSince(start) < (k == 0 ? 8.0 : 1.0) {
                        let cur = readBar(app); reads += 1
                        if sig(cur) != sig(last) { last = cur; lastChange = Date() }
                    }
                    let ms = Int(lastChange.timeIntervalSince(start) * 1000)
                    if k < chars.count || true {
                        append("\(dir)/states-\(i).jsonl", jsonString(["i": String(i), "id": t.id, "n": k, "bar": last ?? [], "missing": last == nil, "ms": ms, "reads": reads, "grey": (lastRecord()["grey"] as? String) ?? ""]))
                    }
                    if i == 0, job.dump == true, k == 0 || k == 5 || k == 11 {
                        try? app.debugDescription.write(toFile: "\(dir)/tree-\(k).txt", atomically: true, encoding: .utf8)
                    }
                    if i == 0, let e = job.shot_every, k % e == 0 { shot("t0-n\(k)") }
                    if k == chars.count { break }
                    if (job.mode ?? "taps") == "text" { app.typeText(chars[k]) }
                    else if !tapChar(app, chars[k]) { ok = false; log("text \(i): cannot type char \(k) \(chars[k])"); shot("fail-\(i)-\(k)"); break }
                    if let d = job.delay_ms { Thread.sleep(forTimeInterval: Double(d) / 1000) }
                    if !waitAck("\(i):\(k + 1)", 4), lastText() == String(String.UnicodeScalarView(chars.prefix(k).flatMap { $0.unicodeScalars })) {
                        // the touch did not reach the key (nothing changed in the box): touch again, once
                        log("text \(i): touch of char \(k) \(chars[k]) again")
                        _ = tapChar(app, chars[k])
                    }
                    if !waitAck("\(i):\(k + 1)", 10) { ok = false; log("text \(i): no text change after char \(k) \(chars[k])"); shot("fail-\(i)-\(k)"); break }
                }
            }
            if !ok {
                errors += 1
                append("\(dir)/errors.jsonl", jsonString(["id": t.id, "error": "typing failed", "i": String(i)]))
            }
            app.terminate()
            try? "x".write(toFile: "\(dir)/done-\(i)", atomically: true, encoding: .utf8)
            if i % 5 == 4 { log("done \(i + 1)/\(job.texts.count), errors \(errors), seconds \(Int(Date().timeIntervalSince(t0)))") }
        }
        log("finished: \(job.texts.count) texts, errors \(errors), seconds \(Int(Date().timeIntervalSince(t0)))")
    }
}
