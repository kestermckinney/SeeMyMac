import SwiftUI
import UIKit

/// The Mac's screen, zoomable, with touch turned into mouse input. In touch mode the
/// pointer goes where the finger is:
///
/// - tap: left click (two quick taps double-click)
/// - two-finger tap: right click
/// - touch and hold, then drag: drag with the left button down
/// - two-finger drag: scroll wheel
/// - one-finger drag: move around the zoomed picture; pinch: zoom
///
/// In trackpad mode the screen is a trackpad for a pointer drawn over the picture:
///
/// - one-finger drag: move the pointer (further for quick swipes)
/// - tap: left click at the pointer; two-finger tap: right click
/// - touch and hold, then drag: drag with the left button down
/// - two-finger drag: scroll wheel at the pointer
/// - pinch: zoom; a zoomed picture scrolls to keep the pointer in view
///
/// A hardware keyboard types on the Mac whenever the screen is showing. The keyboard
/// button brings up the on-screen keyboard with the modifier bar above it.
struct RemoteScreen: UIViewRepresentable {
    let session: RemoteSession
    @Binding var keyboardShown: Bool
    var trackpad = false

    func makeUIView(context: Context) -> RemoteScreenView {
        RemoteScreenView(session: session)
    }

    func updateUIView(_ view: RemoteScreenView, context: Context) {
        view.scroll.show(size: session.size, crop: session.crop)
        view.scroll.setKeyboard(keyboardShown)
        view.scroll.trackpad = trackpad
    }
}

/// The Metal view drawing the picture, with the (transparent) scroll view over it that
/// takes the touches and holds the zoom. The Metal view stays the size of the screen and
/// draws whatever part of the picture the scroll view shows.
final class RemoteScreenView: UIView {
    let scroll: ScreenScrollView
    private let renderer: ScreenRenderer?

    init(session: RemoteSession) {
        scroll = ScreenScrollView(session: session)
        renderer = LaunchTiming.measure("metal_renderer_init_duration") { ScreenRenderer() }
        super.init(frame: .zero)
        backgroundColor = .black
        if let renderer {
            addSubview(renderer.view)
            session.renderer = renderer
        } else {
            NSLog("SeeMyMac: Metal is not available; the Mac's screen cannot be drawn")
        }
        addSubview(scroll)
        scroll.viewportChanged = { [weak self] in self?.followScroll() }
    }

    required init?(coder: NSCoder) { fatalError() }

    override func layoutSubviews() {
        super.layoutSubviews()
        renderer?.view.frame = bounds
        scroll.frame = bounds
        followScroll()
    }

    private func followScroll() {
        renderer?.pictureRect = scroll.pictureRect(in: self)
        renderer?.clipRect = scroll.shownRect(in: self)
    }
}

final class ScreenScrollView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    private let session: RemoteSession
    /// The part of the picture shown (all of it, or one display), sized in remote pixels;
    /// the zoomed view, which takes the touches.
    private let screen = UIView()
    /// The whole picture, in `screen`, placed so the part shown lies over it. A point in it
    /// is a remote pixel.
    private let canvas = UIView()
    /// The part of the picture shown, in remote pixels.
    private var area = CGRect.zero
    private let hardware: HardwareKeys
    private let keys: KeyInputView
    private var imageSize = CGSize.zero
    /// Called whenever the picture moves or changes size in the view.
    var viewportChanged: (() -> Void)?
    private var scrollCarry: CGFloat = 0
    /// Points of two-finger travel per wheel notch.
    private let notch: CGFloat = 12

    /// Trackpad mode: one finger moves a pointer instead of touching where it means.
    var trackpad = false {
        didSet { if trackpad != oldValue { applyMode() } }
    }
    /// Trackpad mode: the pointer in remote pixels, kept fractional so slow moves add up.
    private var pointer = CGPoint.zero
    private let cursor = CursorView()
    private var touchGestures: [UIGestureRecognizer] = []
    private var trackpadGestures: [UIGestureRecognizer] = []
    /// Trackpad mode: the finger's last place during touch-and-hold drags.
    private var holdLast = CGPoint.zero

    init(session: RemoteSession) {
        self.session = session
        hardware = HardwareKeys(session: session)
        keys = KeyInputView(session: session, hardware: hardware)
        super.init(frame: .zero)
        // The picture is drawn by the Metal view behind.
        backgroundColor = .clear
        delegate = self
        bouncesZoom = true
        showsVerticalScrollIndicator = false
        showsHorizontalScrollIndicator = false
        contentInsetAdjustmentBehavior = .never
        panGestureRecognizer.maximumNumberOfTouches = 1
        addSubview(screen)
        canvas.isUserInteractionEnabled = false
        screen.addSubview(canvas)
        addSubview(keys)

        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        let rightTap = UITapGestureRecognizer(target: self, action: #selector(rightTapped))
        rightTap.numberOfTouchesRequired = 2
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(held))
        hold.minimumPressDuration = 0.35
        touchGestures = [tap, rightTap, hold]
        for g in touchGestures { screen.addGestureRecognizer(g) }
        screen.isUserInteractionEnabled = true

        // On the whole view: trackpad gestures work outside the picture too.
        let padTap = UITapGestureRecognizer(target: self, action: #selector(padTapped))
        let padRightTap = UITapGestureRecognizer(target: self, action: #selector(padRightTapped))
        padRightTap.numberOfTouchesRequired = 2
        let padMove = UIPanGestureRecognizer(target: self, action: #selector(padMoved))
        padMove.maximumNumberOfTouches = 1
        let padHold = UILongPressGestureRecognizer(target: self, action: #selector(padHeld))
        padHold.minimumPressDuration = 0.35
        trackpadGestures = [padTap, padRightTap, padMove, padHold]
        let wheel = UIPanGestureRecognizer(target: self, action: #selector(wheeled))
        wheel.minimumNumberOfTouches = 2
        wheel.maximumNumberOfTouches = 2
        wheel.delegate = self
        for g in trackpadGestures + [wheel] { addGestureRecognizer(g) }

        cursor.isHidden = true
        addSubview(cursor)
        applyMode()
    }

    private func applyMode() {
        for g in touchGestures { g.isEnabled = !trackpad }
        for g in trackpadGestures { g.isEnabled = trackpad }
        // One finger moves the pointer, so it can't also pan the picture.
        panGestureRecognizer.isEnabled = !trackpad
        if trackpad { pointer = session.pointerAt }
        placeCursor()
    }

    required init?(coder: NSCoder) { fatalError() }

    /// Where the whole picture lies in `view`'s coordinates (beyond the view, when one
    /// display is shown).
    func pictureRect(in view: UIView) -> CGRect {
        imageSize == .zero ? .zero : canvas.convert(canvas.bounds, to: view)
    }

    /// Where the part of the picture shown lies in `view`'s coordinates; nothing outside
    /// it is drawn.
    func shownRect(in view: UIView) -> CGRect {
        imageSize == .zero ? .zero : screen.convert(screen.bounds, to: view)
    }

    /// Size the zoomable area to a picture of `size` remote pixels, or to its `crop` part
    /// (one of the remote computer's displays).
    func show(size: CGSize, crop: CGRect? = nil) {
        let whole = CGRect(origin: .zero, size: size)
        let part = crop.map { $0.intersection(whole) }.flatMap { $0.isEmpty ? nil : $0 } ?? whole
        guard size != canvas.bounds.size || part != area else { return }
        area = part
        imageSize = part.size
        zoomScale = 1
        screen.frame = CGRect(origin: .zero, size: part.size)
        canvas.frame = CGRect(x: -part.minX, y: -part.minY, width: size.width, height: size.height)
        contentSize = part.size
        fitZoom()
        pointer = session.pointerAt
        if !part.contains(pointer) { pointer = CGPoint(x: part.midX, y: part.midY) }
        placeCursor()
        viewportChanged?()
        Log.screen.info("Picture \(Int(size.width))x\(Int(size.height)), showing \(Int(part.width))x\(Int(part.height)) at \(Int(part.minX)),\(Int(part.minY)) in a \(Int(self.bounds.width))x\(Int(self.bounds.height)) view at zoom \(self.zoomScale)")
    }

    func setKeyboard(_ shown: Bool) {
        if shown, !keys.isFirstResponder { keys.becomeFirstResponder() }
        if !shown, keys.isFirstResponder {
            _ = keys.resignFirstResponder()
            becomeFirstResponder()
        }
    }

    // MARK: Hardware keyboard

    // First responder while the on-screen keyboard is down, so a hardware keyboard still
    // types on the Mac. It is no text input, so it brings up no keyboard of its own.
    override var canBecomeFirstResponder: Bool { true }

    // Claim no editing actions, so UIKit doesn't turn Command-Z, Command-C and the like
    // into undo or copy here: the presses go to the Mac instead.
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool { false }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { becomeFirstResponder() }
    }

    override func resignFirstResponder() -> Bool {
        hardware.releaseAll()
        return super.resignFirstResponder()
    }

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

    override func layoutSubviews() {
        super.layoutSubviews()
        let fit = fitScale()
        if minimumZoomScale != fit {
            let wasFitted = zoomScale <= minimumZoomScale + 0.0001
            minimumZoomScale = fit
            maximumZoomScale = max(fit * 6, 2)
            if wasFitted { zoomScale = fit }
        }
        center()
        viewportChanged?()
    }

    private func fitScale() -> CGFloat {
        guard imageSize.width > 0, bounds.width > 0 else { return 1 }
        return min(bounds.width / imageSize.width, bounds.height / imageSize.height)
    }

    private func fitZoom() {
        let fit = fitScale()
        minimumZoomScale = fit
        maximumZoomScale = max(fit * 6, 2)
        zoomScale = fit
        center()
    }

    /// Keep a picture smaller than the view in its middle.
    private func center() {
        let w = imageSize.width * zoomScale, h = imageSize.height * zoomScale
        contentInset = UIEdgeInsets(top: max(0, (bounds.height - h) / 2), left: max(0, (bounds.width - w) / 2),
                                    bottom: 0, right: 0)
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { screen }
    func scrollViewDidZoom(_ scrollView: UIScrollView) {
        center()
        placeCursor()
        viewportChanged?()
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { viewportChanged?() }

    // The wheel gesture and pinch both use two fingers; let them run together.
    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        other === pinchGestureRecognizer
    }

    @objc private func tapped(_ g: UITapGestureRecognizer) {
        session.click(RemoteSession.Button.left, at: g.location(in: canvas))
    }

    @objc private func rightTapped(_ g: UITapGestureRecognizer) {
        session.click(RemoteSession.Button.right, at: g.location(in: canvas))
    }

    @objc private func held(_ g: UILongPressGestureRecognizer) {
        let p = g.location(in: canvas)
        switch g.state {
        case .began:
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            session.press(RemoteSession.Button.left, at: p)
        case .changed: session.move(to: p)
        default: session.release(RemoteSession.Button.left, at: p)
        }
    }

    @objc private func wheeled(_ g: UIPanGestureRecognizer) {
        if g.state == .began { scrollCarry = 0 }
        guard g.state == .changed else { return }
        let dy = g.translation(in: self).y
        g.setTranslation(.zero, in: self)
        scrollCarry += dy
        // The fingers may be beside the display shown: scroll at its nearest point.
        let at = g.location(in: canvas)
        let p = trackpad ? pointer : CGPoint(x: min(max(at.x, area.minX), area.maxX - 1), y: min(max(at.y, area.minY), area.maxY - 1))
        // Natural scrolling: fingers moving down show what is above.
        while scrollCarry >= notch { session.scroll(up: true, at: p); scrollCarry -= notch }
        while scrollCarry <= -notch { session.scroll(up: false, at: p); scrollCarry += notch }
    }

    // MARK: Trackpad mode

    @objc private func padTapped(_ g: UITapGestureRecognizer) {
        session.click(RemoteSession.Button.left, at: pointer)
    }

    @objc private func padRightTapped(_ g: UITapGestureRecognizer) {
        session.click(RemoteSession.Button.right, at: pointer)
    }

    @objc private func padMoved(_ g: UIPanGestureRecognizer) {
        guard g.state == .began || g.state == .changed else { return }
        let t = g.translation(in: self)
        g.setTranslation(.zero, in: self)
        let v = g.velocity(in: self)
        // Slow moves keep the pointer under the finger's travel on screen; quick swipes go
        // up to 2.5 times as far, so the pointer crosses the screen in one stroke.
        movePointer(by: t, gain: min(1 + hypot(v.x, v.y) / 1000, 2.5))
    }

    @objc private func padHeld(_ g: UILongPressGestureRecognizer) {
        let at = g.location(in: self)
        switch g.state {
        case .began:
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            holdLast = at
            session.press(RemoteSession.Button.left, at: pointer)
        case .changed:
            movePointer(by: CGPoint(x: at.x - holdLast.x, y: at.y - holdLast.y), gain: 1)
            holdLast = at
        default:
            session.release(RemoteSession.Button.left, at: pointer)
        }
    }

    /// Move the pointer by `t` points of finger travel (held buttons stay held).
    private func movePointer(by t: CGPoint, gain: CGFloat) {
        guard imageSize.width > 0 else { return }
        let scale = gain / zoomScale
        pointer.x = min(max(pointer.x + t.x * scale, area.minX), area.maxX - 1)
        pointer.y = min(max(pointer.y + t.y * scale, area.minY), area.maxY - 1)
        session.move(to: pointer)
        keepPointerInView()
        placeCursor()
    }

    private func placeCursor() {
        cursor.isHidden = !trackpad || imageSize == .zero
        guard !cursor.isHidden else { return }
        // In content coordinates, so it scrolls with the picture but keeps its size.
        cursor.frame.origin = canvas.convert(pointer, to: self)
        bringSubviewToFront(cursor)
    }

    /// Scroll a zoomed picture so the pointer stays at least `margin` inside the view.
    private func keepPointerInView() {
        let margin: CGFloat = 44
        let p = canvas.convert(pointer, to: self)
        var offset = contentOffset
        let visible = CGRect(origin: offset, size: bounds.size).insetBy(dx: margin, dy: margin)
        if p.x < visible.minX { offset.x -= visible.minX - p.x }
        if p.x > visible.maxX { offset.x += p.x - visible.maxX }
        if p.y < visible.minY { offset.y -= visible.minY - p.y }
        if p.y > visible.maxY { offset.y += p.y - visible.maxY }
        let minX = -contentInset.left, minY = -contentInset.top
        offset.x = min(max(offset.x, minX), max(minX, contentSize.width + contentInset.right - bounds.width))
        offset.y = min(max(offset.y, minY), max(minY, contentSize.height + contentInset.bottom - bounds.height))
        if offset != contentOffset { contentOffset = offset }
    }
}

/// Trackpad mode's pointer: an arrow drawn at a fixed size, its tip at the view's origin.
final class CursorView: UIView {
    init() {
        super.init(frame: CGRect(x: 0, y: 0, width: 14, height: 21))
        isUserInteractionEnabled = false
        let arrow = UIBezierPath()
        for (i, p) in [(0, 0), (0, 16.5), (4, 12.8), (6.8, 19), (9.4, 17.9), (6.7, 11.8), (11.8, 11.8)].enumerated() {
            let pt = CGPoint(x: p.0, y: p.1)
            if i == 0 { arrow.move(to: pt) } else { arrow.addLine(to: pt) }
        }
        arrow.close()
        let shape = CAShapeLayer()
        shape.path = arrow.cgPath
        shape.fillColor = UIColor.black.cgColor
        shape.strokeColor = UIColor.white.cgColor
        shape.lineWidth = 1.2
        shape.lineJoin = .round
        // Readable on light and dark parts of the Mac's screen.
        shape.shadowColor = UIColor.black.cgColor
        shape.shadowOpacity = 0.35
        shape.shadowRadius = 1.5
        shape.shadowOffset = CGSize(width: 0, height: 1)
        layer.addSublayer(shape)
    }

    required init?(coder: NSCoder) { fatalError() }
}
