import Foundation
import NaturalLanguage
import Translation

private let statusOk: Int32 = 0
private let statusUnavailableOs: Int32 = 1
private let statusNotInstalled: Int32 = 2
private let statusUnsupportedPair: Int32 = 3
private let statusUnableToIdentify: Int32 = 4
private let statusNothingToTranslate: Int32 = 5
private let statusFailed: Int32 = 6

private let availabilityInstalled: Int32 = 0
private let availabilitySupported: Int32 = 1
private let availabilityUnsupported: Int32 = 2
private let availabilityUnavailableOs: Int32 = 3

private func decodeUtf8(_ ptr: UnsafePointer<UInt8>?, _ len: Int) -> String? {
    guard let ptr, len > 0 else { return nil }
    let buffer = UnsafeBufferPointer(start: ptr, count: len)
    return String(bytes: buffer, encoding: .utf8)
}

private func baseLanguageCode(_ identifier: String) -> String {
    let lower = identifier.lowercased()
    if let idx = lower.firstIndex(where: { $0 == "-" || $0 == "_" }) {
        return String(lower[..<idx])
    }
    return lower
}

private func detectSourceLanguageIdentifier(for text: String, targetIdentifier: String) -> String? {
    let targetBase = baseLanguageCode(targetIdentifier)
    let recognizer = NLLanguageRecognizer()
    recognizer.processString(text)

    if let dominant = recognizer.dominantLanguage, dominant != .undetermined {
        let code = dominant.rawValue
        if baseLanguageCode(code) != targetBase {
            return code
        }
    }

    let hypotheses = recognizer.languageHypotheses(withMaximum: 4)
        .sorted { $0.value > $1.value }
    for (lang, confidence) in hypotheses where lang != .undetermined && confidence >= 0.15 {
        if baseLanguageCode(lang.rawValue) != targetBase {
            return lang.rawValue
        }
    }

    if let dominant = recognizer.dominantLanguage, dominant != .undetermined {
        return dominant.rawValue
    }

    // Fallback script heuristics for very short inputs where NLLanguageRecognizer returns undetermined.
    var hasHangul = false
    var hasKana = false
    var hasHan = false
    var hasLatin = false
    for scalar in text.unicodeScalars {
        switch scalar.value {
        case 0xAC00...0xD7AF, 0x1100...0x11FF, 0x3130...0x318F:
            hasHangul = true
        case 0x3040...0x309F, 0x30A0...0x30FF:
            hasKana = true
        case 0x4E00...0x9FFF, 0x3400...0x4DBF:
            hasHan = true
        case 0x0041...0x005A, 0x0061...0x007A, 0x00C0...0x024F:
            hasLatin = true
        default:
            break
        }
    }

    if hasHangul { return "ko" }
    if hasKana { return "ja" }
    if hasHan { return targetBase == "zh" ? "ja" : "zh-Hans" }
    if hasLatin { return targetBase == "en" ? "fr" : "en" }
    return nil
}

private func writeOutputString(
    _ text: String,
    outPtr: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    outLen: UnsafeMutablePointer<Int>?
) {
    let utf8 = Array(text.utf8)
    let count = utf8.count
    guard let outPtr, let outLen else { return }
    if count == 0 {
        outPtr.pointee = nil
        outLen.pointee = 0
        return
    }
    let buffer = UnsafeMutablePointer<UInt8>.allocate(capacity: count)
    utf8.withUnsafeBytes { src in
        if let base = src.baseAddress {
            buffer.initialize(from: base.assumingMemoryBound(to: UInt8.self), count: count)
        }
    }
    outPtr.pointee = buffer
    outLen.pointee = count
}

@_cdecl("altumflow_macos_translation_free")
public func altumflowMacosTranslationFree(_ ptr: UnsafeMutablePointer<UInt8>?, _ len: Int) {
    guard let ptr, len > 0 else { return }
    ptr.deinitialize(count: len)
    ptr.deallocate()
}

@_cdecl("altumflow_macos_translation_availability")
public func altumflowMacosTranslationAvailability(
    _ sourceLangPtr: UnsafePointer<UInt8>?,
    _ sourceLangLen: Int,
    _ targetLangPtr: UnsafePointer<UInt8>?,
    _ targetLangLen: Int
) -> Int32 {
    guard #available(macOS 15.0, *) else {
        return availabilityUnavailableOs
    }
    guard
        let sourceId = decodeUtf8(sourceLangPtr, sourceLangLen),
        let targetId = decodeUtf8(targetLangPtr, targetLangLen)
    else {
        return availabilityUnsupported
    }

    let semaphore = DispatchSemaphore(value: 0)
    var result: Int32 = availabilityUnsupported

    Task.detached {
        let availability = LanguageAvailability()
        let status = await availability.status(
            from: Locale.Language(identifier: sourceId),
            to: Locale.Language(identifier: targetId)
        )
        switch status {
        case .installed:
            result = availabilityInstalled
        case .supported:
            result = availabilitySupported
        case .unsupported:
            result = availabilityUnsupported
        @unknown default:
            result = availabilityUnsupported
        }
        semaphore.signal()
    }

    semaphore.wait()
    return result
}

@_cdecl("altumflow_macos_translate")
public func altumflowMacosTranslate(
    _ sourcePtr: UnsafePointer<UInt8>?,
    _ sourceLen: Int,
    _ sourceLangPtr: UnsafePointer<UInt8>?,
    _ sourceLangLen: Int,
    _ targetLangPtr: UnsafePointer<UInt8>?,
    _ targetLangLen: Int,
    _ outPtr: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    _ outLen: UnsafeMutablePointer<Int>?
) -> Int32 {
    outPtr?.pointee = nil
    outLen?.pointee = 0

    guard #available(macOS 26.0, *) else {
        return statusUnavailableOs
    }

    guard let sourceText = decodeUtf8(sourcePtr, sourceLen) else {
        return statusNothingToTranslate
    }
    let trimmed = sourceText.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty {
        return statusNothingToTranslate
    }

    guard let targetId = decodeUtf8(targetLangPtr, targetLangLen) else {
        return statusUnsupportedPair
    }

    let resolvedSourceId: String
    if let explicitSourceId = decodeUtf8(sourceLangPtr, sourceLangLen) {
        resolvedSourceId = explicitSourceId
    } else if let detected = detectSourceLanguageIdentifier(for: trimmed, targetIdentifier: targetId) {
        resolvedSourceId = detected
    } else {
        return statusUnableToIdentify
    }

    if baseLanguageCode(resolvedSourceId) == baseLanguageCode(targetId) {
        writeOutputString(trimmed, outPtr: outPtr, outLen: outLen)
        return statusOk
    }

    let semaphore = DispatchSemaphore(value: 0)
    var status: Int32 = statusFailed
    var translatedText: String?

    Task.detached {
        let sourceLanguage = Locale.Language(identifier: resolvedSourceId)
        let targetLanguage = Locale.Language(identifier: targetId)

        let availability = LanguageAvailability()
        let pairStatus = await availability.status(from: sourceLanguage, to: targetLanguage)
        switch pairStatus {
        case .unsupported:
            status = statusUnsupportedPair
            semaphore.signal()
            return
        case .supported:
            status = statusNotInstalled
            semaphore.signal()
            return
        case .installed:
            break
        @unknown default:
            status = statusUnsupportedPair
            semaphore.signal()
            return
        }

        let session = TranslationSession(installedSource: sourceLanguage, target: targetLanguage)
        do {
            let response = try await session.translate(trimmed)
            translatedText = response.targetText
            status = statusOk
        } catch TranslationError.notInstalled {
            status = statusNotInstalled
        } catch TranslationError.unsupportedSourceLanguage,
            TranslationError.unsupportedTargetLanguage,
            TranslationError.unsupportedLanguagePairing
        {
            status = statusUnsupportedPair
        } catch TranslationError.unableToIdentifyLanguage {
            status = statusUnableToIdentify
        } catch TranslationError.nothingToTranslate {
            status = statusNothingToTranslate
        } catch {
            status = statusFailed
        }
        semaphore.signal()
    }

    semaphore.wait()

    if status == statusOk, let text = translatedText {
        writeOutputString(text, outPtr: outPtr, outLen: outLen)
    }
    return status
}
