import FoundationModels

/// Creates generation options using the Foundation Models 26 SDK spelling.
/// Pre-27 SDKs have no tool-calling mode; the option is ignored.
func makeGenerationOptions(
    samplingMode: GenerationOptions.SamplingMode?,
    temperature: Double?,
    maximumResponseTokens: UInt32?,
    toolCallingMode: String?
) -> GenerationOptions {
    _ = toolCallingMode
    return GenerationOptions(
        sampling: samplingMode,
        temperature: temperature,
        maximumResponseTokens: maximumResponseTokens.map(Int.init)
    )
}
