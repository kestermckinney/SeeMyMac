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
    private(set) var diagnosticsText = ""
    @ObservationIgnored private var statsVisible = false
    @ObservationIgnored private var statsAt = Date()
    @ObservationIgnored private var tracedVersion: UInt64 = 0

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
    /// The host connected to, for the display layout remembered for it.
    @ObservationIgnored private var host = ""

    // MARK: Displays

    /// A remote computer with more than one display. VNC (and RDP) send the whole desktop as
    /// one picture: a chosen display is cut out of it (`crop`). Apple High Performance streams
    /// one display at a time: the Mac is asked to stream the chosen one.
    enum Displays: Equatable {
        case none
        /// Monitors within the picture, in picture pixels, left to right.
        case within([CGRect])
        /// The Mac's displays (High Performance, showing the Mac's own screens).
        case streamed([MacDisplay])
    }

    /// One of the Mac's displays: its id, and its place in the desktop in pixels.
    struct MacDisplay: Equatable {
        let id: UInt32
        let rect: CGRect
    }

    private(set) var displays = Displays.none
    /// VNC and RDP: the monitor cut out of the picture; nil for the whole desktop.
    private(set) var chosenMonitor: Int?
    /// High Performance: the display streamed; 0 for all of them, or not known.
    private(set) var streamedDisplay: UInt32 = 0

    /// The area of the picture to show, in picture pixels; nil for all of it.
    var crop: CGRect? {
        guard case .within(let m) = displays, let i = chosenMonitor, m.indices.contains(i) else { return nil }
        return m[i]
    }

    /// The Display menu's choices, in order, each with its size in pixels.
    var displayTitles: [String] {
        let sizes: [(Int, Int)] = switch displays {
        case .none: []
        case .within(let m): m.map { (Int($0.width), Int($0.height)) }
        case .streamed(let d): d.map { (Int($0.rect.width), Int($0.rect.height)) }
        }
        return sizes.enumerated().map { "Display \($0.offset + 1) · \($0.element.0)×\($0.element.1)" }
    }

    /// The chosen entry of `displayTitles`; -1 for all displays.
    var displayChoice: Int {
        switch displays {
        case .none: -1
        case .within: chosenMonitor ?? -1
        case .streamed(let d): d.firstIndex { $0.id == streamedDisplay } ?? -1
        }
    }

    /// Show one display (an index into `displayTitles`), or all of them (-1).
    func chooseDisplay(_ i: Int) {
        switch displays {
        case .none: break
        case .within(let m):
            chosenMonitor = m.indices.contains(i) ? i : nil
            Log.screen.info("Showing \(i < 0 ? "every display" : "display \(i + 1)", privacy: .public) of the picture")
        case .streamed(let d):
            let id = d.indices.contains(i) ? d[i].id : 0
            smm_session_show_display(raw, id)
            // Now, rather than when the next picture says so.
            streamedDisplay = id
            Log.screen.info("Asked the Mac to stream \(id == 0 ? "every display" : "display \(id)", privacy: .public)")
        }
    }

    /// Look again at the remote computer's displays (they change when one is plugged in, or
    /// when High Performance moves to a display of its own).
    private func refreshDisplays() {
        guard let raw else { return }
        var showing: UInt32 = 0
        let count = Int(smm_session_displays(raw, nil, 0, nil))
        var found = Displays.none
        if count > 1, !onOwnDisplay {
            var list = [SmmDisplay](repeating: SmmDisplay(), count: count)
            let n = Int(smm_session_displays(raw, &list, UInt32(count), &showing))
            found = .streamed(list.prefix(n).map { MacDisplay(id: $0.id, rect: Self.rect($0)) })
        } else if count == 0 {
            let monitors = Int(smm_session_monitors(raw, nil, 0))
            if monitors > 1 {
                var list = [SmmRect](repeating: SmmRect(), count: monitors)
                let n = Int(smm_session_monitors(raw, &list, UInt32(monitors)))
                found = .within(list.prefix(n).map { CGRect(x: Int($0.x), y: Int($0.y), width: Int($0.width), height: Int($0.height)) })
            } else if let remembered = DisplayLayout.monitors(for: host, in: size) {
                // A Mac's own VNC server reports no monitors: use the layout a High
                // Performance session to it reported, when it tiles exactly this picture.
                found = .within(remembered)
            }
        }
        if found != displays {
            if case .within(let m) = found, let i = chosenMonitor, m.indices.contains(i) {
                // Same choice still there.
            } else {
                chosenMonitor = nil
            }
            displays = found
            Log.screen.info("Displays: \(String(describing: found), privacy: .public)")
        }
        if case .streamed = found, showing != streamedDisplay { streamedDisplay = showing }
    }

    /// High Performance, before it moves to a display of its own: remember the Mac's
    /// displays, for VNC sessions to it.
    private func rememberLayout() {
        guard isHighPerformance, let raw else { return }
        let count = Int(smm_session_displays(raw, nil, 0, nil))
        guard count > 1 else { return }
        var list = [SmmDisplay](repeating: SmmDisplay(), count: count)
        let n = Int(smm_session_displays(raw, &list, UInt32(count), nil))
        DisplayLayout.remember(list.prefix(n).map(Self.rect), for: host)
    }

    private static func rect(_ d: SmmDisplay) -> CGRect {
        CGRect(x: Int(d.x), y: Int(d.y), width: Int(d.width), height: Int(d.height))
    }
    @ObservationIgnored private var buttons: UInt8 = 0

    isolated deinit {
        disconnect()
    }

    func connect(host: String, port: Int, username: String, password: String, kind: Connection.Kind, mirrorDisplay: Bool = true) {
        disconnect()
        clipSynced = nil
        onOwnDisplay = false
        self.host = host
        displays = .none
        chosenMonitor = nil
        streamedDisplay = 0
        isHighPerformance = kind == .highPerformance
        pendingDisplay = isHighPerformance && !mirrorDisplay ? Self.ownDisplaySize() : nil
        phase = .connecting("Starting…")
        size = .zero
        lastPointer = nil
        renderer?.reset()
        ScreenRenderer.prepare()
        statsAt = Date()
        stats = SmmStats()
        diagnosticsText = ""
        tracedVersion = 0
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
        displays = .none
        chosenMonitor = nil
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

    func setStatsVisible(_ visible: Bool) {
        statsVisible = visible
        if visible, let raw { refreshStats(from: raw) }
    }

    private func refreshStats(from raw: OpaquePointer) {
        stats = smm_session_stats(raw)
        if let text = smm_session_diagnostics_text(raw) {
            diagnosticsText = String(cString: text)
            smm_string_free(text)
        }
    }

    private func tick() {
        guard let raw else { return }
        let elapsed = Date().timeIntervalSince(statsAt)
        if elapsed >= 1 {
            statsAt = Date()
            let draws = renderer?.takeDraws() ?? 0
            if ScreenRenderer.traceFrames {
                smm_session_trace_frame(raw, 0, true, UInt64(draws))
            }
            if statsVisible { refreshStats(from: raw) }
            refreshDisplays()
        }
        poll()
        if let renderer {
            let now = renderer.update(from: raw)
            if ScreenRenderer.traceFrames, renderer.submittedVersion != tracedVersion {
                tracedVersion = renderer.submittedVersion
                smm_session_trace_frame(raw, tracedVersion, false, 0)
            }
            if now != size {
                size = now
                refreshDisplays()
            }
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
                // High Performance knows the Mac's layout by now (its first picture came with it).
                rememberLayout()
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

/// The display layouts High Performance sessions reported, by host, for VNC sessions to the
/// same Macs: a Mac's own VNC server sends its displays as one picture without saying where
/// each one is. Kept in UserDefaults.
enum DisplayLayout {
    private static let key = "displayLayouts"

    static func remember(_ displays: [CGRect], for host: String) {
        var all = UserDefaults.standard.dictionary(forKey: key) as? [String: [[Int]]] ?? [:]
        let entry = displays.map { [Int($0.minX), Int($0.minY), Int($0.width), Int($0.height)] }
        guard all[host.lowercased()] != entry else { return }
        all[host.lowercased()] = entry
        UserDefaults.standard.set(all, forKey: key)
        Log.screen.info("Remembered \(displays.count) displays for \(host, privacy: .private)")
    }

    /// The remembered displays of `host`, left to right, when they tile a picture of `size`
    /// exactly (as the desktop app checks); nil otherwise.
    static func monitors(for host: String, in size: CGSize) -> [CGRect]? {
        guard size.width > 0,
              let entry = (UserDefaults.standard.dictionary(forKey: key) as? [String: [[Int]]])?[host.lowercased()],
              entry.count > 1, entry.allSatisfy({ $0.count == 4 }) else { return nil }
        let rects = entry.map { CGRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) }
        let whole = CGRect(origin: .zero, size: size)
        guard rects.allSatisfy({ !$0.isEmpty && whole.contains($0) }),
              rects.map(\.maxX).max() == size.width, rects.map(\.maxY).max() == size.height else { return nil }
        return rects.sorted { ($0.minX, $0.minY) < ($1.minX, $1.minY) }
    }
}
