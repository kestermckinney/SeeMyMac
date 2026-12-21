import SeeMyMacCore
import UIKit

/// Turns hardware keyboard presses into key presses on the Mac. The remote screen and the
/// on-screen keyboard's input view both pass their presses here.
///
/// Modifiers follow the keyboard's own state, as the desktop app does: Shift, Control,
/// Option and Command go to the Mac as the matching keys. Keys typed with Command are
/// released at once, like the desktop app on macOS, so none can be left stuck down.
@MainActor
final class HardwareKeys {
    private let session: RemoteSession
    /// Keysym sent for each key still held, so its release matches its press.
    private var held: [UIKeyboardHIDUsage: UInt32] = [:]
    /// Which modifiers the Mac has down.
    private var mods: Set<RemoteSession.Modifier> = []

    init(session: RemoteSession) {
        self.session = session
    }

    private static let modifierKeys: [UIKeyboardHIDUsage: RemoteSession.Modifier] = [
        .keyboardLeftShift: .shift, .keyboardRightShift: .shift,
        .keyboardLeftControl: .control, .keyboardRightControl: .control,
        .keyboardLeftAlt: .option, .keyboardRightAlt: .option,
        .keyboardLeftGUI: .command, .keyboardRightGUI: .command,
    ]

    /// Keys sent by name rather than by the character they type.
    private static let namedKeys: [UIKeyboardHIDUsage: String] = [
        .keyboardReturnOrEnter: "enter", .keypadEnter: "enter", .keyboardEscape: "escape",
        .keyboardDeleteOrBackspace: "backspace", .keyboardTab: "tab", .keyboardSpacebar: "space",
        .keyboardDeleteForward: "delete", .keyboardInsert: "insert", .keyboardHome: "home", .keyboardEnd: "end",
        .keyboardPageUp: "pageup", .keyboardPageDown: "pagedown",
        .keyboardLeftArrow: "left", .keyboardRightArrow: "right", .keyboardUpArrow: "up", .keyboardDownArrow: "down",
        .keyboardF1: "f1", .keyboardF2: "f2", .keyboardF3: "f3", .keyboardF4: "f4", .keyboardF5: "f5", .keyboardF6: "f6",
        .keyboardF7: "f7", .keyboardF8: "f8", .keyboardF9: "f9", .keyboardF10: "f10", .keyboardF11: "f11", .keyboardF12: "f12",
    ]

    /// Handles the presses it can; returns the rest for the caller to pass on.
    func began(_ presses: Set<UIPress>) -> Set<UIPress> {
        var rest = Set<UIPress>()
        for press in presses {
            guard let key = press.key else { rest.insert(press); continue }
            if let m = Self.modifierKeys[key.keyCode] {
                sync(key.modifierFlags, also: m)
                continue
            }
            // Caps Lock already shows in the characters typed.
            if key.keyCode == .keyboardCapsLock { continue }
            guard let sym = keysym(for: key) else { rest.insert(press); continue }
            sync(key.modifierFlags)
            if key.modifierFlags.contains(.command) || !session.latched.isEmpty {
                session.tap(sym)
            } else {
                if let old = held[key.keyCode] { session.keyUp(old) }
                held[key.keyCode] = sym
                session.keyDown(sym)
            }
        }
        return rest
    }

    func ended(_ presses: Set<UIPress>) -> Set<UIPress> {
        var rest = Set<UIPress>()
        for press in presses {
            guard let key = press.key else { rest.insert(press); continue }
            if Self.modifierKeys[key.keyCode] != nil {
                sync(key.modifierFlags)
            } else if let sym = held.removeValue(forKey: key.keyCode) {
                session.keyUp(sym)
            } else if key.keyCode != .keyboardCapsLock, keysym(for: key) == nil {
                rest.insert(press)
            }
        }
        return rest
    }

    /// Let go of everything: the view lost the keyboard or the presses were cancelled.
    func releaseAll() {
        for sym in held.values { session.keyUp(sym) }
        held.removeAll()
        sync([])
    }

    private func keysym(for key: UIKey) -> UInt32? {
        if let name = Self.namedKeys[key.keyCode] {
            return smm_keysym(name)
        }
        // With Control, Option or Command, send the plain key and let the Mac apply the
        // modifiers (Option-e is a dead key there, Control-c is not a control character).
        let f = key.modifierFlags
        let text = f.contains(.control) || f.contains(.alternate) || f.contains(.command)
            ? key.charactersIgnoringModifiers : key.characters
        guard text.count == 1 else { return nil }
        let sym = smm_keysym(text)
        return sym == 0 ? nil : sym
    }

    /// Bring the Mac's modifiers in line with the keyboard's.
    private func sync(_ flags: UIKeyModifierFlags, also extra: RemoteSession.Modifier? = nil) {
        var want = Set<RemoteSession.Modifier>()
        if flags.contains(.shift) { want.insert(.shift) }
        if flags.contains(.control) { want.insert(.control) }
        if flags.contains(.alternate) { want.insert(.option) }
        if flags.contains(.command) { want.insert(.command) }
        if let extra { want.insert(extra) }
        for m in RemoteSession.Modifier.allCases where want.contains(m) != mods.contains(m) {
            if want.contains(m) { session.keyDown(m.rawValue) } else { session.keyUp(m.rawValue) }
        }
        mods = want
    }
}

/// An invisible view that brings up the on-screen keyboard, with the modifier bar above it,
/// and types what it gets. Hardware key presses that reach it go to `hardware`.
final class KeyInputView: UIView, UIKeyInput {
    private let session: RemoteSession
    private let hardware: HardwareKeys
    private lazy var bar = ModifierBar(session: session)

    init(session: RemoteSession, hardware: HardwareKeys) {
        self.session = session
        self.hardware = hardware
        super.init(frame: .zero)
    }
    required init?(coder: NSCoder) { fatalError() }

    override var canBecomeFirstResponder: Bool { true }
    override var inputAccessoryView: UIView? { bar }
    // As ScreenScrollView: leave Command shortcuts for the Mac.
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool { false }

    override func resignFirstResponder() -> Bool {
        hardware.releaseAll()
        return super.resignFirstResponder()
    }

    var hasText: Bool { true }
    func insertText(_ text: String) { session.type(text) }
    func deleteBackward() { session.key(named: "backspace") }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let rest = hardware.began(presses)
        if !rest.isEmpty { super.pressesBegan(rest, with: event) }
    }
    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let rest = hardware.ended(presses)
        if !rest.isEmpty { super.pressesEnded(rest, with: event) }
    }
    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        hardware.releaseAll()
        super.pressesCancelled(presses, with: event)
    }

    var autocorrectionType: UITextAutocorrectionType = .no
    var autocapitalizationType: UITextAutocapitalizationType = .none
    var spellCheckingType: UITextSpellCheckingType = .no
    var smartQuotesType: UITextSmartQuotesType = .no
    var smartDashesType: UITextSmartDashesType = .no
    var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
    var keyboardType: UIKeyboardType = .asciiCapable
}

/// The bar above the on-screen keyboard: modifiers and the keys an iPhone keyboard lacks.
/// Tap a modifier to hold it for the next key or click; tap it again to let it go.
final class ModifierBar: UIInputView {
    private let session: RemoteSession
    private var modifierButtons: [(RemoteSession.Modifier, UIButton)] = []

    private static let modifiers: [(String, RemoteSession.Modifier, String)] = [
        ("⌃", .control, "Control"), ("⌥", .option, "Option"), ("⇧", .shift, "Shift"), ("⌘", .command, "Command"),
    ]
    private static let keys: [(String, String, String)] = [
        ("esc", "escape", "Escape"), ("tab", "tab", "Tab"),
        ("←", "left", "Left arrow"), ("↑", "up", "Up arrow"), ("↓", "down", "Down arrow"), ("→", "right", "Right arrow"),
        ("⌦", "delete", "Forward delete"), ("home", "home", "Home"), ("end", "end", "End"),
        ("pgup", "pageup", "Page up"), ("pgdn", "pagedown", "Page down"),
    ] + (1...12).map { ("F\($0)", "f\($0)", "F\($0)") }

    init(session: RemoteSession) {
        self.session = session
        super.init(frame: CGRect(x: 0, y: 0, width: 0, height: 48), inputViewStyle: .keyboard)
        autoresizingMask = .flexibleWidth

        let stack = UIStackView()
        stack.axis = .horizontal
        stack.spacing = 6
        stack.translatesAutoresizingMaskIntoConstraints = false

        for (title, m, label) in Self.modifiers {
            let b = button(title, label: label) { [weak self] in self?.session.toggleLatch(m) }
            modifierButtons.append((m, b))
            stack.addArrangedSubview(b)
        }
        let gap = UIView()
        gap.widthAnchor.constraint(equalToConstant: 6).isActive = true
        stack.addArrangedSubview(gap)
        for (title, name, label) in Self.keys {
            stack.addArrangedSubview(button(title, label: label) { [weak self] in self?.session.key(named: name) })
        }

        let scroll = UIScrollView()
        scroll.showsHorizontalScrollIndicator = false
        scroll.translatesAutoresizingMaskIntoConstraints = false
        scroll.addSubview(stack)
        addSubview(scroll)
        NSLayoutConstraint.activate([
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.topAnchor.constraint(equalTo: topAnchor),
            scroll.bottomAnchor.constraint(equalTo: bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor, constant: 8),
            stack.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor, constant: -8),
            stack.centerYAnchor.constraint(equalTo: scroll.frameLayoutGuide.centerYAnchor),
            stack.heightAnchor.constraint(equalToConstant: 36),
        ])

        session.latchChanged = { [weak self] in self?.refresh() }
        refresh()
    }

    required init?(coder: NSCoder) { fatalError() }

    private func button(_ title: String, label: String, action: @escaping () -> Void) -> UIButton {
        var config = Self.style(latched: false)
        config.title = title
        config.contentInsets = NSDirectionalEdgeInsets(top: 4, leading: 10, bottom: 4, trailing: 10)
        let b = UIButton(configuration: config, primaryAction: UIAction { _ in
            UIDevice.current.playInputClick()
            action()
        })
        b.accessibilityLabel = label
        b.widthAnchor.constraint(greaterThanOrEqualToConstant: 40).isActive = true
        return b
    }

    /// Solid, like keyboard keys, so the bar reads over the black screen behind it.
    private static func style(latched: Bool) -> UIButton.Configuration {
        var config = UIButton.Configuration.filled()
        if !latched {
            config.baseBackgroundColor = .secondarySystemBackground
            config.baseForegroundColor = .label
        }
        return config
    }

    private func refresh() {
        for (m, b) in modifierButtons {
            let on = session.latched.contains(m)
            var config = Self.style(latched: on)
            config.title = b.configuration?.title
            config.contentInsets = b.configuration?.contentInsets ?? .zero
            b.configuration = config
            b.accessibilityTraits = on ? [.button, .selected] : .button
        }
    }
}

extension ModifierBar: UIInputViewAudioFeedback {
    var enableInputClicksWhenVisible: Bool { true }
}
