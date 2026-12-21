// overlord-vault-helper: the macOS prompts of a node's helper: a node's confirm of a command the central asks it to
// run, its native ask, and the vault's Touch ID state (overlord-mac-vault). The wrapper runs it, one subcommand per run;
// Rust's `unsafe` ban keeps LocalAuthentication and AppKit out of the daemon itself.
//
//   ask --title <text> (--kind <password|code> | --field <kind>:<label>...) --timeout <s> [--message <text>]
//                                                      ONE window with every field (1 to 4 --field, in order; kind
//                                                      password, key or code; --kind is one field labelled after it)
//                                                      under the title and --message (the reason): exit 0 the values
//                                                      on stdout, one a line in the fields' order (none holds a line
//                                                      break); 1 cancelled; 2 timed out
//   biometry-state                                     exit 0 the enrolled fingers' domain state (base64) on stdout,
//                                                      which changes when a finger is added or removed; 4 Touch ID
//                                                      unavailable (none enrolled, lid closed, no sensor)
//   confirm --title <text> --timeout <s>               the full text from stdin in a dialog (scrollable, selectable,
//                                                      never cut), Approve or Deny; Approve, then Touch ID (or the Mac
//                                                      password): exit 0 approved; 1 denied or cancelled (stderr says
//                                                      which); 2 timed out; 4 unavailable
//   approve-create --title <text> --timeout <s>        confirm's dialog for a vault item's creation (the text from
//                                                      stdin), Approve, then a fresh Touch ID evaluation (biometrics
//                                                      only, no Mac password): exit 0 approved; 1 denied or cancelled
//                                                      (stderr says which); 2 timed out (dialog and Touch ID together
//                                                      past --timeout); 4 unavailable (no sensor, lid closed, no
//                                                      enrolled finger: checked before the dialog is drawn)
//
// What is typed in an ask and a confirm's or approve-create's text travel only on stdin and stdout; argv holds titles
// and messages only.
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
    say("usage: overlord-vault-helper ask --title <text> (--kind <password|code> | --field <password|key|code>:<label>...)")
    say("       --timeout <s> [--message <text>]")
    say("       | confirm --title <text> --timeout <s> (the text on stdin)")
    say("       | approve-create --title <text> --timeout <s> (the text on stdin) | biometry-state")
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

/// The application, as an accessory (no Dock icon) that still has a main menu. An app without one gets no Cmd+V,
/// Cmd+C, Cmd+X, Cmd+A or Cmd+Z: AppKit turns those keys into paste:, copy:, cut:, selectAll: and undo: only through
/// the main menu's items (NSApplication.sendEvent offers a key equivalent to the key window, whose text fields do not
/// claim these, then to mainMenu), so a prompt's fields ignored them. The menu bar is never shown for an accessory app;
/// the menu only carries the key equivalents. No Quit item: terminating would exit 0 with nothing on stdout.
func accessoryApp() -> NSApplication {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    let edit = NSMenu(title: "Edit")
    edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
    let redo = edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "z")
    redo.keyEquivalentModifierMask = [.command, .shift]
    edit.addItem(.separator())
    edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
    edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
    edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
    edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
    let main = NSMenu()
    main.addItem(NSMenuItem())  // the application menu's slot, left empty
    let editItem = NSMenuItem()
    editItem.submenu = edit
    main.addItem(editItem)
    app.mainMenu = main
    return app
}

/// Brings `window` in front of every app and makes it key: the helper runs from launchd, so it is never the active app.
func bringToFront(_ app: NSApplication, _ window: NSWindow) {
    window.level = .floating
    window.center()
    app.activate(ignoringOtherApps: true)
    window.makeKeyAndOrderFront(nil)
    window.orderFrontRegardless()
}

/// One field of an `ask` window. password: hidden, taken as typed; key: hidden, spaces and line breaks around it
/// dropped (a pasted Secret Key); code: shown, spaces and line breaks around it dropped.
struct AskField {
    static let kinds = ["password", "key", "code"]
    let kind: String
    let label: String

    /// `<kind>:<label>`, as `--field` takes it.
    init(_ spec: String) {
        guard let colon = spec.firstIndex(of: ":") else { usage("--field is <kind>:<label>, not \(spec)") }
        self.init(kind: String(spec[..<colon]), label: String(spec[spec.index(after: colon)...]))
    }

    init(kind: String, label: String) {
        guard AskField.kinds.contains(kind) else { usage("a field's kind is password, key or code, not \(kind)") }
        guard !label.isEmpty else { usage("a field's label is empty") }
        self.kind = kind
        self.label = label
    }

    func input() -> NSTextField {
        let field = kind == "code" ? NSTextField() : NSSecureTextField()
        field.placeholderString = label
        field.usesSingleLineMode = true
        field.translatesAutoresizingMaskIntoConstraints = false
        field.widthAnchor.constraint(equalToConstant: 300).isActive = true
        field.setAccessibilityLabel(label)
        return field
    }

    /// The value to hand out, or why it cannot be.
    func value(_ typed: String) -> Result<String, AskProblem> {
        let text = kind == "password" ? typed : typed.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return .failure(AskProblem("Fill in \(label).")) }
        if text.contains(where: \.isNewline) {
            return .failure(AskProblem("\(label) holds a line break: paste it again without one."))
        }
        return .success(text)
    }
}

struct AskProblem: Error {
    let text: String
    init(_ text: String) { self.text = text }
}

/// The one window of an `ask`: every field at once, Return submits, Esc or Cancel cancels, and a countdown to the
/// timeout. Its fields are emptied when it closes, whatever the outcome. No close button: Cancel is the one way out, so
/// no delegate (an NSWindowDelegate conformance would make this class main-actor isolated, which the nonisolated `ask`
/// could not construct).
final class AskWindow: NSObject {
    enum Outcome { case submitted([String]), cancelled, timedOut }

    let fields: [AskField]
    let window: NSWindow
    let inputs: [NSTextField]
    let problem = NSTextField(wrappingLabelWithString: "")
    let countdown = NSTextField(labelWithString: "")
    let deadline: Date
    var outcome = Outcome.cancelled

    init(title: String, message: String, fields: [AskField], timeout: Double) {
        self.fields = fields
        deadline = Date().addingTimeInterval(timeout)
        inputs = fields.map { $0.input() }
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 460, height: 200), styleMask: [.titled],
            backing: .buffered, defer: false)
        super.init()
        window.title = "Overlord"
        window.isReleasedWhenClosed = false

        let heading = NSTextField(wrappingLabelWithString: title)
        heading.font = NSFont.boldSystemFont(ofSize: NSFont.systemFontSize + 1)
        let reason = NSTextField(wrappingLabelWithString: message)
        reason.textColor = .secondaryLabelColor
        reason.isSelectable = true
        let grid = NSGridView(views: zip(fields, inputs).map { field, input in
            let label = NSTextField(labelWithString: field.label + ":")
            label.alignment = .right
            return [label, input]
        })
        grid.column(at: 0).xPlacement = .trailing
        grid.rowAlignment = .firstBaseline
        grid.rowSpacing = 10
        grid.columnSpacing = 8
        problem.textColor = .systemRed
        problem.isHidden = true
        countdown.textColor = .secondaryLabelColor
        countdown.font = NSFont.monospacedDigitSystemFont(ofSize: NSFont.smallSystemFontSize, weight: .regular)

        let cancel = NSButton(title: "Cancel", target: self, action: #selector(cancel(_:)))
        cancel.keyEquivalent = "\u{1b}"
        let submit = NSButton(title: "Continue", target: self, action: #selector(submit(_:)))
        submit.keyEquivalent = "\r"
        let spacer = NSView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let buttons = NSStackView(views: [countdown, spacer, cancel, submit])
        buttons.orientation = .horizontal

        let stack = NSStackView(views: [heading, reason, grid, problem, buttons])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20)
        stack.setCustomSpacing(20, after: grid)
        for view in [heading, reason, buttons] {
            view.translatesAutoresizingMaskIntoConstraints = false
            view.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -40).isActive = true
        }
        heading.preferredMaxLayoutWidth = 420
        reason.preferredMaxLayoutWidth = 420
        problem.preferredMaxLayoutWidth = 420
        let content = NSView()
        content.addSubview(stack)
        stack.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            stack.topAnchor.constraint(equalTo: content.topAnchor),
            stack.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            stack.widthAnchor.constraint(equalToConstant: 460),
        ])
        window.contentView = content
        window.setContentSize(content.fittingSize)
        window.autorecalculatesKeyViewLoop = true
        window.initialFirstResponder = inputs.first
        tick()
    }

    /// Shows the window until the person answers or the time is up.
    func run(_ app: NSApplication) -> Outcome {
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in self?.tick() }
        RunLoop.main.add(timer, forMode: .modalPanel)
        bringToFront(app, window)
        if let first = inputs.first { window.makeFirstResponder(first) }
        app.runModal(for: window)
        timer.invalidate()
        for input in inputs { input.stringValue = "" }
        window.orderOut(nil)
        return outcome
    }

    func tick() {
        let left = Int(deadline.timeIntervalSinceNow.rounded(.up))
        guard left > 0 else {
            outcome = .timedOut
            NSApplication.shared.abortModal()
            return
        }
        countdown.stringValue = String(format: "Closes in %d:%02d", left / 60, left % 60)
    }

    @objc func submit(_ sender: Any?) {
        var values: [String] = []
        for (field, input) in zip(fields, inputs) {
            switch field.value(input.stringValue) {
            case .success(let value):
                values.append(value)
            case .failure(let why):
                problem.stringValue = why.text
                problem.isHidden = false
                window.setContentSize(window.contentView?.fittingSize ?? window.frame.size)
                window.makeFirstResponder(input)
                NSSound.beep()
                return
            }
        }
        outcome = .submitted(values)
        NSApplication.shared.stopModal()
    }

    @objc func cancel(_ sender: Any?) {
        outcome = .cancelled
        NSApplication.shared.stopModal()
    }
}

/// `--field` values in order: `ask` takes it repeated, which `options` keeps only the last of.
func repeated(_ name: String, _ arguments: ArraySlice<String>) -> [String] {
    var found: [String] = []
    var rest = arguments
    while let flag = rest.popFirst(), let value = rest.popFirst() {
        if flag == "--\(name)" { found.append(value) }
    }
    return found
}

func ask(_ options: [String: String], fields specs: [String]) -> Never {
    let title = required(options, "title")
    let timeout = seconds(options)
    let fields: [AskField]
    if specs.isEmpty {
        let kind = required(options, "kind")
        fields = [AskField(kind: kind, label: kind == "code" ? "Code" : kind == "key" ? "Secret Key" : "Password")]
    } else {
        guard options["kind"] == nil else { usage("ask takes --kind or --field, not both") }
        guard specs.count <= 4 else { usage("ask takes at most 4 --field") }
        fields = specs.map(AskField.init)
    }
    let message = options["message"] ?? (fields.allSatisfy { $0.kind == "code" }
        ? "Overlord uses it once to sign in."
        : "Overlord uses it for this request only.")

    let app = accessoryApp()
    switch AskWindow(title: title, message: message, fields: fields, timeout: timeout).run(app) {
    case .timedOut:
        say("timed out")
        exit(Exit.timedOut)
    case .cancelled:
        say("cancelled")
        exit(Exit.refused)
    case .submitted(let values):
        FileHandle.standardOutput.write(Data(values.joined(separator: "\n").utf8))
        exit(Exit.ok)
    }
}

/// `policy` (Touch ID or the Mac password, or Touch ID alone) for `reason`, within `timeout`: the exit code and what
/// stderr says, as `confirm` and `approve-create` have it.
func authenticate(_ context: LAContext, _ policy: LAPolicy, _ reason: String, _ timeout: Double) -> (Int32, String) {
    let outcome = Outcome()
    let done = DispatchSemaphore(value: 0)
    context.evaluatePolicy(policy, localizedReason: reason) { approved, failure in
        if approved {
            outcome.set(Exit.ok, "approved")
        } else if let failure = failure as? LAError {
            switch failure.code {
            case .userCancel, .appCancel, .systemCancel, .userFallback:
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

/// The text to show, from stdin: UTF-8 and not empty, or a usage error naming `subcommand`.
func shownText(_ subcommand: String) -> String {
    guard let text = String(data: FileHandle.standardInput.readDataToEndOfFile(), encoding: .utf8), !text.isEmpty else {
        usage("\(subcommand) reads the text to show, UTF-8 and not empty, on stdin")
    }
    return text
}

/// The approval dialog of `confirm` and `approve-create`: `title`, `informative` under it, the full `text` (scrollable,
/// selectable, never cut), Deny or Approve, within `timeout`. Returns on Approve; exits 1 (denied or cancelled) or 2
/// (timed out) otherwise.
func approvalDialog(title: String, informative: String, text: String, timeout: Double) {
    let app = accessoryApp()
    let alert = NSAlert()
    alert.messageText = title
    alert.informativeText = informative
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

    let deadline = Deadline()
    let timer = Timer(
        timeInterval: timeout, target: deadline, selector: #selector(Deadline.fire(_:)), userInfo: nil,
        repeats: false)
    RunLoop.main.add(timer, forMode: .modalPanel)
    RunLoop.main.add(timer, forMode: .default)
    bringToFront(app, alert.window)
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
}

/// What is left of `timeout` since `started`, or exit 2 when under a second is.
func remaining(_ timeout: Double, since started: Date) -> Double {
    let left = timeout - Date().timeIntervalSince(started)
    guard left >= 1 else {
        say("timed out")
        exit(Exit.timedOut)
    }
    return left
}

/// Exits with `code`, `note` on stderr unless approved.
func finish(_ code: Int32, _ note: String) -> Never {
    if code != Exit.ok {
        say(note)
    }
    exit(code)
}

func confirm(_ options: [String: String]) -> Never {
    let title = required(options, "title")
    let timeout = seconds(options)
    let started = Date()
    let text = shownText("confirm")
    let context = LAContext()
    var error: NSError?
    guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
        say("unavailable")
        exit(Exit.unavailable)
    }
    approvalDialog(
        title: title, informative: "Read it all, then approve with Touch ID or your Mac password.", text: text,
        timeout: timeout)
    let left = remaining(timeout, since: started)
    let (code, note) = authenticate(
        context, .deviceOwnerAuthentication, "approve the command Overlord asks this Mac to run", left)
    finish(code, note)
}

/// A vault item's creation: Touch ID must be reachable before the dialog is drawn, and an Approve is followed by a
/// fresh evaluation (a new LAContext, so no earlier unlock is reused) of Touch ID alone, without the Mac password.
func approveCreate(_ options: [String: String]) -> Never {
    let title = required(options, "title")
    let timeout = seconds(options)
    let started = Date()
    let text = shownText("approve-create")
    var error: NSError?
    guard LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {
        say("unavailable: Touch ID has no enrolled finger or is not reachable (lid closed, no sensor)")
        exit(Exit.unavailable)
    }
    approvalDialog(title: title, informative: "Read it all, then approve with Touch ID.", text: text, timeout: timeout)
    let left = remaining(timeout, since: started)
    let context = LAContext()
    // No "Enter Password" button on the Touch ID sheet: biometrics only.
    context.localizedFallbackTitle = ""
    let (code, note) = authenticate(
        context, .deviceOwnerAuthenticationWithBiometrics, "create this item in your password manager", left)
    finish(code, note)
}

let arguments = CommandLine.arguments.dropFirst()
guard let subcommand = arguments.first else { usage("no subcommand") }
let rest = options(arguments.dropFirst())
switch subcommand {
case "ask":
    ask(rest, fields: repeated("field", arguments.dropFirst()))
case "confirm":
    confirm(rest)
case "approve-create":
    approveCreate(rest)
case "biometry-state":
    biometryState()
default:
    usage("unknown subcommand \(subcommand)")
}
