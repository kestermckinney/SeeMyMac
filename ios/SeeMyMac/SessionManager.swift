import Observation
import SwiftUI

/// The open sessions, one per saved computer. A session outlives its screen: going back
/// to the list leaves it connected, and it keeps running while SeeMyMac is in the
/// background, until it is closed from the list (Disconnect) or the computer is deleted.
///
/// iOS suspends an app soon after it leaves the front unless it is playing sound, so while
/// a session is live the audio session stays active with a silent keep-alive (see
/// `AudioSession`), under the `audio` background mode. Once no session is live any more
/// (each was closed, or dropped by its computer) it is let go, and iOS may suspend the app.
@MainActor @Observable
final class SessionManager {
    /// Sessions by connection id. Not observed: SessionView looks its session up while its
    /// body is built, and an unopened session there changes nothing on screen. `open`,
    /// below, is what the list follows.
    @ObservationIgnored private var sessions: [UUID: RemoteSession] = [:]
    /// The connections with a session started and not closed (live or dropped).
    private(set) var open: Set<UUID> = []
    /// Drains the sessions' events while the app is in the background, where the display
    /// link doesn't run, to notice sessions that end there.
    @ObservationIgnored private var backgroundPoll: Task<Void, Never>?
    @ObservationIgnored private var keepingAlive = false

    /// The session for a connection, made (not yet connected) if there is none.
    func session(for c: Connection) -> RemoteSession {
        if let s = sessions[c.id] { return s }
        let s = RemoteSession()
        sessions[c.id] = s
        return s
    }

    /// The open session for a connection, if any.
    func existing(_ id: UUID) -> RemoteSession? {
        open.contains(id) ? sessions[id] : nil
    }

    /// Connect, or reconnect, a connection's session.
    func connect(_ c: Connection) {
        let s = session(for: c)
        open.insert(c.id)
        s.shareClipboard = c.shareClipboard
        s.connect(host: c.host, port: c.port, username: c.username,
                  password: Keychain.get(c.id) ?? "", kind: c.kind,
                  mirrorDisplay: c.mirrorDisplay)
        updateKeepAlive()
    }

    /// Showing a connection's screen: connect unless its session is already up (or on its way).
    func resume(_ c: Connection) {
        if let s = existing(c.id), !s.isDisconnected {
            s.sendClipboardIfChanged()
            return
        }
        connect(c)
    }

    /// Close a connection's session.
    func close(_ id: UUID) {
        if let s = sessions.removeValue(forKey: id) {
            s.disconnect()
            Log.screen.info("Closed a session from the list")
        }
        open.remove(id)
        updateKeepAlive()
    }

    // MARK: Background

    /// Some session is connected or connecting.
    var anyLive: Bool {
        open.contains { sessions[$0].map { !$0.isDisconnected } ?? false }
    }

    /// The app went to the background. `whenIdle` runs if, now or later while in the
    /// background, no session is live (to stop what only sessions needed running).
    func enterBackground(whenIdle: @escaping @MainActor () -> Void) {
        for s in sessions.values { s.releaseKeys() }
        updateKeepAlive()
        guard anyLive else { whenIdle(); return }
        backgroundPoll?.cancel()
        backgroundPoll = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                guard let self, !Task.isCancelled else { return }
                for id in self.open { self.sessions[id]?.poll() }
                if !self.anyLive {
                    Log.screen.info("No session is live any more; letting the app be suspended")
                    self.updateKeepAlive()
                    whenIdle()
                    self.backgroundPoll = nil
                    return
                }
            }
        }
    }

    /// The app came back to the front.
    func enterForeground() {
        backgroundPoll?.cancel()
        backgroundPoll = nil
        updateKeepAlive()
    }

    private func updateKeepAlive() {
        let want = anyLive
        guard want != keepingAlive else { return }
        keepingAlive = want
        if want { AudioSession.start() } else { AudioSession.stop() }
    }
}
