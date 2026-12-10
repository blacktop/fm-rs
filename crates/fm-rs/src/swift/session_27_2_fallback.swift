// SDK fallback for Foundation Models 27.2+ APIs.
// Selected by build.rs when the build SDK is older than 27.2.

import Foundation
import FoundationModels

private let foundationModels272SdkRequirement =
    "This API requires the macOS/iOS 27.2 SDK and a host running version 27.2 or later"

/// SDK fallback: pre-27.2 SDKs have no `DataAttachmentRepresentable`.
func makeDataAttachmentPrompt(
    contentTypeUti: String,
    data: Data,
    label: String?
) throws -> Prompt {
    _ = contentTypeUti
    _ = data
    _ = label
    throw UnsupportedPlatformError(message: foundationModels272SdkRequirement)
}

/// SDK fallback: pre-27.2 SDKs have no `supportsDataAttachmentType(_:)`.
func systemModelSupportsDataAttachmentTypeHandler(
    _ model: SystemLanguageModel
) -> ((String) throws -> Bool)? {
    _ = model
    return nil
}

/// SDK fallback: pre-27.2 SDKs have no `supportsDataEntryType(_:)`.
func systemModelSupportsDataEntryTypeHandler(
    _ model: SystemLanguageModel
) -> ((String) throws -> Bool)? {
    _ = model
    return nil
}

@available(iOS 27.0, macOS 27.0, visionOS 27.0, *)
func languageModelSupportsDataAttachmentTypeHandler<M>(
    _ model: M
) -> ((String) throws -> Bool)? {
    _ = model
    return nil
}

@available(iOS 27.0, macOS 27.0, visionOS 27.0, *)
func languageModelSupportsDataEntryTypeHandler<M>(
    _ model: M
) -> ((String) throws -> Bool)? {
    _ = model
    return nil
}
