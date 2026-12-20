import CoreGraphics
import Observation
import QuartzCore
import SeeMyMacCore

/// One VNC connection, driven from the display link: each tick drains the core's
/// events and, when the picture changed, copies it into `image`.
@MainActor @Observable
final class RemoteSession {
    enum Phase: Equatable {
        case connecting(String)
        case connected(name: String)
        case disconnected(reason: String?, loginRejected: Bool)
    }

    private(set) var phase: Phase = .connecting("Starting…")
    private(set) var image: CGImage?
    /// The Mac's clipboard, as it last sent it.
    private(set) var remoteClipboard: String?

    @ObservationIgnored private var raw: OpaquePointer?
    @ObservationIgnored private var link: CADisplayLink?
    @ObservationIgnored private var version: UInt64 = 0
    @ObservationIgnored private var buttons: UInt8 = 0

    isolated deinit {
        disconnect()
    }

    var size: CGSize { image.map { CGSize(width: $0.width, height: $0.height) } ?? .zero }

    func connect(host: String, port: Int, username: String, password: String) {
        disconnect()
        phase = .connecting("Starting…")
        version = 0
        raw = smm_vnc_connect(host, UInt16(clamping: port), username, password)
        let link = CADisplayLink(target: DisplayLinkTarget { [weak self] in self?.tick() }, selector: #selector(DisplayLinkTarget.fire))
        link.add(to: .main, forMode: .common)
        self.link = link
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

    func setRemoteClipboard(_ text: String) {
        smm_session_set_clipboard(raw, text)
    }

    private func pointer(_ p: CGPoint, buttons: UInt8) {
        let s = size
        guard s.width > 0 else { return }
        let x = UInt16(clamping: Int(min(max(p.x, 0), s.width - 1)))
        let y = UInt16(clamping: Int(min(max(p.y, 0), s.height - 1)))
        smm_session_pointer(raw, x, y, buttons)
    }

    // MARK: Polling

    private func tick() {
        guard let raw else { return }
        var ev = SmmEvent()
        while smm_session_poll_event(raw, &ev) {
            let text = ev.text.map { String(cString: $0) }
            smm_string_free(ev.text)
            switch ev.kind {
            case Int32(SMM_EVENT_STAGE): phase = .connecting(text ?? "")
            case Int32(SMM_EVENT_CONNECTED): phase = .connected(name: text ?? "")
            case Int32(SMM_EVENT_DISCONNECTED), Int32(SMM_EVENT_SESSION_ENDED):
                phase = .disconnected(reason: text, loginRejected: ev.login_rejected)
                link?.invalidate()
                link = nil
            case Int32(SMM_EVENT_CLIPBOARD): remoteClipboard = text
            default: break
            }
        }
        let info = smm_session_frame_info(raw)
        guard info.version != version, info.width > 0, info.height > 0 else { return }
        let len = Int(info.width) * Int(info.height) * 4
        var data = Data(count: len)
        var copied = SmmFrameInfo()
        let ok = data.withUnsafeMutableBytes { smm_session_copy_frame(raw, $0.baseAddress, len, &copied) }
        guard ok, let provider = CGDataProvider(data: data as CFData) else { return }
        version = copied.version
        // BGRA in memory = 32-bit little-endian ARGB; the alpha is always opaque.
        image = CGImage(width: Int(copied.width), height: Int(copied.height), bitsPerComponent: 8, bitsPerPixel: 32,
                        bytesPerRow: Int(copied.width) * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                        bitmapInfo: CGBitmapInfo(rawValue: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.noneSkipFirst.rawValue),
                        provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
}

/// CADisplayLink holds its target strongly; this keeps it from holding the session.
private final class DisplayLinkTarget: NSObject {
    let action: () -> Void
    init(_ action: @escaping () -> Void) { self.action = action }
    @objc func fire() { action() }
}
