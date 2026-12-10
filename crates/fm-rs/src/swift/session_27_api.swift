// Foundation Models 27 session and model APIs shared across models.
// Selected by build.rs when the build SDK is 27.0 or newer;
// session_27_fallback.swift preserves the C ABI on older SDKs.

import CoreGraphics
import Foundation
import FoundationModels
import ImageIO

// The cross-import overlays are probed rather than assumed: the iOS
// simulator SDK ships only the CoreSpotlight overlay, not the Vision one.
// canImport only tests for the overlay; the public frameworks are imported.
#if canImport(_CoreSpotlight_FoundationModels)
    import CoreSpotlight
#endif
#if canImport(_Vision_FoundationModels)
    import Vision
#endif

private let foundationModels27Requirement =
    "This API requires macOS 27.0, iOS 27.0, visionOS 27.0, or later"

// MARK: - Model Capabilities & Variant

private struct ModelCapabilitiesDTO: Encodable {
    let vision: Bool
    let guidedGeneration: Bool
    let reasoning: Bool
    let toolCalling: Bool
}

@available(iOS 27.0, macOS 27.0, visionOS 27.0, *)
func languageModelCapabilitiesJson<M: LanguageModel>(_ model: M) -> String? {
    let caps = model.capabilities
    let dto = ModelCapabilitiesDTO(
        vision: caps.contains(.vision),
        guidedGeneration: caps.contains(.guidedGeneration),
        reasoning: caps.contains(.reasoning),
        toolCalling: caps.contains(.toolCalling)
    )
    guard let data = try? JSONEncoder().encode(dto) else { return nil }
    return String(data: data, encoding: .utf8)
}

func systemModelCapabilitiesHandler(_ model: SystemLanguageModel) -> (() -> String?)? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        return nil
    }
    return { languageModelCapabilitiesJson(model) }
}

private struct ModelVariantDTO: Encodable {
    let displayName: String
    let kind: String
}

/// Returns the on-device `SystemLanguageModel.variant` as JSON (Foundation Models 27).
@_cdecl("fm_model_system_variant")
public func fm_model_system_variant(
    _ modelPtr: UnsafeMutableRawPointer,
    _ errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?
) -> UnsafeMutablePointer<CChar>? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        errorOut?.pointee = createError(foundationModels27Requirement, code: .unsupportedPlatform)
        return nil
    }

    let modelBox = Unmanaged<AnyObject>.fromOpaque(modelPtr).takeUnretainedValue() as! LanguageModelBox
    guard let model = modelBox.systemModel else {
        errorOut?.pointee = createError(
            "Model variant is only available for SystemLanguageModel",
            code: .unsupportedPlatform
        )
        return nil
    }

    let variant = model.variant
    let kind: String
    if variant == .core3 {
        kind = "core3"
    } else if variant == .coreAdvanced3 {
        kind = "coreAdvanced3"
    } else {
        kind = "unknown"
    }

    let dto = ModelVariantDTO(displayName: variant.displayName, kind: kind)
    guard let data = try? JSONEncoder().encode(dto),
          let json = String(data: data, encoding: .utf8)
    else {
        errorOut?.pointee = createError("Failed to encode model variant", code: .unknown)
        return nil
    }
    return strdup(json)
}

/// Maps Foundation Models 27 error types onto stable FFI codes, covering the
/// general `LanguageModelError` plus the split `SystemLanguageModel.Error`
/// and `LanguageModelSession.Error` cases.
func classifyLanguageModelError(_ error: Error) -> (FFIErrorCode, String)? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        return nil
    }

    if let systemError = error as? SystemLanguageModel.Error {
        switch systemError {
        case .assetsUnavailable(let details):
            return (
                .assetsUnavailable,
                systemError.errorDescription ?? details.debugDescription
            )
        @unknown default:
            return (.generationFailed, systemError.localizedDescription)
        }
    }

    if let sessionError = error as? LanguageModelSession.Error {
        let message = sessionError.errorDescription ?? sessionError.debugDescription
        switch sessionError {
        case .concurrentRequests:
            return (.concurrentRequests, message)
        case .transcriptMutationWhileResponding:
            return (.invalidInput, message)
        @unknown default:
            return (.generationFailed, sessionError.localizedDescription)
        }
    }

    if let modelError = error as? LanguageModelError {
        let base = modelError.errorDescription
        switch modelError {
        case .contextSizeExceeded(let details):
            let message = base ?? details.debugDescription
            return (
                .contextSizeExceeded,
                message + " (context size \(details.contextSize) tokens, request \(details.tokenCount) tokens)"
            )
        case .rateLimited(let details):
            var message = base ?? details.debugDescription
            if let resetDate = details.resetDate {
                message += " (resets \(ISO8601DateFormatter().string(from: resetDate)))"
            }
            return (.rateLimited, message)
        case .guardrailViolation(let details):
            return (.guardrailViolation, base ?? details.debugDescription)
        case .refusal(let details):
            return (.refusal, base ?? details.debugDescription)
        case .unsupportedCapability(let details):
            return (.unsupportedCapability, base ?? details.debugDescription)
        case .unsupportedTranscriptContent(let details):
            return (.unsupportedTranscriptContent, base ?? details.debugDescription)
        case .unsupportedGenerationGuide(let details):
            return (.unsupportedGenerationGuide, base ?? details.debugDescription)
        case .unsupportedLanguageOrLocale(let details):
            return (.unsupportedLanguageOrLocale, base ?? details.debugDescription)
        case .timeout(let details):
            return (.timeout, base ?? details.debugDescription)
        @unknown default:
            return (.generationFailed, modelError.localizedDescription)
        }
    }

    return nil
}

// MARK: - Built-in System Tools

/// Instantiates Apple's built-in tools from the Vision and Core Spotlight
/// cross-import overlays. Returns nil and sets `errorOut` on failure.
func makeBuiltinTools(
    _ names: [String],
    errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?
) -> [any Tool]? {
    guard !names.isEmpty else { return [] }
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        errorOut?.pointee = createError(
            "Built-in system tools require macOS 27.0, iOS 27.0, visionOS 27.0, or later",
            code: .unsupportedPlatform
        )
        return nil
    }

    var tools: [any Tool] = []
    for name in names {
        switch name {
        case "ocr":
            #if canImport(_Vision_FoundationModels)
                tools.append(OCRTool())
            #else
                errorOut?.pointee = createError(
                    "The OCR tool is not available in this platform SDK",
                    code: .unsupportedPlatform
                )
                return nil
            #endif
        case "barcodeReader":
            #if canImport(_Vision_FoundationModels)
                tools.append(BarcodeReaderTool())
            #else
                errorOut?.pointee = createError(
                    "The barcode reader tool is not available in this platform SDK",
                    code: .unsupportedPlatform
                )
                return nil
            #endif
        case "spotlightSearch":
            #if canImport(_CoreSpotlight_FoundationModels)
                tools.append(SpotlightSearchTool())
            #else
                errorOut?.pointee = createError(
                    "The Spotlight search tool is not available in this platform SDK",
                    code: .unsupportedPlatform
                )
                return nil
            #endif
        case "spotlightSearchCompact":
            #if canImport(_CoreSpotlight_FoundationModels)
                let config = SpotlightSearchTool.Configuration(
                    sources: [.coreSpotlight],
                    guide: SpotlightSearchTool.Guide(level: .complete, format: .compact)
                )
                tools.append(SpotlightSearchTool(configuration: config))
            #else
                errorOut?.pointee = createError(
                    "The Spotlight search tool is not available in this platform SDK",
                    code: .unsupportedPlatform
                )
                return nil
            #endif
        default:
            errorOut?.pointee = createError(
                "Unknown built-in tool '\(name)'",
                code: .invalidInput
            )
            return nil
        }
    }
    return tools
}

// MARK: - Session Usage

private struct SessionUsageDTO: Encodable {
    let inputTokens: Int
    let cachedInputTokens: Int
    let outputTokens: Int
    let reasoningTokens: Int
}

@available(iOS 27.0, macOS 27.0, visionOS 27.0, *)
private func usageJson(_ usage: LanguageModelSession.Usage) -> String? {
    let dto = SessionUsageDTO(
        inputTokens: usage.input.totalTokenCount,
        cachedInputTokens: usage.input.cachedTokenCount,
        outputTokens: usage.output.totalTokenCount,
        reasoningTokens: usage.output.reasoningTokenCount
    )
    guard let data = try? JSONEncoder().encode(dto) else { return nil }
    return String(data: data, encoding: .utf8)
}

/// Captures a response's exact token usage as JSON (Foundation Models 27).
func responseUsageJson<Content>(_ response: LanguageModelSession.Response<Content>) -> String? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        return nil
    }
    return usageJson(response.usage)
}

/// Captures a streaming snapshot's exact token usage as JSON (Foundation Models 27).
func snapshotUsageJson<Content>(
    _ snapshot: LanguageModelSession.ResponseStream<Content>.Snapshot
) -> String? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        return nil
    }
    return usageJson(snapshot.usage)
}

/// Returns cumulative session token usage as JSON (Foundation Models 27).
@_cdecl("fm_session_usage")
public func fm_session_usage(
    _ sessionPtr: UnsafeMutableRawPointer,
    _ errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?
) -> UnsafeMutablePointer<CChar>? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        errorOut?.pointee = createError(foundationModels27Requirement, code: .unsupportedPlatform)
        return nil
    }

    let state = Unmanaged<AnyObject>.fromOpaque(sessionPtr).takeUnretainedValue() as! SessionState
    guard let json = usageJson(state.session.usage) else {
        errorOut?.pointee = createError("Failed to encode session usage", code: .unknown)
        return nil
    }
    return strdup(json)
}

// MARK: - Transcript Controls

/// Replaces the session transcript (Foundation Models 27).
@_cdecl("fm_session_set_transcript")
public func fm_session_set_transcript(
    _ sessionPtr: UnsafeMutableRawPointer,
    _ transcriptJson: UnsafePointer<CChar>,
    _ errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?
) -> Bool {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        errorOut?.pointee = createError(foundationModels27Requirement, code: .unsupportedPlatform)
        return false
    }

    let state = Unmanaged<AnyObject>.fromOpaque(sessionPtr).takeUnretainedValue() as! SessionState
    guard !state.session.isResponding else {
        errorOut?.pointee = createError(
            "Cannot replace the transcript while the session is responding",
            code: .invalidInput
        )
        return false
    }

    let jsonString = String(cString: transcriptJson)
    guard let jsonData = jsonString.data(using: .utf8) else {
        errorOut?.pointee = createError("Transcript JSON is not valid UTF-8", code: .invalidInput)
        return false
    }

    do {
        let transcript = try JSONDecoder().decode(Transcript.self, from: jsonData)
        state.session.transcript = transcript
        return true
    } catch {
        errorOut?.pointee = createError(
            "Failed to decode transcript: \(error.localizedDescription)",
            code: .invalidInput
        )
        return false
    }
}

/// Sets or clears the transcript error handling policy (Foundation Models 27).
/// `policy`: 0 = clear, 1 = revert transcript, 2 = preserve transcript.
@_cdecl("fm_session_set_transcript_error_policy")
public func fm_session_set_transcript_error_policy(
    _ sessionPtr: UnsafeMutableRawPointer,
    _ policy: Int32,
    _ errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?
) -> Bool {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        errorOut?.pointee = createError(foundationModels27Requirement, code: .unsupportedPlatform)
        return false
    }

    let state = Unmanaged<AnyObject>.fromOpaque(sessionPtr).takeUnretainedValue() as! SessionState
    switch policy {
    case 0:
        state.session.transcriptErrorHandlingPolicy = nil
    case 1:
        state.session.transcriptErrorHandlingPolicy = .revertTranscript
    case 2:
        state.session.transcriptErrorHandlingPolicy = .preserveTranscript
    default:
        errorOut?.pointee = createError(
            "Transcript error policy must be 0 (clear), 1 (revert), or 2 (preserve)",
            code: .invalidInput
        )
        return false
    }
    return true
}

// MARK: - Multimodal & Typed Data Attachments

private struct AttachmentDTO: Decodable {
    let kind: String
    let path: String?
    let bufferIndex: Int?
    let contentType: String?
    let orientation: UInt32?
    let label: String?
}

private struct PreparedAttachment: Sendable {
    enum Source: Sendable {
        case file(URL, orientation: CGImagePropertyOrientation?)
        case imageData(Data, orientation: CGImagePropertyOrientation?)
        case typedData(contentTypeUti: String, data: Data)
    }

    let source: Source
    let label: String?
}

private func parseOrientation(_ raw: UInt32?) throws -> CGImagePropertyOrientation? {
    guard let raw else { return nil }
    guard let orientation = CGImagePropertyOrientation(rawValue: raw) else {
        throw InvalidInputError(
            message: "Image orientation must be an EXIF value between 1 and 8, got \(raw)"
        )
    }
    return orientation
}

private func copyAttachmentBuffer(
    index: Int?,
    buffers: UnsafePointer<UnsafePointer<UInt8>?>?,
    bufferLens: UnsafePointer<UInt>?,
    bufferCount: Int32,
    kindLabel: String
) throws -> Data {
    guard let index,
          index >= 0,
          index < Int(bufferCount),
          let buffers,
          let bufferLens,
          let base = buffers[index]
    else {
        throw InvalidInputError(message: "\(kindLabel) attachment references an invalid buffer")
    }
    let count = Int(bufferLens[index])
    return count == 0 ? Data() : Data(bytes: base, count: count)
}

private func decodeAttachments(
    attachmentsJson: UnsafePointer<CChar>,
    buffers: UnsafePointer<UnsafePointer<UInt8>?>?,
    bufferLens: UnsafePointer<UInt>?,
    bufferCount: Int32
) throws -> [PreparedAttachment] {
    let attachmentsString = String(cString: attachmentsJson)
    guard let attachmentsData = attachmentsString.data(using: .utf8),
          let dtos = try? JSONDecoder().decode([AttachmentDTO].self, from: attachmentsData)
    else {
        throw InvalidInputError(message: "Invalid attachments JSON")
    }

    var inputs: [PreparedAttachment] = []
    for dto in dtos {
        let source: PreparedAttachment.Source
        switch dto.kind {
        case "file":
            guard let path = dto.path else {
                throw InvalidInputError(message: "File attachment is missing a path")
            }
            let orientation = try parseOrientation(dto.orientation)
            source = .file(URL(fileURLWithPath: path), orientation: orientation)
        case "data":
            let orientation = try parseOrientation(dto.orientation)
            let data = try copyAttachmentBuffer(
                index: dto.bufferIndex,
                buffers: buffers,
                bufferLens: bufferLens,
                bufferCount: bufferCount,
                kindLabel: "Data"
            )
            guard let imageSource = CGImageSourceCreateWithData(data as CFData, nil),
                  CGImageSourceGetCount(imageSource) > 0
            else {
                throw InvalidInputError(message: "Data attachment is not a decodable image")
            }
            source = .imageData(data, orientation: orientation)
        case "typedData":
            guard let contentType = dto.contentType, !contentType.isEmpty else {
                throw InvalidInputError(message: "Typed data attachment is missing contentType")
            }
            let data = try copyAttachmentBuffer(
                index: dto.bufferIndex,
                buffers: buffers,
                bufferLens: bufferLens,
                bufferCount: bufferCount,
                kindLabel: "Typed data"
            )
            source = .typedData(contentTypeUti: contentType, data: data)
        default:
            throw InvalidInputError(
                message: "Attachment kind must be \"file\", \"data\", or \"typedData\""
            )
        }
        inputs.append(PreparedAttachment(source: source, label: dto.label))
    }
    return inputs
}

@available(iOS 27.0, macOS 27.0, visionOS 27.0, *)
private func buildAttachmentPrompt(
    promptText: String,
    from inputs: [PreparedAttachment]
) throws -> Prompt {
    var parts: [Prompt] = [Prompt(promptText)]
    for input in inputs {
        switch input.source {
        case .file(let url, let orientation):
            var attachment = Attachment(imageURL: url, orientation: orientation)
            if let label = input.label {
                attachment = attachment.label(label)
            }
            parts.append(attachment.promptRepresentation)
        case .imageData(let data, let orientation):
            guard let source = CGImageSourceCreateWithData(data as CFData, nil),
                  let cgImage = CGImageSourceCreateImageAtIndex(source, 0, nil)
            else {
                throw InvalidInputError(message: "Data attachment is not a decodable image")
            }
            var attachment = Attachment(cgImage, orientation: orientation)
            if let label = input.label {
                attachment = attachment.label(label)
            }
            parts.append(attachment.promptRepresentation)
        case .typedData(let uti, let data):
            let part = try makeDataAttachmentPrompt(
                contentTypeUti: uti,
                data: data,
                label: input.label
            )
            parts.append(part)
        }
    }
    return Prompt(parts)
}

private func respondWithAttachments(
    sessionPtr: UnsafeMutableRawPointer,
    promptString: String,
    optionsJson: UnsafePointer<CChar>?,
    attachmentsJson: UnsafePointer<CChar>,
    buffers: UnsafePointer<UnsafePointer<UInt8>?>?,
    bufferLens: UnsafePointer<UInt>?,
    bufferCount: Int32,
    timeoutMs: UInt64?,
    errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?,
    transform: (String) -> String = { $0 }
) -> UnsafeMutablePointer<CChar>? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        errorOut?.pointee = createError(foundationModels27Requirement, code: .unsupportedPlatform)
        return nil
    }

    let state = Unmanaged<AnyObject>.fromOpaque(sessionPtr).takeUnretainedValue() as! SessionState
    let options = parseGenerationOptions(optionsJson)

    do {
        let attachmentInputs = try decodeAttachments(
            attachmentsJson: attachmentsJson,
            buffers: buffers,
            bufferLens: bufferLens,
            bufferCount: bufferCount
        )
        let operation: @Sendable () async throws -> (String, String?) = {
            let builtPrompt = try buildAttachmentPrompt(promptText: promptString, from: attachmentInputs)
            let response = try await state.session.respond(to: builtPrompt, options: options)
            return (response.content, responseUsageJson(response))
        }
        let (content, usageJson) = if let timeoutMs {
            try AsyncWaiter.wait(session: state, timeoutMs: timeoutMs, operation)
        } else {
            try AsyncWaiter.wait(session: state, operation)
        }
        state.setLastResponseUsage(usageJson)
        return strdup(transform(content))
    } catch {
        errorOut?.pointee = createGenerationErrorFromException(error)
        return nil
    }
}

/// Sends a prompt with attachments and blocks until the response is
/// ready (Foundation Models 27 multimodal prompting).
@_cdecl("fm_session_respond_with_attachments")
public func fm_session_respond_with_attachments(
    _ sessionPtr: UnsafeMutableRawPointer,
    _ prompt: UnsafePointer<CChar>,
    _ optionsJson: UnsafePointer<CChar>?,
    _ attachmentsJson: UnsafePointer<CChar>,
    _ buffers: UnsafePointer<UnsafePointer<UInt8>?>?,
    _ bufferLens: UnsafePointer<UInt>?,
    _ bufferCount: Int32,
    _ errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?
) -> UnsafeMutablePointer<CChar>? {
    respondWithAttachments(
        sessionPtr: sessionPtr,
        promptString: String(cString: prompt),
        optionsJson: optionsJson,
        attachmentsJson: attachmentsJson,
        buffers: buffers,
        bufferLens: bufferLens,
        bufferCount: bufferCount,
        timeoutMs: nil,
        errorOut: errorOut
    )
}

/// Sends a prompt with attachments and waits up to `timeoutMs` milliseconds.
@_cdecl("fm_session_respond_with_attachments_timeout")
public func fm_session_respond_with_attachments_timeout(
    _ sessionPtr: UnsafeMutableRawPointer,
    _ prompt: UnsafePointer<CChar>,
    _ optionsJson: UnsafePointer<CChar>?,
    _ attachmentsJson: UnsafePointer<CChar>,
    _ buffers: UnsafePointer<UnsafePointer<UInt8>?>?,
    _ bufferLens: UnsafePointer<UInt>?,
    _ bufferCount: Int32,
    _ timeoutMs: UInt64,
    _ errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?
) -> UnsafeMutablePointer<CChar>? {
    respondWithAttachments(
        sessionPtr: sessionPtr,
        promptString: String(cString: prompt),
        optionsJson: optionsJson,
        attachmentsJson: attachmentsJson,
        buffers: buffers,
        bufferLens: bufferLens,
        bufferCount: bufferCount,
        timeoutMs: timeoutMs,
        errorOut: errorOut
    )
}

/// Sends a prompt with attachments and returns a JSON response matching the schema.
@_cdecl("fm_session_respond_json_with_attachments")
public func fm_session_respond_json_with_attachments(
    _ sessionPtr: UnsafeMutableRawPointer,
    _ prompt: UnsafePointer<CChar>,
    _ schemaJson: UnsafePointer<CChar>,
    _ optionsJson: UnsafePointer<CChar>?,
    _ attachmentsJson: UnsafePointer<CChar>,
    _ buffers: UnsafePointer<UnsafePointer<UInt8>?>?,
    _ bufferLens: UnsafePointer<UInt>?,
    _ bufferCount: Int32,
    _ errorOut: UnsafeMutablePointer<UnsafeMutableRawPointer?>?
) -> UnsafeMutablePointer<CChar>? {
    respondWithAttachments(
        sessionPtr: sessionPtr,
        promptString: structuredPrompt(String(cString: prompt), schema: String(cString: schemaJson)),
        optionsJson: optionsJson,
        attachmentsJson: attachmentsJson,
        buffers: buffers,
        bufferLens: bufferLens,
        bufferCount: bufferCount,
        timeoutMs: nil,
        errorOut: errorOut,
        transform: extractJson(from:)
    )
}

/// Streams a response for a prompt with attachments (Foundation Models 27).
@_cdecl("fm_session_stream_with_attachments")
public func fm_session_stream_with_attachments(
    _ sessionPtr: UnsafeMutableRawPointer,
    _ prompt: UnsafePointer<CChar>,
    _ optionsJson: UnsafePointer<CChar>?,
    _ attachmentsJson: UnsafePointer<CChar>,
    _ buffers: UnsafePointer<UnsafePointer<UInt8>?>?,
    _ bufferLens: UnsafePointer<UInt>?,
    _ bufferCount: Int32,
    _ userData: UnsafeMutableRawPointer?,
    _ onChunk: @escaping StreamChunkCallbackFn,
    _ onDone: @escaping StreamDoneCallbackFn,
    _ onError: @escaping StreamErrorCallbackFn
) {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        foundationModels27Requirement.withCString { ptr in
            onError(userData, FFIErrorCode.unsupportedPlatform.rawValue, ptr)
        }
        return
    }

    let state = Unmanaged<AnyObject>.fromOpaque(sessionPtr).takeUnretainedValue() as! SessionState
    let options = parseGenerationOptions(optionsJson)

    let builtPrompt: Prompt
    do {
        let attachmentInputs = try decodeAttachments(
            attachmentsJson: attachmentsJson,
            buffers: buffers,
            bufferLens: bufferLens,
            bufferCount: bufferCount
        )
        builtPrompt = try buildAttachmentPrompt(
            promptText: String(cString: prompt),
            from: attachmentInputs
        )
    } catch {
        let (code, message) = classifyStreamError(error)
        message.withCString { ptr in
            onError(userData, code, ptr)
        }
        return
    }

    let callbacks = StreamCallbackContext(
        userData: userData,
        onChunk: onChunk,
        onDone: onDone,
        onError: onError
    )
    runIncrementalTextStream(
        state: state,
        callbacks: callbacks,
        queueLabel: "fm.ffi.callbacks.attachments"
    ) {
        state.session.streamResponse(to: builtPrompt, options: options)
    }
}
