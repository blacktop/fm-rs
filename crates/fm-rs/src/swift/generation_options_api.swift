import FoundationModels

/// Creates generation options with the nondeprecated Xcode 27 spelling.
func makeGenerationOptions(
    samplingMode: GenerationOptions.SamplingMode?,
    temperature: Double?,
    maximumResponseTokens: UInt32?,
    toolCallingMode: String?
) -> GenerationOptions {
    var options = GenerationOptions(
        samplingMode: samplingMode,
        temperature: temperature,
        maximumResponseTokens: maximumResponseTokens.map(Int.init)
    )
    if #available(iOS 27.0, macOS 27.0, visionOS 27.0, *) {
        switch toolCallingMode {
        case "allowed":
            options.toolCallingMode = .allowed
        case "required":
            options.toolCallingMode = .required
        case "disallowed":
            options.toolCallingMode = .disallowed
        default:
            break
        }
    }
    return options
}
