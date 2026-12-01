// What macOS suggests for the word being typed: NSSpellChecker, called with the text before the caret (nothing after it).
// swiftc -O main.swift -o maccheck && ./maccheck --texts texts.jsonl --out-dir out --langs en,es [--limit N] | --probe
import AppKit
import Foundation

let args = CommandLine.arguments
func arg(_ name: String) -> String? {
    guard let i = args.firstIndex(of: name), i + 1 < args.count else { return nil }
    return args[i + 1]
}
func json(_ o: Any) -> String {
    let d = try! JSONSerialization.data(withJSONObject: o, options: [.withoutEscapingSlashes, .sortedKeys])
    return String(data: d, encoding: .utf8)!
}
func sh(_ cmd: String) -> String {
    let p = Process(); p.executableURL = URL(fileURLWithPath: "/bin/sh"); p.arguments = ["-c", cmd]
    let o = Pipe(); p.standardOutput = o; p.standardError = o
    try? p.run(); let d = o.fileHandleForReading.readDataToEndOfFile(); p.waitUntilExit()
    return String(data: d, encoding: .utf8) ?? ""
}

_ = NSApplication.shared
let sc = NSSpellChecker.shared
sc.automaticallyIdentifiesLanguages = false
let tag = NSSpellChecker.uniqueSpellDocumentTag()
let avail = sc.availableLanguages

let preferred: [String: [String]] = [
    "en": ["en_US", "en"], "es": ["es_ES", "es"], "de": ["de_DE", "de"], "fr": ["fr_FR", "fr"],
    "pt": ["pt_BR", "pt_PT", "pt"], "it": ["it_IT", "it"], "el": ["el_GR", "el"], "pl": ["pl_PL", "pl"], "tr": ["tr_TR", "tr"],
]
func resolve(_ l: String) -> String? {
    for c in preferred[l] ?? [l] where avail.contains(c) { return c }
    return avail.first { $0 == l || $0.hasPrefix(l + "_") || $0.hasPrefix(l + "-") }
}

// The text view's own range for the partial word is not used: the trailing run of letters, digits and apostrophes is.
func isWordChar(_ c: Unicode.Scalar) -> Bool {
    CharacterSet.letters.contains(c) || CharacterSet.nonBaseCharacters.contains(c) || CharacterSet.decimalDigits.contains(c) || c == "'"
}
func partialStart(_ s: [Unicode.Scalar]) -> Int {
    var i = s.count
    while i > 0 && isWordChar(s[i - 1]) { i -= 1 }
    return i
}

func completions(_ prefix: String, _ lang: String) -> [String] {
    let u = Array(prefix.unicodeScalars)
    let st = partialStart(u)
    let loc = String(String.UnicodeScalarView(u[0..<st])).utf16.count
    let len = prefix.utf16.count - loc
    return sc.completions(forPartialWordRange: NSRange(location: loc, length: len), in: prefix, language: lang, inSpellDocumentWithTag: tag) ?? []
}

typealias CT = NSTextCheckingResult.CheckingType
// What a text view asks for when it fills the candidate list (corrections, replacements and reference look-ups); 'all' is every system type.
let referenceType = CT(rawValue: 1 << 14)   // NSTextCheckingTypeReference (AppKit), not named in Swift
let textViewTypes: CT = [.correction, .replacement, referenceType]
let allTypes: CT = [.spelling, .grammar, .correction, .replacement, referenceType, .orthography, .quote, .dash, .link, .address, .date, .phoneNumber, .transitInformation]

func candidates(_ prefix: String, _ lang: String, types: CT) -> [NSTextCheckingResult] {
    var out: [NSTextCheckingResult] = []
    var done = false
    let n = (prefix as NSString).length
    let opts: [NSSpellChecker.OptionKey: Any] = [.orthography: NSOrthography.defaultOrthography(forLanguage: lang)]
    _ = sc.requestCandidates(forSelectedRange: NSRange(location: n, length: 0), in: prefix, types: types.rawValue, options: opts, inSpellDocumentWithTag: tag) { _, r in
        out = r; done = true
    }
    let end = Date().addingTimeInterval(5)
    while !done && Date() < end { RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.001)) }
    return out
}

func describe(_ r: NSTextCheckingResult) -> [String: Any] {
    var d: [String: Any] = ["type": r.resultType.rawValue, "range": [r.range.location, r.range.length]]
    if let s = r.replacementString { d["replacement"] = s }
    if let a = r.value(forKey: "alternativeStrings") as? [String] { d["alternatives"] = a }
    return d
}

// The strings a candidate result would leave in the box in place of the partial word (or the next word).
func candidateStrings(_ rs: [NSTextCheckingResult]) -> [String] {
    var out: [String] = []
    for r in rs {
        // the strings end in the space that the system puts in after the word (auto_space); emoji and the like are not words
        if var s = r.replacementString, !s.isEmpty {
            while s.hasSuffix(" ") { s.removeLast() }
            if s.unicodeScalars.contains(where: { CharacterSet.letters.contains($0) || CharacterSet.decimalDigits.contains($0) }) { out.append(s) }
        }
    }
    var seen = Set<String>()
    return out.filter { seen.insert($0).inserted }
}

if args.contains("--probe") {
    print("availableLanguages: \(avail)")
    print("userPreferredLanguages: \(sc.userPreferredLanguages)")
    print("sw_vers: \(sh("sw_vers | tr '\\n' ' '"))")
    let samples: [String: [String]] = [
        "en": ["I would lik", "I would like ", "Please let me know if you have any ques", "I would like to", "The ", "I"],
        "es": ["Me gustar", "Me gusta ", "El gato est"], "de": ["Ich möcht", "Ich möchte ", "Das ist ein gu"],
        "fr": ["Je voudr", "Je voudrais ", "C'est une bel"], "pt": ["Eu gost", "Eu gosto "], "it": ["Vorr", "Vorrei "],
        "el": ["Θα ήθελ", "Θα ήθελα "], "pl": ["Chcia", "Chciałbym "], "tr": ["Merha", "Merhaba "],
    ]
    for l in ["en", "es", "de", "fr", "pt", "it", "el", "pl", "tr"] {
        print("== \(l): resolves to \(resolve(l) ?? "NOT AVAILABLE")")
        guard let lang = resolve(l) else { continue }
        for p in samples[l] ?? [] {
            print("-- \"\(p)\"")
            print("   completions: \(completions(p, lang))")
            print("   completions again: \(completions(p, lang))")
            for (name, t) in [("textview", textViewTypes), ("all", allTypes), ("correction", [.correction] as CT), ("replacement", [.replacement] as CT)] {
                let rs = candidates(p, lang, types: t)
                print("   candidates[\(name)] \(rs.count): \(rs.map { json(describe($0)) }.joined(separator: " | "))")
            }
        }
    }
    exit(0)
}

// ---- the run
guard let textsPath = arg("--texts"), let outDir = arg("--out-dir") else { print("usage: --texts F --out-dir D --langs en,es [--limit N] [--set S] [--shard I/N]"); exit(2) }
let wantLangs = (arg("--langs") ?? "en").split(separator: ",").map(String.init)
let limit = Int(arg("--limit") ?? "") ?? Int.max
let wantSet = arg("--set")
var shard = (0, 1)
if let s = arg("--shard") { let p = s.split(separator: "/").compactMap { Int($0) }; if p.count == 2 { shard = (p[0], p[1]) } }
try? FileManager.default.createDirectory(atPath: outDir, withIntermediateDirectories: true)

var texts: [[String: String]] = []
for line in (try! String(contentsOfFile: textsPath, encoding: .utf8)).split(separator: "\n") {
    if let o = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: String] { texts.append(o) }
}
let version = sh("sw_vers -productVersion").trimmingCharacters(in: .whitespacesAndNewlines) + " (" + sh("sw_vers -buildVersion").trimmingCharacters(in: .whitespacesAndNewlines) + ")"
let date = ISO8601DateFormatter().string(from: Date())
var skipped: [String] = []

var fc = Data(), fk = Data()   // completions, candidates
func add(_ d: inout Data, _ o: Any) { d.append(Data((json(o) + "\n").utf8)) }
func header(_ system: String, auto: Bool = false, _ api: String, _ langs: [String: String]) -> [String: Any] {
    ["system": system, "version": "macOS " + version, "device": "GitHub-hosted macOS runner, \(sh("uname -m").trimmingCharacters(in: .whitespacesAndNewlines))",
     "os": "macOS " + version, "date": date, "auto_space": auto, "wait_ms": 0,
     "settings": ["api": api, "languages": langs, "text_before_caret_only": true, "partial_word": "trailing run of letters, digits and apostrophes", "spell_document_tag": "fresh, one for the run"],
     "notes": "Direct NSSpellChecker calls, no window, nothing learnt (a fresh tag, no user dictionary entries)."]
}

let langMap = Dictionary(uniqueKeysWithValues: wantLangs.compactMap { l in resolve(l).map { (l, $0) } })
for l in wantLangs where langMap[l] == nil { skipped.append(l) }
var bodyC = Data(), bodyK = Data()
// a first call into a language may load its data: warm up, then record
for l in langMap.values { _ = sc.setLanguage(l); for p in ["The qu", "Th", "The "] { _ = completions(p, l); _ = candidates(p, l, types: textViewTypes) } }
var states = 0, total = 0
let t0 = Date()
for (i, t) in texts.enumerated() {
    guard let l = t["lang"], let lang = langMap[l], let text = t["text"], let id = t["id"] else { continue }
    if let s = wantSet, t["set"] != s { continue }
    if i % shard.1 != shard.0 { continue }
    total += 1
    if total > limit { break }
    _ = sc.setLanguage(lang)
    let u = Array(text.unicodeScalars)
    for n in 0..<u.count {
        let prefix = String(String.UnicodeScalarView(u[0..<n]))
        let typed = String(String.UnicodeScalarView(u[partialStart(Array(prefix.unicodeScalars))..<n]))
        let c = Array(completions(prefix, lang).filter { $0 != typed }.prefix(3))
        add(&bodyC, ["id": id, "n": n, "s": c])
        add(&bodyK, ["id": id, "n": n, "s": Array(candidateStrings(candidates(prefix, lang, types: textViewTypes)).filter { $0 != typed }.prefix(3))])
        states += 1
    }
}
let tag2 = (arg("--tag") ?? "mac")
var hc = Data(), hk = Data()
add(&hc, header("macos-completions", "NSSpellChecker.completions(forPartialWordRange:in:language:inSpellDocumentWithTag:), first 3", langMap))
add(&hk, header("macos-candidates", auto: true, "NSSpellChecker.requestCandidates(forSelectedRange:in:types:options:inSpellDocumentWithTag:completionHandler:), types correction|replacement|reference, option orthography; first 3 replacement strings (their trailing space dropped; copies of the typed word and non-words left out)", langMap))
try! (hc + bodyC).write(to: URL(fileURLWithPath: "\(outDir)/completions-\(tag2).jsonl"))
try! (hk + bodyK).write(to: URL(fileURLWithPath: "\(outDir)/candidates-\(tag2).jsonl"))
print("texts \(total), states \(states), seconds \(Int(Date().timeIntervalSince(t0))), languages \(langMap), not available: \(skipped)")
