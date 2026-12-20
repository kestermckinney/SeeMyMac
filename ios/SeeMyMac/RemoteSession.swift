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

    func click(_ button: UInt8, at p: CGPoint) {
        press(button, at: p)
        release(button, at: p)
    }

    /// One wheel notch: `up` scrolls the content up (wheel away from the user).
    func scroll(up: Bool, at p: CGPoint) {
        click(up ? Button.wheelUp : Button.wheelDown, at: p)
    }

    func type(_ text: String) {
        for ch in text {
            let sym = smm_keysym(String(ch))
            if sym != 0 { key(sym) }
        }
    }

    func key(named name: String) {
        let sym = smm_keysym(name)
        if sym != 0 { key(sym) }
    }

    func setRemoteClipboard(_ text: String) {
        smm_session_set_clipboard(raw, text)
    }

    enum Button {
        static let left: UInt8 = 1
        static let middle: UInt8 = 2
        static let right: UInt8 = 4
        static let wheelUp: UInt8 = 8
        static let wheelDown: UInt8 = 16
    }

    private func key(_ sym: UInt32) {
        smm_session_key(raw, sym, true)
        smm_session_key(raw, sym, false)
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
