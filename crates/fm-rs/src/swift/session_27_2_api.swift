// Foundation Models 27.2+ APIs (generic data attachments and UTType support queries).
// Selected by build.rs when the build SDK is 27.2 or newer;
// session_27_2_fallback.swift preserves the internal interface on older SDKs.

import Foundation
import FoundationModels
import UniformTypeIdentifiers

private let foundationModels272Requirement =
    "This API requires macOS 27.2, iOS 27.2, visionOS 27.2, or later"

private func parseUTType(_ uti: String) throws -> UTType {
    guard let utType = UTType(uti) else {
        throw InvalidInputError(message: "Invalid UTType identifier '\(uti)'")
    }
    return utType
}

@available(iOS 27.2, macOS 27.2, visionOS 27.2, *)
private struct RawDataAttachment: DataAttachmentRepresentable {
    let contentType: UTType
    let content: Data

    init(contentType: UTType, content: Data) {
        self.contentType = contentType
        self.content = content
    }

    init(_ attachment: Transcript.DataAttachment) throws {
        self.contentType = attachment.contentType
        self.content = attachment.content
    }

    var transcriptRepresentation: Transcript.DataAttachment {
        Transcript.DataAttachment(contentType: contentType, content: content)
    }
}

/// Converts a generic UTType data attachment into a `Prompt` segment (macOS/iOS 27.2+).
func makeDataAttachmentPrompt(
    contentTypeUti: String,
    data: Data,
    label: String?
) throws -> Prompt {
    guard #available(iOS 27.2, macOS 27.2, visionOS 27.2, *) else {
        throw UnsupportedPlatformError(message: foundationModels272Requirement)
    }
    let utType = try parseUTType(contentTypeUti)
    var attachment = Attachment(RawDataAttachment(contentType: utType, content: data))
    if let label {
        attachment = attachment.label(label)
    }
    return attachment.promptRepresentation
}

/// Builds a handler that queries `LanguageModel.supportsDataAttachmentType(_:)` (27.2+).
@available(iOS 27.0, macOS 27.0, visionOS 27.0, *)
func languageModelSupportsDataAttachmentTypeHandler<M: LanguageModel>(
    _ model: M
) -> ((String) throws -> Bool)? {
    { uti in
        guard #available(iOS 27.2, macOS 27.2, visionOS 27.2, *) else {
            throw UnsupportedPlatformError(message: foundationModels272Requirement)
        }
        let utType = try parseUTType(uti)
        return try AsyncWaiter.wait {
            try await model.supportsDataAttachmentType(utType)
        }
    }
}

/// Builds a handler that queries `LanguageModel.supportsDataEntryType(_:)` (27.2+).
@available(iOS 27.0, macOS 27.0, visionOS 27.0, *)
func languageModelSupportsDataEntryTypeHandler<M: LanguageModel>(
    _ model: M
) -> ((String) throws -> Bool)? {
    { uti in
        guard #available(iOS 27.2, macOS 27.2, visionOS 27.2, *) else {
            throw UnsupportedPlatformError(message: foundationModels272Requirement)
        }
        let utType = try parseUTType(uti)
        return try AsyncWaiter.wait {
            try await model.supportsDataEntryType(utType)
        }
    }
}

/// Bridges `SystemLanguageModel.supportsDataAttachmentType(_:)` on 27.2+ SDKs.
func systemModelSupportsDataAttachmentTypeHandler(
    _ model: SystemLanguageModel
) -> ((String) throws -> Bool)? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        return nil
    }
    return languageModelSupportsDataAttachmentTypeHandler(model)
}

/// Bridges `SystemLanguageModel.supportsDataEntryType(_:)` on 27.2+ SDKs.
func systemModelSupportsDataEntryTypeHandler(
    _ model: SystemLanguageModel
) -> ((String) throws -> Bool)? {
    guard #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) else {
        return nil
    }
    return languageModelSupportsDataEntryTypeHandler(model)
}
