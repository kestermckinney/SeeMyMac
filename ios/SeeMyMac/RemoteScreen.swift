import SwiftUI
import UIKit

/// The Mac's screen, zoomable, with touch turned into mouse input:
///
/// - tap: left click (two quick taps double-click)
/// - two-finger tap: right click
/// - touch and hold, then drag: drag with the left button down
/// - two-finger drag: scroll wheel
/// - one-finger drag: move around the zoomed picture; pinch: zoom
///
/// A hardware keyboard types on the Mac whenever the screen is showing. The keyboard
/// button brings up the on-screen keyboard with the modifier bar above it.
struct RemoteScreen: UIViewRepresentable {
    let session: RemoteSession
    @Binding var keyboardShown: Bool

    func makeUIView(context: Context) -> RemoteScreenView {
        RemoteScreenView(session: session)
    }

    func updateUIView(_ view: RemoteScreenView, context: Context) {
        view.scroll.show(size: session.size)
        view.scroll.setKeyboard(keyboardShown)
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
        renderer = ScreenRenderer()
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
    }
}

final class ScreenScrollView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    private let session: RemoteSession
    /// Sized in remote pixels, so a point in it is a remote pixel.
    private let screen = UIView()
    private let hardware: HardwareKeys
    private let keys: KeyInputView
    private var imageSize = CGSize.zero
    /// Called whenever the picture moves or changes size in the view.
    var viewportChanged: (() -> Void)?
    private var scrollCarry: CGFloat = 0
    /// Points of two-finger travel per wheel notch.
    private let notch: CGFloat = 12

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
        addSubview(keys)

        let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
        let rightTap = UITapGestureRecognizer(target: self, action: #selector(rightTapped))
        rightTap.numberOfTouchesRequired = 2
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(held))
        hold.minimumPressDuration = 0.35
        let wheel = UIPanGestureRecognizer(target: self, action: #selector(wheeled))
        wheel.minimumNumberOfTouches = 2
        wheel.maximumNumberOfTouches = 2
        wheel.delegate = self
        for g in [tap, rightTap, hold, wheel] { screen.addGestureRecognizer(g) }
        screen.isUserInteractionEnabled = true
    }

    required init?(coder: NSCoder) { fatalError() }

    /// Where the picture lies in `view`'s coordinates.
    func pictureRect(in view: UIView) -> CGRect {
        imageSize == .zero ? .zero : screen.convert(screen.bounds, to: view)
    }

    /// Size the zoomable area to a picture of `size` remote pixels.
    func show(size: CGSize) {
        if size != imageSize {
            imageSize = size
            zoomScale = 1
            screen.frame = CGRect(origin: .zero, size: size)
            contentSize = size
            fitZoom()
            viewportChanged?()
            Log.screen.info("Picture \(Int(size.width))x\(Int(size.height)) in a \(Int(self.bounds.width))x\(Int(self.bounds.height)) view at zoom \(self.zoomScale)")
        }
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
        viewportChanged?()
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { viewportChanged?() }

    // The wheel gesture and pinch both use two fingers; let them run together.
    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        other === pinchGestureRecognizer
    }

    @objc private func tapped(_ g: UITapGestureRecognizer) {
        session.click(RemoteSession.Button.left, at: g.location(in: screen))
    }

    @objc private func rightTapped(_ g: UITapGestureRecognizer) {
        session.click(RemoteSession.Button.right, at: g.location(in: screen))
    }

    @objc private func held(_ g: UILongPressGestureRecognizer) {
        let p = g.location(in: screen)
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
        let p = g.location(in: screen)
        // Natural scrolling: fingers moving down show what is above.
        while scrollCarry >= notch { session.scroll(up: true, at: p); scrollCarry -= notch }
        while scrollCarry <= -notch { session.scroll(up: false, at: p); scrollCarry += notch }
    }
}
