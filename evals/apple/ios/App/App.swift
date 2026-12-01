// A plain, empty UITextView. The UI test types into it through the software keyboard and reads the suggestion bar (the keyboard is a
// remote view in iOS 26: its views are not in this process). The app only writes down the text of the box after every change
// (texts-<i>.jsonl), and says so in `ack`, so that the test can check that the box holds exactly what was typed.
import UIKit

struct Cfg {
    static let dir = ProcessInfo.processInfo.environment["EVALS_DIR"] ?? "/tmp/evals-apple"
    static let waitMs = Double(ProcessInfo.processInfo.environment["WAIT_MS"] ?? "") ?? 150
    static let textIndex = ProcessInfo.processInfo.environment["TEXT_INDEX"] ?? "0"
    static let textId = ProcessInfo.processInfo.environment["TEXT_ID"] ?? ""
    static let dump = ProcessInfo.processInfo.environment["DUMP"] == "1"
    static let traitsDefault = ProcessInfo.processInfo.environment["TRAITS"] == "default"
    static let inline = ProcessInfo.processInfo.environment["INLINE"] == "1"
}

func append(_ path: String, _ s: String) {
    guard let d = (s + "\n").data(using: .utf8) else { return }
    if let h = FileHandle(forWritingAtPath: path) { h.seekToEndOfFile(); h.write(d); try? h.close() }
    else { try? d.write(to: URL(fileURLWithPath: path)) }
}
func jsonString(_ o: Any) -> String {
    let d = try! JSONSerialization.data(withJSONObject: o, options: [.withoutEscapingSlashes, .sortedKeys])
    return String(data: d, encoding: .utf8)!
}

@main
class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        let w = UIWindow(frame: UIScreen.main.bounds)
        w.rootViewController = VC()
        w.makeKeyAndVisible()
        window = w
        return true
    }
}

final class VC: UIViewController, UITextViewDelegate {
    let tv = UITextView()
    var last = -1

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        tv.frame = CGRect(x: 8, y: 60, width: view.bounds.width - 16, height: 160)
        tv.autoresizingMask = [.flexibleWidth]
        tv.font = .systemFont(ofSize: 18)
        tv.backgroundColor = UIColor(white: 0.12, alpha: 1)
        tv.textColor = .white
        tv.overrideUserInterfaceStyle = .dark
        tv.accessibilityIdentifier = "box"
        if !Cfg.traitsDefault {
            tv.autocapitalizationType = .none
            tv.smartQuotesType = .no
            tv.smartDashesType = .no
            tv.smartInsertDeleteType = .no
        }
        if #available(iOS 17.0, *) { tv.inlinePredictionType = Cfg.inline ? .yes : .no }
        tv.delegate = self
        view.addSubview(tv)
        NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { [weak self] _ in
            self?.note()
        }
    }
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        tv.becomeFirstResponder()
    }
    func textViewDidChange(_ textView: UITextView) { note() }
    var lastGrey = ""
    // What the box holds before the caret is what was typed; what follows the caret is the grey text of an inline prediction, when there is one.
    func note() {
        let t = tv.text ?? ""
        let ns = t as NSString
        let loc = min(tv.selectedRange.location, ns.length)
        let before = ns.substring(to: loc), after = ns.substring(from: loc)
        let n = before.unicodeScalars.count
        if n == last && after == lastGrey { return }
        last = n; lastGrey = after
        append("\(Cfg.dir)/texts-\(Cfg.textIndex).jsonl", jsonString(["i": Cfg.textIndex, "id": Cfg.textId, "n": n, "text": before, "grey": after]))
        try? "\(Cfg.textIndex):\(n)".write(toFile: "\(Cfg.dir)/ack", atomically: true, encoding: .utf8)
    }
}
