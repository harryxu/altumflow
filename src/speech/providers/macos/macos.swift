import AVFAudio
import Foundation
import NaturalLanguage

private enum SpeechResult: Int32 {
    case finished = 0
    case missingVoice = 1
    case interrupted = 2
}

// Rust can cancel while the worker is still detecting the language or loading a voice.
private final class Reading: @unchecked Sendable {
    weak var engine: SpeechEngine?
    private let lock = NSLock()
    private var completion: ((Int32) -> Void)?

    init(engine: SpeechEngine, completion: @escaping (Int32) -> Void) {
        self.engine = engine
        self.completion = completion
    }

    var pending: Bool { lock.withLock { completion != nil } }

    @discardableResult
    func finish(_ result: SpeechResult) -> Bool {
        let callback = lock.withLock {
            defer { completion = nil }
            return completion
        }
        guard let callback else { return false }
        callback(result.rawValue)
        return true
    }
}

private func detectLanguage(_ text: String) -> String {
    let sample = String(text.prefix(512))
    // The recognizer can confidently classify "hi" and "cat" as Catalan.
    if sample.utf8.allSatisfy({ $0 < 128 }) && sample.filter(\.isLetter).count <= 3 {
        return "en-US"
    }
    let recognizer = NLLanguageRecognizer()
    recognizer.processString(sample)
    let guesses = recognizer.languageHypotheses(withMaximum: 1)
    if let (language, confidence) = guesses.first, language != .undetermined, confidence >= 0.5 {
        switch language {
        case .simplifiedChinese: return "zh-CN"
        case .traditionalChinese: return "zh-TW"
        default: return language.rawValue
        }
    }

    // Short words often give the recognizer too little context.
    var han = false
    for scalar in sample.unicodeScalars {
        switch scalar.value {
        case 0x3040...0x30FF: return "ja-JP"
        case 0xAC00...0xD7AF, 0x1100...0x11FF, 0x3130...0x318F: return "ko-KR"
        case 0x3400...0x9FFF: han = true
        default: break
        }
    }
    return han ? "zh-CN" : "en-US"
}

private func selectVoice(language: String, identifier: String) -> AVSpeechSynthesisVoice? {
    let base = language.prefix { $0 != "-" }
    func matches(_ voice: AVSpeechSynthesisVoice) -> Bool {
        voice.language.prefix { $0 != "-" } == base
    }
    if !identifier.isEmpty {
        guard let voice = AVSpeechSynthesisVoice(identifier: identifier), matches(voice) else {
            return nil
        }
        return voice
    }
    if let voice = AVSpeechSynthesisVoice(language: language), matches(voice) {
        return voice
    }
    return AVSpeechSynthesisVoice.speechVoices().first(where: matches)
}

// All synthesizer state lives on this serial queue. Delegate calls may arrive
// after stopSpeaking, so only the matching utterance can complete a reading.
private final class SpeechEngine: NSObject, AVSpeechSynthesizerDelegate, @unchecked Sendable {
    private let queue = DispatchQueue(label: "io.github.harryxu.Altumflow.speech", qos: .userInitiated)
    private var synth: AVSpeechSynthesizer?
    private var active: (utterance: AVSpeechUtterance, reading: Reading, started: Bool)?

    func speak(_ reading: Reading, text: String, language: String, voice: String, rate: Float) {
        queue.async { [self, reading] in
            guard reading.pending else { return }
            let code = language.isEmpty ? detectLanguage(text) : language
            guard let selected = selectVoice(language: code, identifier: voice) else {
                reading.finish(.missingVoice)
                return
            }
            let utterance = AVSpeechUtterance(string: text)
            utterance.voice = selected
            let speed = rate.isFinite && rate > 0 ? rate : 1
            utterance.rate = min(AVSpeechUtteranceMaximumSpeechRate,
                                 max(AVSpeechUtteranceMinimumSpeechRate,
                                     AVSpeechUtteranceDefaultSpeechRate * speed))
            let synth = self.synth ?? AVSpeechSynthesizer()
            synth.delegate = self
            self.synth = synth
            guard reading.pending else { return }
            self.active = (utterance, reading, false)
            synth.speak(utterance)
            // AVSpeechSynthesizer has no failure delegate for a voice that never starts.
            self.queue.asyncAfter(deadline: .now() + 10) { [weak self, weak reading] in
                guard let self, let reading, self.active?.reading === reading,
                      self.active?.started == false else { return }
                self.active = nil
                self.synth?.stopSpeaking(at: .immediate)
                reading.finish(.interrupted)
            }
        }
    }

    func cancel(_ reading: Reading) {
        queue.async {
            guard self.active?.reading === reading else { return }
            self.active = nil
            self.synth?.stopSpeaking(at: .immediate)
        }
    }

    func close() {
        queue.async {
            self.synth?.delegate = nil
            if let active = self.active {
                active.reading.finish(.interrupted)
                self.active = nil
                self.synth?.stopSpeaking(at: .immediate)
            }
            self.synth = nil
        }
    }

    private func finish(_ utterance: AVSpeechUtterance, _ result: SpeechResult) {
        queue.async {
            guard let active = self.active, active.utterance === utterance else { return }
            self.active = nil
            active.reading.finish(result)
        }
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didStart utterance: AVSpeechUtterance) {
        queue.async {
            guard self.active?.utterance === utterance else { return }
            self.active?.started = true
        }
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        finish(utterance, .finished)
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) {
        finish(utterance, .interrupted)
    }
}

@_cdecl("altumflow_speech_create")
public func createSpeechEngine() -> UnsafeMutableRawPointer {
    Unmanaged.passRetained(SpeechEngine()).toOpaque()
}

@_cdecl("altumflow_speech_release")
public func releaseSpeechEngine(_ handle: UnsafeMutableRawPointer) {
    Unmanaged<SpeechEngine>.fromOpaque(handle).takeRetainedValue().close()
}

@_cdecl("altumflow_speech_speak")
public func startSpeech(
    _ handle: UnsafeMutableRawPointer,
    _ text: UnsafePointer<UInt8>, _ textLen: Int,
    _ language: UnsafePointer<UInt8>, _ languageLen: Int,
    _ voice: UnsafePointer<UInt8>, _ voiceLen: Int,
    _ rate: Float, _ context: UnsafeMutableRawPointer,
    _ complete: @escaping @convention(c) (UnsafeMutableRawPointer, Int32) -> Void
) -> UnsafeMutableRawPointer {
    func decode(_ bytes: UnsafePointer<UInt8>, _ length: Int) -> String {
        String(decoding: UnsafeBufferPointer(start: bytes, count: length), as: UTF8.self)
    }
    let engine = Unmanaged<SpeechEngine>.fromOpaque(handle).takeUnretainedValue()
    let reading = Reading(engine: engine) { complete(context, $0) }
    engine.speak(reading, text: decode(text, textLen), language: decode(language, languageLen),
                 voice: decode(voice, voiceLen), rate: rate)
    return Unmanaged.passRetained(reading).toOpaque()
}

@_cdecl("altumflow_speech_cancel")
public func cancelSpeech(_ handle: UnsafeMutableRawPointer) {
    let reading = Unmanaged<Reading>.fromOpaque(handle).takeRetainedValue()
    if reading.finish(.interrupted) {
        reading.engine?.cancel(reading)
    }
}
