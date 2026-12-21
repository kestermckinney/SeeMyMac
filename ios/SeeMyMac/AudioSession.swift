import AVFAudio

/// The app's audio session, active while a High Performance session plays the Mac's sound.
///
/// `.playback` mixed with others: the Mac's sound plays (the Rust core's Audio Queue) without
/// stopping music from other apps. After an interruption, such as a phone call, the session
/// is made active again; the core reopens its output by itself.
@MainActor
enum AudioSession {
    private static var observer: NSObjectProtocol?

    static func start() {
        let s = AVAudioSession.sharedInstance()
        do {
            try s.setCategory(.playback, mode: .default, options: [.mixWithOthers])
            try s.setActive(true)
        } catch {
            Log.screen.error("Audio session: \(error.localizedDescription, privacy: .public)")
        }
        if observer == nil {
            observer = NotificationCenter.default.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { note in
                let ended = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init) == .ended
                if ended {
                    try? AVAudioSession.sharedInstance().setActive(true)
                }
            }
        }
    }

    static func stop() {
        if let observer {
            NotificationCenter.default.removeObserver(observer)
        }
        observer = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}
