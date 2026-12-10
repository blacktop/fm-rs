"""Type stubs for the fm module (Apple FoundationModels.framework bindings)."""

from __future__ import annotations
from typing import Any, Callable, Literal, Optional
from enum import Enum

__version__: str
DEFAULT_CONTEXT_TOKENS: int

# Exceptions

class FmError(Exception):
    """Base exception for FoundationModels errors."""
    ...

class ModelNotAvailableError(FmError):
    """Model is not available on this device."""
    ...

class DeviceNotEligibleError(FmError):
    """Device is not eligible for Apple Intelligence."""
    ...

class AppleIntelligenceNotEnabledError(FmError):
    """Apple Intelligence is not enabled in system settings."""
    ...

class ModelNotReadyError(FmError):
    """Model is not ready (downloading or other system reasons)."""
    ...

class GenerationError(FmError):
    """Error during model generation."""
    ...

class ToolCallError(FmError):
    """Error during tool invocation."""
    ...

class UnsupportedPlatformError(FmError):
    """The requested API requires a newer Apple platform or SDK."""
    ...

class NetworkFailureError(FmError):
    """A Private Cloud Compute request failed due to a network error."""
    ...

class QuotaLimitReachedError(FmError):
    """The Private Cloud Compute quota is exhausted until it resets."""
    ...

class ServiceUnavailableError(FmError):
    """Private Cloud Compute is temporarily unable to serve requests."""
    ...

class ContextSizeExceededError(FmError):
    """The request exceeded the model's context window."""
    ...

class RateLimitedError(FmError):
    """The request was rate limited; retry later."""
    ...

class GuardrailViolationError(FmError):
    """The request or response was blocked by a safety guardrail."""
    ...

class RefusalError(FmError):
    """The model declined to answer the request."""
    ...

class UnsupportedCapabilityError(FmError):
    """The request uses a capability this model does not support."""
    ...

class UnsupportedTranscriptContentError(FmError):
    """The transcript contains content this model cannot process."""
    ...

class UnsupportedGenerationGuideError(FmError):
    """The generation guide or schema is not supported by this model."""
    ...

class UnsupportedLanguageOrLocaleError(FmError):
    """The request language or locale is not supported by this model."""
    ...

class AssetsUnavailableError(FmError):
    """The on-device model assets are unavailable (e.g. not yet downloaded)."""
    ...

class ConcurrentRequestsError(FmError):
    """The session is already responding to another request."""
    ...

class JsonError(FmError):
    """JSON serialization/deserialization error."""
    ...

# Enums

class Sampling(Enum):
    """Sampling strategy for token generation."""
    Greedy = ...
    Random = ...

class ModelAvailability(Enum):
    """Represents the availability status of a FoundationModel."""
    Available = ...
    DeviceNotEligible = ...
    AppleIntelligenceNotEnabled = ...
    ModelNotReady = ...
    Unknown = ...

# Classes

class GenerationOptions:
    """Options that control how the model generates its response."""

    def __init__(
        self,
        *,
        temperature: Optional[float] = None,
        sampling: Optional[Sampling] = None,
        max_response_tokens: Optional[int] = None,
        top_k: Optional[int] = None,
        probability_threshold: Optional[float] = None,
        seed: Optional[int] = None,
        tool_calling_mode: Optional[Literal["allowed", "required", "disallowed"]] = None,
    ) -> None:
        """Creates a new GenerationOptions instance.

        Args:
            temperature: Temperature for sampling (0.0-2.0). Higher values produce more random outputs.
            sampling: Sampling strategy (Greedy or Random).
            max_response_tokens: Maximum number of tokens in the response.
            top_k: Top-k sampling cutoff (must be > 0).
            probability_threshold: Nucleus (top-p) sampling threshold in (0.0, 1.0].
            seed: Random seed for reproducible generation when using random sampling.
            tool_calling_mode: "allowed", "required", or "disallowed"
                (macOS/iOS 27+; ignored on older SDKs and runtimes).
        """
        ...

    @property
    def temperature(self) -> Optional[float]: ...
    @property
    def sampling(self) -> Optional[Sampling]: ...
    @property
    def max_response_tokens(self) -> Optional[int]: ...
    @property
    def top_k(self) -> Optional[int]: ...
    @property
    def probability_threshold(self) -> Optional[float]: ...
    @property
    def seed(self) -> Optional[int]: ...

class SessionUsage:
    """Exact token usage reported by Foundation Models 27."""

    @property
    def input_tokens(self) -> int: ...
    @property
    def cached_input_tokens(self) -> int: ...
    @property
    def output_tokens(self) -> int: ...
    @property
    def reasoning_tokens(self) -> int: ...
    def delta_since(self, earlier: SessionUsage) -> SessionUsage:
        """Returns the usage consumed since an earlier snapshot of this session.

        Raises:
            ValueError: If any counter went backwards.
        """
        ...

class Attachment:
    """An image or typed-data attachment for multimodal prompting (macOS/iOS 27+)."""

    @staticmethod
    def file(
        path: str,
        *,
        label: Optional[str] = None,
        orientation: Optional[int] = None,
    ) -> Attachment:
        """Creates an image attachment from a file path."""
        ...

    @staticmethod
    def image_bytes(
        data: bytes,
        *,
        label: Optional[str] = None,
        orientation: Optional[int] = None,
    ) -> Attachment:
        """Creates an image attachment from encoded image bytes (PNG, JPEG, HEIC, ...)."""
        ...

    @staticmethod
    def data(
        content_type: str,
        data: bytes,
        *,
        label: Optional[str] = None,
    ) -> Attachment:
        """Creates a generic typed-data attachment with a UTType identifier (macOS/iOS 27.2+)."""
        ...

class Response:
    """Response returned by the model."""

    @property
    def content(self) -> str:
        """Gets the text content of the response."""
        ...

    @property
    def usage(self) -> Optional[SessionUsage]:
        """Exact token usage for this response (macOS/iOS 27+), or None."""
        ...

    def __str__(self) -> str: ...
    def __len__(self) -> int: ...

class ModelCapabilities:
    """Capabilities advertised by a Foundation Models 27+ model."""

    @property
    def vision(self) -> bool: ...
    @property
    def guided_generation(self) -> bool: ...
    @property
    def reasoning(self) -> bool: ...
    @property
    def tool_calling(self) -> bool: ...

class ModelVariant:
    """Variant metadata for the on-device SystemLanguageModel (macOS/iOS 27+)."""

    @property
    def display_name(self) -> str: ...
    @property
    def kind(self) -> Literal["core3", "core_advanced3", "unknown"]: ...

class SystemLanguageModel:
    """The system language model provided by Apple Intelligence."""

    def __init__(
        self,
        *,
        use_case: Optional[Literal["general", "content_tagging"]] = None,
        guardrails: Optional[
            Literal["default", "permissive_content_transformations"]
        ] = None,
    ) -> None:
        """Creates a system language model.

        Raises:
            ModelNotAvailableError: If the model cannot be created.
        """
        ...

    @property
    def is_available(self) -> bool:
        """Returns True if the model is available and ready to use."""
        ...

    @property
    def availability(self) -> ModelAvailability:
        """Gets the current availability status of the model."""
        ...

    def context_size(self) -> int:
        """Returns the model context window size in tokens (26.4+ build SDK).

        Raises:
            UnsupportedPlatformError: If the build SDK cannot report a size.
        """
        ...

    def capabilities(self) -> ModelCapabilities:
        """Returns the capabilities advertised by this model (macOS/iOS 27+)."""
        ...

    def variant(self) -> ModelVariant:
        """Returns the active on-device model variant (macOS/iOS 27+)."""
        ...

    def supports_locale(self, locale_identifier: str) -> bool:
        """Checks whether the model supports the given locale identifier."""
        ...

    def supported_languages(self) -> list[str]:
        """Returns the sorted BCP-47 language identifiers supported by this model."""
        ...

    def supports_data_attachment_type(self, uti: str) -> bool:
        """Checks whether the model supports attaching raw data of the given UTType (macOS/iOS 27.2+)."""
        ...

    def supports_data_entry_type(self, uti: str) -> bool:
        """Checks whether the model supports transcript data entries of the given UTType (macOS/iOS 27.2+)."""
        ...

    def ensure_available(self) -> None:
        """Returns an error if the model is unavailable.

        Raises:
            DeviceNotEligibleError: If device is not eligible.
            AppleIntelligenceNotEnabledError: If Apple Intelligence is not enabled.
            ModelNotReadyError: If model is not ready.
            ModelNotAvailableError: If unavailable for unknown reason.
        """
        ...

class Session:
    """A session that interacts with a language model."""

    def __init__(
        self,
        model: SystemLanguageModel,
        *,
        instructions: Optional[str] = None,
        tools: Optional[list[Any]] = None,
        system_tools: Optional[
            list[
                Literal[
                    "ocr",
                    "barcode_reader",
                    "spotlight_search",
                    "spotlight_search_compact",
                ]
            ]
        ] = None,
    ) -> None:
        """Creates a new session with the given model.

        Args:
            model: The SystemLanguageModel to use.
            instructions: Optional instructions that define the model's behavior and role.
            tools: Optional list of tool objects. Each tool must have name, description,
                   arguments_schema attributes and a call(args) method.
            system_tools: Optional list of built-in Apple tool names (macOS/iOS 27+).

        Raises:
            FmError: If session creation fails.
            UnsupportedPlatformError: If system_tools are requested on a
                pre-27 build SDK or runtime.
        """
        ...

    def respond_with_attachments(
        self,
        prompt: str,
        attachments: list[Attachment],
        options: Optional[GenerationOptions] = None,
    ) -> Response:
        """Sends a prompt with image or typed-data attachments (macOS/iOS 27+).

        Raises:
            UnsupportedPlatformError: On pre-27 build SDKs or runtimes.
            UnsupportedCapabilityError: If the model cannot process images.
        """
        ...

    def stream_response_with_attachments(
        self,
        prompt: str,
        attachments: list[Attachment],
        on_chunk: Callable[[str], None],
        options: Optional[GenerationOptions] = None,
    ) -> None:
        """Sends a prompt with attachments and streams incremental text deltas (macOS/iOS 27+)."""
        ...

    def respond_structured_with_attachments(
        self,
        prompt: str,
        attachments: list[Attachment],
        schema: dict[str, Any],
        options: Optional[GenerationOptions] = None,
    ) -> dict[str, Any]:
        """Sends a prompt with attachments and returns a parsed structured JSON dict (macOS/iOS 27+)."""
        ...

    def last_response_usage(self) -> Optional[SessionUsage]:
        """Returns exact token usage recorded for the most recent completed response (macOS/iOS 27+)."""
        ...

    def usage(self) -> SessionUsage:
        """Returns exact cumulative token usage for this session (macOS/iOS 27+).

        Raises:
            UnsupportedPlatformError: On pre-27 build SDKs or runtimes.
        """
        ...

    def set_transcript(self, transcript_json: str) -> None:
        """Replaces this session's transcript (macOS/iOS 27+).

        Raises:
            UnsupportedPlatformError: On pre-27 build SDKs or runtimes.
            ValueError: If the transcript is malformed or the session is responding.
        """
        ...

    def set_transcript_error_handling_policy(
        self, policy: Optional[Literal["revert", "preserve"]]
    ) -> None:
        """Sets or clears the transcript error handling policy (macOS/iOS 27+).

        Raises:
            UnsupportedPlatformError: On pre-27 build SDKs or runtimes.
        """
        ...

    @staticmethod
    def from_transcript(model: SystemLanguageModel, transcript_json: str) -> Session:
        """Creates a session from a transcript JSON string.

        Args:
            model: The SystemLanguageModel to use.
            transcript_json: JSON string of the conversation transcript.

        Returns:
            A session restored from the transcript.
        """
        ...

    def respond(
        self,
        prompt: str,
        options: Optional[GenerationOptions] = None,
    ) -> Response:
        """Sends a prompt and waits for the complete response.

        Args:
            prompt: The text prompt to send.
            options: Optional generation options.

        Returns:
            The model's response.

        Raises:
            GenerationError: If generation fails.
        """
        ...

    def respond_with_timeout(
        self,
        prompt: str,
        timeout_secs: float,
        options: Optional[GenerationOptions] = None,
    ) -> Response:
        """Sends a prompt and waits for the complete response, with a timeout.

        Args:
            prompt: The text prompt to send.
            timeout_secs: Timeout in seconds.
            options: Optional generation options.

        Returns:
            The model's response.

        Raises:
            TimeoutError: If the operation times out.
            GenerationError: If generation fails.
        """
        ...

    def stream_response(
        self,
        prompt: str,
        on_chunk: Callable[[str], None],
        options: Optional[GenerationOptions] = None,
    ) -> None:
        """Sends a prompt and streams the response.

        Each callback value is an incremental text delta. Concatenating all
        callback values yields the complete response.

        Args:
            prompt: The text prompt to send.
            on_chunk: A callable that receives each text chunk.
            options: Optional generation options.

        Raises:
            GenerationError: If streaming fails or is cancelled.
        """
        ...

    def respond_structured(
        self,
        prompt: str,
        schema: dict[str, Any],
        options: Optional[GenerationOptions] = None,
    ) -> dict[str, Any]:
        """Sends a prompt and returns a structured JSON response.

        Args:
            prompt: The text prompt to send.
            schema: A JSON Schema dict describing the expected output format.
            options: Optional generation options.

        Returns:
            The parsed JSON response as a Python dict.

        Raises:
            GenerationError: If generation fails.
            JsonError: If JSON parsing fails.
        """
        ...

    def respond_json(
        self,
        prompt: str,
        schema: dict[str, Any],
        options: Optional[GenerationOptions] = None,
    ) -> str:
        """Sends a prompt and returns a raw JSON string response.

        Args:
            prompt: The text prompt to send.
            schema: A JSON Schema dict describing the expected output format.
            options: Optional generation options.

        Returns:
            The raw JSON string response.

        Raises:
            GenerationError: If generation fails.
        """
        ...

    def stream_json(
        self,
        prompt: str,
        schema: dict[str, Any],
        on_chunk: Callable[[str], None],
        options: Optional[GenerationOptions] = None,
    ) -> None:
        """Streams a structured JSON response.

        Each callback value is the cumulative partial JSON generated so far,
        not an incremental delta.

        Args:
            prompt: The text prompt to send.
            schema: A JSON Schema dict describing the expected output format.
            on_chunk: A callable that receives each JSON chunk.
            options: Optional generation options.

        Raises:
            GenerationError: If streaming fails or is cancelled.
        """
        ...

    def cancel(self) -> None:
        """Cancels an ongoing stream operation."""
        ...

    @property
    def is_responding(self) -> bool:
        """Returns True if the session is currently generating a response."""
        ...

    @property
    def transcript_json(self) -> str:
        """Gets the session transcript as a JSON string."""
        ...

    def context_usage(self, limit: ContextLimit) -> ContextUsage:
        """Estimates current context usage based on the session transcript.

        Args:
            limit: The context limit configuration.

        Returns:
            The estimated context usage.
        """
        ...

    def prewarm(self, prompt_prefix: Optional[str] = None) -> None:
        """Prewarms the model with an optional prompt prefix.

        Args:
            prompt_prefix: Optional text to prewarm with.
        """
        ...

class ToolOutput:
    """Output returned by a tool invocation."""

    content: str

    def __init__(self, content: str) -> None:
        """Creates a new tool output with the given content."""
        ...

class ContextLimit:
    """Configuration for estimating context usage."""

    def __init__(
        self,
        max_tokens: int,
        *,
        reserved_response_tokens: int = 0,
        chars_per_token: int = 4,
    ) -> None:
        """Creates a new context limit with a max token budget.

        Args:
            max_tokens: Maximum tokens available in the session context window.
            reserved_response_tokens: Tokens reserved for the model's next response.
            chars_per_token: Estimated characters per token (English ~3-4, CJK ~1).
        """
        ...

    @staticmethod
    def default_on_device() -> ContextLimit:
        """Creates a default configuration for on-device models.

        Returns:
            Default limit with 4096 tokens, 512 reserved.
        """
        ...

    @property
    def max_tokens(self) -> int: ...
    @property
    def reserved_response_tokens(self) -> int: ...
    @property
    def chars_per_token(self) -> int: ...

class ContextUsage:
    """Estimated context usage for a session."""

    estimated_tokens: int
    max_tokens: int
    reserved_response_tokens: int
    available_tokens: int
    utilization: float
    over_limit: bool

class Schema:
    """A fluent JSON Schema builder for structured generation."""

    def __init__(self) -> None:
        """Creates a new empty schema."""
        ...

    @staticmethod
    def string() -> Schema:
        """Creates a string schema."""
        ...

    @staticmethod
    def integer() -> Schema:
        """Creates an integer schema."""
        ...

    @staticmethod
    def number() -> Schema:
        """Creates a number schema."""
        ...

    @staticmethod
    def boolean() -> Schema:
        """Creates a boolean schema."""
        ...

    @staticmethod
    def null() -> Schema:
        """Creates a null schema."""
        ...

    @staticmethod
    def object() -> Schema:
        """Creates an object schema."""
        ...

    @staticmethod
    def array(items: Optional[Schema] = None) -> Schema:
        """Creates an array schema.

        Args:
            items: Optional schema for array items.
        """
        ...

    def property(
        self,
        name: str,
        schema: Schema,
        *,
        required: bool = False,
    ) -> Schema:
        """Adds a property to an object schema.

        Args:
            name: Property name.
            schema: Property schema.
            required: Whether the property is required.

        Returns:
            Self for chaining.
        """
        ...

    def description(self, description: str) -> Schema:
        """Sets a description for this schema."""
        ...

    def minimum(self, value: float) -> Schema:
        """Sets the minimum value for a number/integer schema."""
        ...

    def maximum(self, value: float) -> Schema:
        """Sets the maximum value for a number/integer schema."""
        ...

    def min_length(self, value: int) -> Schema:
        """Sets the minimum length for a string schema."""
        ...

    def max_length(self, value: int) -> Schema:
        """Sets the maximum length for a string schema."""
        ...

    def pattern(self, pattern: str) -> Schema:
        """Sets a regex pattern for a string schema."""
        ...

    def enum_(self, values: list[str]) -> Schema:
        """Sets allowed enum values."""
        ...

    def default(self, value: str) -> Schema:
        """Sets the default value."""
        ...

    def min_items(self, value: int) -> Schema:
        """Sets the minimum number of items for an array schema."""
        ...

    def max_items(self, value: int) -> Schema:
        """Sets the maximum number of items for an array schema."""
        ...

    def unique_items(self, value: bool) -> Schema:
        """Sets whether array items must be unique."""
        ...

    def no_additional_properties(self) -> Schema:
        """Disallows additional properties in an object schema."""
        ...

    def to_dict(self) -> dict[str, Any]:
        """Converts the schema to a Python dict."""
        ...

    def to_json(self) -> str:
        """Converts the schema to a JSON string."""
        ...

# Functions

def estimate_tokens(text: str, chars_per_token: int = 4) -> int:
    """Estimates tokens based on a characters-per-token heuristic.

    Args:
        text: The text to estimate tokens for.
        chars_per_token: Estimated characters per token (default: 4).

    Returns:
        Estimated number of tokens.
    """
    ...

def context_usage_from_transcript(
    transcript_json: str,
    limit: ContextLimit,
) -> ContextUsage:
    """Estimates token usage for a session transcript JSON.

    Args:
        transcript_json: The transcript JSON string.
        limit: The context limit configuration.

    Returns:
        The estimated context usage.
    """
    ...

def transcript_to_text(transcript_json: str) -> str:
    """Extracts readable text from transcript JSON.

    Args:
        transcript_json: The transcript JSON string.

    Returns:
        The extracted text.
    """
    ...

def compact_transcript(
    model: SystemLanguageModel,
    transcript_json: str,
    *,
    chunk_tokens: int = 800,
    max_summary_tokens: int = 400,
) -> str:
    """Compacts a transcript into a summary using the on-device model.

    Args:
        model: The SystemLanguageModel to use.
        transcript_json: The transcript JSON string to compact.
        chunk_tokens: Estimated tokens per chunk (default: 800).
        max_summary_tokens: Maximum tokens for the summary (default: 400).

    Returns:
        The compacted summary.
    """
    ...
