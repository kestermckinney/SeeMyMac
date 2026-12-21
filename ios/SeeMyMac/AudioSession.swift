import AVFAudio

/// The app's audio session, active while any session is live (SessionManager starts and
/// stops it).
///
/// `.playback` mixed with others: the remote computer's sound (High Performance and RDP,
/// through the Rust core's Audio Queue) plays without stopping music from other apps.
///
/// It also keeps the sessions running in the background. iOS suspends an app soon after it
/// leaves the front unless, under the `audio` background mode (Info.plist), it is playing
/// sound; so while the session is active an engine plays silence. After an interruption,
/// such as a phone call, the session is made active again and the engine restarted; the
/// core reopens its own output by itself.
@MainActor
enum AudioSession {
    private static var observers: [NSObjectProtocol] = []
    private static var engine: AVAudioEngine?

    static func start() {
        let s = AVAudioSession.sharedInstance()
        do {
            try s.setCategory(.playback, mode: .default, options: [.mixWithOthers])
            try s.setActive(true)
        } catch {
            Log.screen.error("Audio session: \(error.localizedDescription, privacy: .public)")
        }
        startSilence()
        guard observers.isEmpty else { return }
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { note in
            let ended = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init) == .ended
            guard ended else { return }
            MainActor.assumeIsolated {
                try? AVAudioSession.sharedInstance().setActive(true)
                restartSilence()
            }
        })
        // A route or format change (headphones, say) stops the engine.
        observers.append(center.addObserver(forName: .AVAudioEngineConfigurationChange, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { restartSilence() }
        })
        observers.append(center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated {
                engine?.stop()
                engine = nil
                try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .default, options: [.mixWithOthers])
                try? AVAudioSession.sharedInstance().setActive(true)
                startSilence()
            }
        })
    }

    static func stop() {
        for o in observers { NotificationCenter.default.removeObserver(o) }
        observers = []
        engine?.stop()
        engine = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    /// Play silence, so iOS counts the app as playing and lets it run in the background.
    private static func startSilence() {
        guard engine == nil else { return }
        let e = AVAudioEngine()
        let format = e.outputNode.inputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else {
            Log.screen.error("Keep-alive audio: no output format")
            return
        }
        let silence = makeSilence()
        e.attach(silence)
        e.connect(silence, to: e.mainMixerNode, format: AVAudioFormat(standardFormatWithSampleRate: format.sampleRate, channels: 1))
        do {
            try e.start()
            engine = e
        } catch {
            Log.screen.error("Keep-alive audio: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Nonisolated: the render block runs on the audio thread, and one made on the main
    /// actor would be checked for it there (and stop the app).
    nonisolated private static func makeSilence() -> AVAudioSourceNode {
        AVAudioSourceNode { _, _, _, buffers in
            for b in UnsafeMutableAudioBufferListPointer(buffers) {
                if let data = b.mData { memset(data, 0, Int(b.mDataByteSize)) }
            }
            return noErr
        }
    }

    private static func restartSilence() {
        guard let e = engine, !e.isRunning else { return }
        do {
            try e.start()
        } catch {
            Log.screen.error("Keep-alive audio restart: \(error.localizedDescription, privacy: .public)")
        }
    }
}
