import CoreGraphics
import Observation
import QuartzCore
import SeeMyMacCore
import UIKit

/// One connection (VNC, High Performance or RDP), driven from the display link: each tick
/// drains the core's events and hands the picture's changed areas to the screen's renderer.
/// Owned by SessionManager, so it lives on while its screen isn't showing.
@MainActor @Observable
final class RemoteSession {
    enum Phase: Equatable {
        case connecting(String)
        case connected(name: String)
        case disconnected(reason: String?, loginRejected: Bool)
    }

    private(set) var phase: Phase = .connecting("Starting…")
    /// The Mac's screen size in pixels; zero before the first picture.
    private(set) var size = CGSize.zero
    /// How the picture is keeping up, refreshed once a second (for the stats overlay).
    private(set) var stats = SmmStats()
    /// Pictures the screen actually drew per second over the last second.
    private(set) var shownPerSecond = 0.0
    @ObservationIgnored private var statsAt = Date()

    /// The view drawing the picture, while the session's screen is showing; it is fed on
    /// each tick. Without one (back at the list) the display link only drains events, so it
    /// runs slowly.
    @ObservationIgnored weak var renderer: ScreenRenderer? {
        didSet { if renderer != nil { setLinkRate(drawing: true) } }
    }
    @ObservationIgnored private var linkDrawing = true
    /// Keep the iPhone's clipboard text and the Mac's in step (the connection's setting).
    @ObservationIgnored var shareClipboard = true
    /// The clipboard text both sides last agreed on, so a change is sent once and the
    /// Mac's own text is not sent back to it.
    @ObservationIgnored private var clipSynced: String?
    /// The iPhone clipboard's change count when it was last looked at or written. Shared
    /// by all sessions: a change is news to whichever one is open.
    @ObservationIgnored private static var clipSeen = -1

    @ObservationIgnored private var raw: OpaquePointer?
    /// The virtual display (in pixels) to move to once connected; nil to stay on the
    /// Mac's own screen.
    @ObservationIgnored private var pendingDisplay: (width: UInt32, height: UInt32)?
    /// The session is on a virtual display of its own.
    private(set) var onOwnDisplay = false
    /// An Apple High Performance session (which can move to a display of its own).
    @ObservationIgnored private var isHighPerformance = false
    @ObservationIgnored private var link: CADisplayLink?
    @ObservationIgnored private var buttons: UInt8 = 0

    isolated deinit {
        disconnect()
    }

    func connect(host: String, port: Int, username: String, password: String, kind: Connection.Kind, mirrorDisplay: Bool = true) {
        disconnect()
        clipSynced = nil
        onOwnDisplay = false
        isHighPerformance = kind == .highPerformance
        pendingDisplay = isHighPerformance && !mirrorDisplay ? Self.ownDisplaySize() : nil
        phase = .connecting("Starting…")
        size = .zero
        lastPointer = nil
        renderer?.reset()
        let port = UInt16(clamping: port)
        switch kind {
        case .highPerformance: raw = smm_hp_connect(host, port, username, password)
        case .screenSharing: raw = smm_vnc_connect(host, port, username, password)
        case .rdp:
            // A desktop of its own, the same shape as High Performance's.
            let size = Self.ownDisplaySize()
            raw = smm_rdp_connect(host, port, username, password, size.width, size.height, true, shareClipboard)
        }
        let link = CADisplayLink(target: DisplayLinkTarget { [weak self] in self?.tick() }, selector: #selector(DisplayLinkTarget.fire))
        link.add(to: .main, forMode: .common)
        self.link = link
        setLinkRate(drawing: renderer != nil, force: true)
    }

    /// Drawing: as often as the screen refreshes (120 Hz with ProMotion; Info.plist's
    /// CADisableMinimumFrameDurationOnPhone lifts iPhone's 60 Hz cap), so a new picture
    /// waits at most one refresh. Not drawing: a few times a second, for events.
    private func setLinkRate(drawing: Bool, force: Bool = false) {
        guard let link, force || drawing != linkDrawing else { return }
        linkDrawing = drawing
        link.preferredFrameRateRange = drawing
            ? CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
            : CAFrameRateRange(minimum: 4, maximum: 10, preferred: 10)
    }

    var isDisconnected: Bool {
        if case .disconnected = phase { return true }
        return false
    }

    /// High Performance, still showing the Mac's own screen.
    var canUseOwnDisplay: Bool {
        if case .connected = phase { return isHighPerformance && !onOwnDisplay }
        return false
    }

    /// Move a High Performance session onto a display of its own, sized for this iPhone.
    /// The Mac blanks its own screens and mutes its speakers until the session ends.
    func useOwnDisplay() {
        guard let raw, isHighPerformance, !onOwnDisplay else { return }
        let size = pendingDisplay ?? Self.ownDisplaySize()
        pendingDisplay = nil
        Log.screen.info("Moving to a \(size.width)x\(size.height) display of its own")
        smm_session_use_virtual_display(raw, size.width, size.height)
        onOwnDisplay = true
    }

    /// Landscape, at half this iPhone's pixel resolution: the Mac draws at 1x, so a Mac
    /// pixel is two of the phone's, which keeps its text readable (2868x1320 → 1434x660).
    private static func ownDisplaySize() -> (width: UInt32, height: UInt32) {
        let native = UIScreen.main.nativeBounds.size
        let even = { (v: CGFloat) in UInt32(max(320, (v / 2).rounded()) / 2) * 2 }
        return (even(max(native.width, native.height)), even(min(native.width, native.height)))
    }

    func disconnect() {
        releaseKeys()
        link?.invalidate()
        link = nil
        if let raw { smm_session_free(raw) }
        raw = nil
        buttons = 0
    }

    // MARK: Input (remote pixel coordinates)

    func move(to p: CGPoint) {
        pointer(p, buttons: buttons)
    }

    func press(_ button: UInt8, at p: CGPoint) {
        buttons |= button
        pointer(p, buttons: buttons)
    }

    func release(_ button: UInt8, at p: CGPoint) {
        buttons &= ~button
        pointer(p, buttons: buttons)
    }

    /// A click, with any latched modifiers held for it (Command-click, say).
    func click(_ button: UInt8, at p: CGPoint) {
        withLatched {
            press(button, at: p)
            release(button, at: p)
        }
    }

    /// One wheel notch: `up` scrolls the content up (wheel away from the user).
    func scroll(up: Bool, at p: CGPoint) {
        let b = up ? Button.wheelUp : Button.wheelDown
        press(b, at: p)
        release(b, at: p)
    }

    enum Button {
        static let left: UInt8 = 1
        static let middle: UInt8 = 2
        static let right: UInt8 = 4
        static let wheelUp: UInt8 = 8
        static let wheelDown: UInt8 = 16
    }

    // MARK: Keys

    /// The Mac's modifier keys as X11 keysyms (the left-hand ones, as the desktop app sends).
    enum Modifier: UInt32, CaseIterable {
        case shift = 0xffe1, control = 0xffe3, option = 0xffe9, command = 0xffeb
    }

    /// Modifiers from the modifier bar, held for the next key or click and then let go.
    @ObservationIgnored private(set) var latched: [Modifier] = []
    /// Called when `latched` changes, for the modifier bar to redraw.
    @ObservationIgnored var latchChanged: (() -> Void)?
    /// Keys and modifiers down on the Mac, so a disconnect or lost focus can let them go.
    @ObservationIgnored private var down: Set<UInt32> = []

    func toggleLatch(_ m: Modifier) {
        if let i = latched.firstIndex(of: m) { latched.remove(at: i) } else { latched.append(m) }
        latchChanged?()
    }

    /// Type text as key presses.
    func type(_ text: String) {
        for ch in text {
            tap(smm_keysym(String(ch)))
        }
    }

    /// Press and release a named key ("escape", "left", "f5"…; see smm_keysym).
    func key(named name: String) {
        tap(smm_keysym(name))
    }

    /// Press and release a keysym, with any latched modifiers.
    func tap(_ sym: UInt32) {
        guard sym != 0 else { return }
        withLatched {
            keyDown(sym)
            keyUp(sym)
        }
    }

    func keyDown(_ sym: UInt32) {
        down.insert(sym)
        smm_session_key(raw, sym, true)
    }

    func keyUp(_ sym: UInt32) {
        down.remove(sym)
        smm_session_key(raw, sym, false)
    }

    /// Let go of every key still down on the Mac.
    func releaseKeys() {
        for sym in down { smm_session_key(raw, sym, false) }
        down.removeAll()
    }

    private func withLatched(_ body: () -> Void) {
        let mods = latched.map(\.rawValue).filter { !down.contains($0) }
        for m in mods { smm_session_key(raw, m, true) }
        body()
        for m in mods.reversed() { smm_session_key(raw, m, false) }
        if !latched.isEmpty {
            latched.removeAll()
            latchChanged?()
        }
    }

    // MARK: Clipboard

    /// Send the iPhone's clipboard text to the Mac if it changed since it was last looked
    /// at. Reading another app's text makes iOS ask "Allow Paste", so this runs only when a
    /// session connects and when the app comes back to the front, not on a timer; and it
    /// reads only when iOS says the clipboard changed, which needs no permission.
    func sendClipboardIfChanged() {
        guard shareClipboard, case .connected = phase else { return }
        let board = UIPasteboard.general
        guard board.changeCount != Self.clipSeen else { return }
        Self.clipSeen = board.changeCount
        guard board.hasStrings, let text = board.string, !text.isEmpty, text != clipSynced else { return }
        // Macs expect Unix line endings.
        smm_session_set_clipboard(raw, text.replacingOccurrences(of: "\r\n", with: "\n"))
        clipSynced = text
        Log.screen.info("Sent the clipboard to the Mac (\(text.count) characters)")
    }

    /// The Mac's clipboard changed: put its text on the iPhone's.
    private func receivedClipboard(_ text: String) {
        guard shareClipboard, text != clipSynced else { return }
        clipSynced = text
        UIPasteboard.general.string = text
        Self.clipSeen = UIPasteboard.general.changeCount
        Log.screen.info("Took the Mac's clipboard (\(text.count) characters)")
    }

    /// Where the pointer was last sent, in remote pixels (the middle of the screen before then).
    var pointerAt: CGPoint {
        lastPointer ?? CGPoint(x: size.width / 2, y: size.height / 2)
    }
    @ObservationIgnored private var lastPointer: CGPoint?

    private func pointer(_ p: CGPoint, buttons: UInt8) {
        let s = size
        guard s.width > 0 else { return }
        let x = UInt16(clamping: Int(min(max(p.x, 0), s.width - 1)))
        let y = UInt16(clamping: Int(min(max(p.y, 0), s.height - 1)))
        lastPointer = CGPoint(x: Int(x), y: Int(y))
        smm_session_pointer(raw, x, y, buttons)
    }

    // MARK: Polling

    private func tick() {
        guard let raw else { return }
        let elapsed = Date().timeIntervalSince(statsAt)
        if elapsed >= 1 {
            statsAt = Date()
            stats = smm_session_stats(raw)
            shownPerSecond = Double(renderer?.takeDraws() ?? 0) / elapsed
        }
        poll()
        if let renderer {
            let now = renderer.update(from: raw)
            if now != size { size = now }
        } else {
            setLinkRate(drawing: false)
        }
    }

    /// Take the session's events: progress, the end of the connection, clipboard text.
    /// The display link does this on each tick; in the background, where it doesn't run,
    /// SessionManager does.
    func poll() {
        guard let raw else { return }
        var ev = SmmEvent()
        while smm_session_poll_event(raw, &ev) {
            let text = ev.text.map { String(cString: $0) }
            smm_string_free(ev.text)
            switch ev.kind {
            case Int32(SMM_EVENT_STAGE): phase = .connecting(text ?? "")
            case Int32(SMM_EVENT_CONNECTED):
                Log.screen.info("Connected: \(ev.width)x\(ev.height)")
                phase = .connected(name: text ?? "")
                sendClipboardIfChanged()
                // HP starts on the Mac's own screen; move to this iPhone's display once.
                if pendingDisplay != nil { useOwnDisplay() }
            case Int32(SMM_EVENT_DISCONNECTED), Int32(SMM_EVENT_SESSION_ENDED):
                Log.screen.info("Disconnected: \(text ?? "closed", privacy: .public)")
                phase = .disconnected(reason: text, loginRejected: ev.login_rejected)
                link?.invalidate()
                link = nil
            case Int32(SMM_EVENT_CLIPBOARD): if let text { receivedClipboard(text) }
            default: break
            }
        }
    }
}

/// CADisplayLink holds its target strongly; this keeps it from holding the session.
private final class DisplayLinkTarget: NSObject {
    let action: () -> Void
    init(_ action: @escaping () -> Void) { self.action = action }
    @objc func fire() { action() }
}
