// overlord-vault-helper: the macOS prompts of a node's helper: a node's confirm of a command the central asks it to
// run, its native ask, and the vault's Touch ID state (overlord-mac-vault). The wrapper runs it, one subcommand per run;
// Rust's `unsafe` ban keeps LocalAuthentication and AppKit out of the daemon itself.
//
//   ask --title <text> --kind <password|code> --timeout <s> [--message <text>]
//                                                      a native prompt (--message its line under the title): exit 0
//                                                      the text on stdout; 1 cancelled; 2 timed out
//   biometry-state                                     exit 0 the enrolled fingers' domain state (base64) on stdout,
//                                                      which changes when a finger is added or removed; 4 Touch ID
//                                                      unavailable (none enrolled, lid closed, no sensor)
//   confirm --title <text> --timeout <s>               the full text from stdin in a dialog (scrollable, selectable,
//                                                      never cut), Approve or Deny; Approve, then Touch ID (or the Mac
//                                                      password): exit 0 approved; 1 denied or cancelled (stderr says
//                                                      which); 2 timed out; 4 unavailable
//
// What is typed in an ask and a confirm's text travel only on stdin and stdout; argv holds titles and messages only.
// Nothing here writes a secret to stderr.
//
// The wire subcommands a token may call are the wrapper's table (overlord-mac-helper); biometry-state is on no token's
// row: only overlord-mac-vault, which the wrapper runs for the vault token, calls it.

import AppKit
import Foundation
import LocalAuthentication

enum Exit {
    static let ok: Int32 = 0
    static let refused: Int32 = 1
    static let timedOut: Int32 = 2
    static let unavailable: Int32 = 4
    static let usage: Int32 = 64
}

func say(_ text: String) {
    FileHandle.standardError.write(Data((text + "\n").utf8))
}

func usage(_ why: String) -> Never {
    say("overlord-vault-helper: \(why)")
    say("usage: overlord-vault-helper ask --title <text> --kind <password|code> --timeout <s> [--message <text>]")
    say("       | confirm --title <text> --timeout <s> (the text on stdin) | biometry-state")
    exit(Exit.usage)
}

/// `--name value` pairs after the subcommand.
func options(_ arguments: ArraySlice<String>) -> [String: String] {
    var found: [String: String] = [:]
    var rest = arguments
    while let name = rest.popFirst() {
        guard name.hasPrefix("--"), let value = rest.popFirst() else { usage("unexpected argument \(name)") }
        found[String(name.dropFirst(2))] = value
    }
    return found
}

func required(_ options: [String: String], _ name: String) -> String {
    guard let value = options[name], !value.isEmpty else { usage("--\(name) is required") }
    return value
}

func seconds(_ options: [String: String]) -> Double {
    guard let value = Double(required(options, "timeout")), value > 0, value <= 600 else {
        usage("--timeout is a number of seconds, 1 to 600")
    }
    return value
}

func biometryState() -> Never {
    let context = LAContext()
    var error: NSError?
    guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error),
        let state = context.evaluatedPolicyDomainState
    else {
        say("unavailable: Touch ID has no enrolled finger or is not reachable (lid closed, no sensor)")
        exit(Exit.unavailable)
    }
    FileHandle.standardOutput.write(Data(state.base64EncodedString().utf8))
    exit(Exit.ok)
}

final class Outcome: @unchecked Sendable {
    private let lock = NSLock()
    private var code: Int32 = Exit.refused
    private var note = "denied"

    func set(_ code: Int32, _ note: String) {
        lock.lock()
        self.code = code
        self.note = note
        lock.unlock()
    }

    func get() -> (Int32, String) {
        lock.lock()
        defer { lock.unlock() }
        return (code, note)
    }
}

/// Ends the modal prompt when its time is up; `fired` tells the prompt it was the timer, not the user.
final class Deadline: NSObject {
    var fired = false

    @objc func fire(_ timer: Timer) {
        fired = true
        NSApplication.shared.abortModal()
    }
}

func ask(_ options: [String: String]) -> Never {
    let title = required(options, "title")
    let kind = required(options, "kind")
    guard kind == "password" || kind == "code" else { usage("--kind is password or code, not \(kind)") }
    let timeout = seconds(options)

    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let alert = NSAlert()
    alert.messageText = title
    alert.informativeText = options["message"] ?? (kind == "code"
        ? "Overlord uses it once to sign in."
        : "Overlord uses it for this request only.")
    alert.alertStyle = .informational
    alert.addButton(withTitle: "OK")
    alert.addButton(withTitle: "Cancel")
    let frame = NSRect(x: 0, y: 0, width: 280, height: 24)
    let field: NSTextField = kind == "code" ? NSTextField(frame: frame) : NSSecureTextField(frame: frame)
    alert.accessoryView = field
    alert.window.initialFirstResponder = field
    alert.window.level = .floating

    let deadline = Deadline()
    let timer = Timer(
        timeInterval: timeout, target: deadline, selector: #selector(Deadline.fire(_:)), userInfo: nil,
        repeats: false)
    RunLoop.main.add(timer, forMode: .modalPanel)
    RunLoop.main.add(timer, forMode: .default)
    app.activate(ignoringOtherApps: true)
    alert.window.makeKeyAndOrderFront(nil)
    let response = alert.runModal()
    timer.invalidate()
    if deadline.fired {
        say("timed out")
        exit(Exit.timedOut)
    }
    let text = field.stringValue
    guard response == .alertFirstButtonReturn, !text.isEmpty else {
        say("cancelled")
        exit(Exit.refused)
    }
    FileHandle.standardOutput.write(Data(text.utf8))
    exit(Exit.ok)
}

/// Touch ID or the Mac password for `reason`, within `timeout`: the exit code and what stderr says, as `confirm` has it.
func authenticate(_ context: LAContext, _ reason: String, _ timeout: Double) -> (Int32, String) {
    let outcome = Outcome()
    let done = DispatchSemaphore(value: 0)
    context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { approved, failure in
        if approved {
            outcome.set(Exit.ok, "approved")
        } else if let failure = failure as? LAError {
            switch failure.code {
            case .userCancel, .appCancel, .systemCancel:
                outcome.set(Exit.refused, "cancelled")
            case .biometryNotAvailable, .biometryNotEnrolled, .passcodeNotSet:
                outcome.set(Exit.unavailable, "unavailable")
            default:
                outcome.set(Exit.refused, "denied")
            }
        } else {
            outcome.set(Exit.refused, "denied")
        }
        done.signal()
    }
    if done.wait(timeout: .now() + timeout) == .timedOut {
        context.invalidate()
        return (Exit.timedOut, "timed out")
    }
    return outcome.get()
}

func confirm(_ options: [String: String]) -> Never {
    let title = required(options, "title")
    let timeout = seconds(options)
    let started = Date()
    guard let text = String(data: FileHandle.standardInput.readDataToEndOfFile(), encoding: .utf8), !text.isEmpty else {
        usage("confirm reads the text to show, UTF-8 and not empty, on stdin")
    }
    let context = LAContext()
    var error: NSError?
    guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
        say("unavailable")
        exit(Exit.unavailable)
    }

    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let alert = NSAlert()
    alert.messageText = title
    alert.informativeText = "Read it all, then approve with Touch ID or your Mac password."
    alert.alertStyle = .warning
    alert.addButton(withTitle: "Deny")
    alert.addButton(withTitle: "Approve")
    let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 560, height: 320))
    scroll.hasVerticalScroller = true
    scroll.hasHorizontalScroller = true
    scroll.borderType = .bezelBorder
    let view = NSTextView(frame: scroll.contentView.bounds)
    view.isEditable = false
    view.isSelectable = true
    view.isRichText = false
    view.font = NSFont.monospacedSystemFont(ofSize: NSFont.smallSystemFontSize, weight: .regular)
    view.isHorizontallyResizable = true
    view.textContainer?.widthTracksTextView = false
    view.textContainer?.containerSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    view.autoresizingMask = [.width]
    view.string = text
    scroll.documentView = view
    alert.accessoryView = scroll
    alert.window.level = .floating

    let deadline = Deadline()
    let timer = Timer(
        timeInterval: timeout, target: deadline, selector: #selector(Deadline.fire(_:)), userInfo: nil,
        repeats: false)
    RunLoop.main.add(timer, forMode: .modalPanel)
    RunLoop.main.add(timer, forMode: .default)
    app.activate(ignoringOtherApps: true)
    alert.window.makeKeyAndOrderFront(nil)
    let response = alert.runModal()
    timer.invalidate()
    if deadline.fired {
        say("timed out")
        exit(Exit.timedOut)
    }
    guard response == .alertSecondButtonReturn else {
        say(response == .alertFirstButtonReturn ? "denied" : "cancelled")
        exit(Exit.refused)
    }
    let left = timeout - Date().timeIntervalSince(started)
    guard left >= 1 else {
        say("timed out")
        exit(Exit.timedOut)
    }
    let (code, note) = authenticate(context, "approve the command Overlord asks this Mac to run", left)
    if code != Exit.ok {
        say(note)
    }
    exit(code)
}

let arguments = CommandLine.arguments.dropFirst()
guard let subcommand = arguments.first else { usage("no subcommand") }
let rest = options(arguments.dropFirst())
switch subcommand {
case "ask":
    ask(rest)
case "confirm":
    confirm(rest)
case "biometry-state":
    biometryState()
default:
    usage("unknown subcommand \(subcommand)")
}
