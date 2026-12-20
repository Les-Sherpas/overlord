// overlord-vault-helper: the macOS half of a node's vault grants (docs/specs/2026-12-06-privileged-access.md,
// section 3) and of its own confirm of a command the central asks it to run. The node daemon runs it, one subcommand
// per run; Rust's `unsafe` ban keeps LocalAuthentication, the Keychain and AppKit out of the daemon itself.
//
//   check                                              exit 0 Touch ID available, 4 not
//   approve --reason <text> --timeout <s> --item <it>  Touch ID (or the Mac password), then the item on stdout:
//                                                      exit 0 secret on stdout; 3 approved, no item; 1 denied or
//                                                      cancelled (stderr says which); 2 timed out; 4 unavailable
//   ask --title <text> (--kind <password|code> | --field <kind>:<label>...) --timeout <s> [--message <text>]
//                                                      ONE window with every field (1 to 4 --field, in order; kind
//                                                      password, key or code; --kind is one field labelled after it)
//                                                      under the title and --message (the reason): exit 0 the values
//                                                      on stdout, one a line in the fields' order (none holds a line
//                                                      break); 1 cancelled; 2 timed out
//   biometry-state                                     exit 0 the enrolled fingers' domain state (base64) on stdout,
//                                                      which changes when a finger is added or removed; 4 Touch ID
//                                                      unavailable (none enrolled, lid closed, no sensor)
//   forget-item --item <it>                            the keychain item deleted (absent is fine): exit 0
//   store --item <it>                                  the item created or replaced from stdin: exit 0
//   confirm --title <text> --timeout <s>               the full text from stdin in a dialog (scrollable, selectable,
//                                                      never cut), Approve or Deny; Approve, then Touch ID (or the Mac
//                                                      password): exit 0 approved; 1 denied or cancelled (stderr says
//                                                      which); 2 timed out; 4 unavailable
//
// Items are login-keychain generic passwords, service `io.spare-cycles.overlord.vault`, account `1password` or
// `bitwarden`. Secrets and a confirm's text travel only on stdin and stdout; argv holds titles, reasons and item names
// only. Nothing here writes a secret to stderr.
//
// The wire subcommands a token may call are the wrapper's table (overlord-mac-helper); biometry-state and forget-item
// are on no token's row: only overlord-mac-vault, which the wrapper runs for the vault token, calls them.

import AppKit
import Foundation
import LocalAuthentication
import Security

let keychainService = "io.spare-cycles.overlord.vault"
let items: Set<String> = ["1password", "bitwarden"]

enum Exit {
    static let ok: Int32 = 0
    static let refused: Int32 = 1
    static let timedOut: Int32 = 2
    static let noItem: Int32 = 3
    static let unavailable: Int32 = 4
    static let failed: Int32 = 5
    static let usage: Int32 = 64
}

func say(_ text: String) {
    FileHandle.standardError.write(Data((text + "\n").utf8))
}

func usage(_ why: String) -> Never {
    say("overlord-vault-helper: \(why)")
    say("usage: overlord-vault-helper check | approve --reason <text> --timeout <s> --item <1password|bitwarden>")
    say("       | ask --title <text> (--kind <password|code> | --field <password|key|code>:<label>...) --timeout <s>")
    say("       | store --item <1password|bitwarden>")
    say("       | confirm --title <text> --timeout <s> (the text on stdin) | biometry-state")
    say("       | forget-item --item <1password|bitwarden>")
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

func itemName(_ options: [String: String]) -> String {
    let value = required(options, "item")
    guard items.contains(value) else { usage("--item is 1password or bitwarden, not \(value)") }
    return value
}

func seconds(_ options: [String: String]) -> Double {
    guard let value = Double(required(options, "timeout")), value > 0, value <= 600 else {
        usage("--timeout is a number of seconds, 1 to 600")
    }
    return value
}

func itemQuery(_ item: String) -> [String: Any] {
    [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: keychainService,
        kSecAttrAccount as String: item,
    ]
}

func readItem(_ item: String) -> Data? {
    var query = itemQuery(item)
    query[kSecReturnData as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    var result: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    guard status == errSecSuccess, let data = result as? Data, !data.isEmpty else { return nil }
    return data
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

func forgetItem(_ options: [String: String]) -> Never {
    let item = itemName(options)
    let status = SecItemDelete(itemQuery(item) as CFDictionary)
    guard status == errSecSuccess || status == errSecItemNotFound else {
        say("the keychain refused to delete the item: \(status)")
        exit(Exit.failed)
    }
    exit(Exit.ok)
}

func check() -> Never {
    let context = LAContext()
    var error: NSError?
    exit(context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) ? Exit.ok : Exit.unavailable)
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

func approve(_ options: [String: String]) -> Never {
    let reason = required(options, "reason")
    let timeout = seconds(options)
    let item = itemName(options)
    let context = LAContext()
    var error: NSError?
    guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
        say("unavailable")
        exit(Exit.unavailable)
    }
    let (code, note) = authenticate(context, reason, timeout)
    guard code == Exit.ok else {
        say(note)
        exit(code)
    }
    guard let secret = readItem(item) else {
        exit(Exit.noItem)
    }
    FileHandle.standardOutput.write(secret)
    exit(Exit.ok)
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
        : "Overlord keeps it in your login keychain and reads it only after Touch ID.")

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

/// Touch ID or the Mac password for `reason`, within `timeout`: the exit code and what stderr says, as `approve` has it.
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

    let app = accessoryApp()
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

func store(_ options: [String: String]) -> Never {
    let item = itemName(options)
    let secret = FileHandle.standardInput.readDataToEndOfFile()
    guard !secret.isEmpty else {
        say("nothing on stdin to store")
        exit(Exit.failed)
    }
    SecItemDelete(itemQuery(item) as CFDictionary)
    var attributes = itemQuery(item)
    attributes[kSecAttrLabel as String] = "Overlord vault: \(item)"
    attributes[kSecValueData as String] = secret
    let status = SecItemAdd(attributes as CFDictionary, nil)
    guard status == errSecSuccess else {
        say("the keychain refused the item: \(status)")
        exit(Exit.failed)
    }
    exit(Exit.ok)
}

let arguments = CommandLine.arguments.dropFirst()
guard let subcommand = arguments.first else { usage("no subcommand") }
let rest = options(arguments.dropFirst())
switch subcommand {
case "check":
    check()
case "approve":
    approve(rest)
case "ask":
    ask(rest, fields: repeated("field", arguments.dropFirst()))
case "store":
    store(rest)
case "confirm":
    confirm(rest)
case "biometry-state":
    biometryState()
case "forget-item":
    forgetItem(rest)
default:
    usage("unknown subcommand \(subcommand)")
}
