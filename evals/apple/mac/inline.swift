// Inline predictions (grey text) in an NSTextView: opens a window with a text view that asks for them, and stays for a while so that
// a picture can be taken. Usage: inline [seconds]
import AppKit

UserDefaults.standard.set(true, forKey: "NSAutomaticInlinePredictionEnabled")
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let w = NSWindow(contentRect: NSRect(x: 100, y: 400, width: 700, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
let tv = NSTextView(frame: NSRect(x: 0, y: 0, width: 700, height: 200))
tv.font = NSFont.systemFont(ofSize: 24)
tv.isRichText = false
tv.isAutomaticTextCompletionEnabled = true
if #available(macOS 14.0, *) { tv.inlinePredictionType = .yes }
w.contentView = tv
w.title = "inline"
w.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
w.makeFirstResponder(tv)
if #available(macOS 14.0, *) { print("inlinePredictionType = \(tv.inlinePredictionType.rawValue)") }
print("isAutomaticTextCompletionEnabled = \(tv.isAutomaticTextCompletionEnabled)")
let secs = Double(CommandLine.arguments.dropFirst().first ?? "40") ?? 40
DispatchQueue.main.asyncAfter(deadline: .now() + secs) { print("text: \(tv.string)"); exit(0) }
app.run()
