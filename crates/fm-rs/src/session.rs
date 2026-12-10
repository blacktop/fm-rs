//! Session management for `FoundationModels`.
//!
//! A session maintains conversation context between requests.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::DropGuard;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::context::{ContextLimit, ContextUsage, context_usage_from_transcript};
use crate::error::{Error, Result};
use crate::ffi::{self, SwiftPtr};
use crate::model::{
    LanguageModel, error_from_parts, error_from_swift, take_swift_json, take_swift_string_lossy,
};
use crate::options::{GenerationOptions, ReasoningLevel};
use crate::tool::{Tool, ToolResult, tools_to_json};

/// Type alias for the tool map used in sessions.
type ToolMapInner = HashMap<String, Arc<dyn Tool>>;

/// Callback data shared between the session and tool callbacks.
///
/// Lifetime is reference-counted from both sides: the `Session` holds one
/// strong reference and Swift's `ToolDispatcher` holds another. Any in-flight
/// callback runs inside a dispatcher method, so ARC keeps this alive for the
/// duration of every callback — no additional handshake is needed.
struct ToolCallbackData {
    tools: Mutex<ToolMapInner>,
}

/// Release the [`ToolCallbackData`] strong reference handed to Swift.
///
/// `Session::create_internal` gives Swift ownership of one `Arc` clone via
/// `Arc::into_raw`, so something has to give it back. `ToolDispatcher.deinit`
/// calls this when the dispatcher is deallocated.
///
/// # Safety
///
/// `user_data` must be null, or a pointer from `Arc::into_raw` on an
/// `Arc<ToolCallbackData>` that has not already been reclaimed. Swift calls
/// this exactly once per dispatcher, from `deinit`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fm_rust_tool_data_free(user_data: *mut c_void) {
    if user_data.is_null() {
        return;
    }
    // Drops the dispatcher's strong reference — the only one on the success
    // path — freeing the allocation and every `Arc<dyn Tool>` in its map.
    // A user tool's Drop may panic; catch it rather than unwinding into
    // Swift's deinit, which would abort the process.
    let data = unsafe { Arc::from_raw(user_data as *const ToolCallbackData) };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || drop(data)));
}

/// Response returned by the model.
#[derive(Debug, Clone)]
pub struct Response {
    content: String,
    usage: Option<SessionUsage>,
}

impl Response {
    /// Creates a response, optionally carrying per-response token usage.
    pub(crate) fn with_usage(content: String, usage: Option<SessionUsage>) -> Self {
        Self { content, usage }
    }

    /// Returns exact token usage for this response (Foundation Models 27).
    ///
    /// `None` on pre-27 build SDKs or runtimes, or when the framework did
    /// not report usage for this response.
    pub fn usage(&self) -> Option<SessionUsage> {
        self.usage
    }

    /// Gets the text content of the response.
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Converts the response into its text content.
    pub fn into_content(self) -> String {
        self.content
    }
}

impl AsRef<str> for Response {
    fn as_ref(&self) -> &str {
        &self.content
    }
}

impl std::fmt::Display for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.content)
    }
}

/// A session that interacts with a language model.
///
/// A session maintains state between requests, allowing for multi-turn conversations.
/// You can reuse the same session for multiple prompts or create a new one each time.
///
/// Dropping a session requests cooperative cancellation. A Rust tool callback
/// that is already queued or running may continue until it returns; its
/// dispatcher-owned callback context remains valid for that duration.
///
/// # Example
///
/// ```rust,no_run
/// use fm_rs::{Session, SystemLanguageModel, GenerationOptions};
///
/// let model = SystemLanguageModel::new()?;
/// let session = Session::new(&model)?;
///
/// let response = session.respond("Hello!", &GenerationOptions::default())?;
/// println!("{}", response.content());
/// # Ok::<(), fm_rs::Error>(())
/// ```
pub struct Session {
    ptr: NonNull<c_void>,
}

/// Apple's built-in system tools for sessions (Foundation Models 27).
///
/// These tools run inside the framework; unlike [`Tool`] implementations,
/// they never call back into Rust. All use Apple's default configuration.
///
/// For reliable image-tool invocation, assign attachments a label with
/// [`Attachment::with_label`] and reference that exact label in the prompt.
/// Without an explicit label, the model may request an image label that does
/// not exist and the tool call fails.
///
/// ```rust,no_run
/// use fm_rs::{Attachment, GenerationOptions, Session, SystemLanguageModel, SystemTool};
///
/// let model = SystemLanguageModel::new()?;
/// let session = Session::builder(&model)
///     .system_tool(SystemTool::BarcodeReader)
///     .build()?;
///
/// let response = session.respond_with_attachments(
///     "Read the barcode in the attached image labeled \"qr\" and report its payload.",
///     &[Attachment::file("qr.png").with_label("qr")],
///     &GenerationOptions::default(),
/// )?;
/// println!("{}", response.content());
/// # Ok::<(), fm_rs::Error>(())
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemTool {
    /// Vision text recognition over image attachments.
    ///
    /// Label attachments with [`Attachment::with_label`] and reference the
    /// label in the prompt (see the enum-level example).
    Ocr,
    /// Vision barcode and QR-code reading over image attachments.
    ///
    /// Label attachments with [`Attachment::with_label`] and reference the
    /// label in the prompt (see the enum-level example).
    BarcodeReader,
    /// Core Spotlight semantic search over the device index (complete structured guide).
    SpotlightSearch,
    /// Core Spotlight semantic search using Apple's compact guide format to
    /// reduce tool-schema token consumption on smaller context windows.
    SpotlightSearchCompact,
}

impl SystemTool {
    fn ffi_name(self) -> &'static str {
        match self {
            SystemTool::Ocr => "ocr",
            SystemTool::BarcodeReader => "barcodeReader",
            SystemTool::SpotlightSearch => "spotlightSearch",
            SystemTool::SpotlightSearchCompact => "spotlightSearchCompact",
        }
    }
}

/// Builder combining instructions, custom tools, and built-in system tools.
///
/// ```rust,no_run
/// use fm_rs::{Session, SystemLanguageModel, SystemTool};
///
/// let model = SystemLanguageModel::new()?;
/// let session = Session::builder(&model)
///     .instructions("Describe attached images and read any text in them.")
///     .system_tool(SystemTool::Ocr)
///     .build()?;
/// # Ok::<(), fm_rs::Error>(())
/// ```
pub struct SessionBuilder<'m, M: LanguageModel + ?Sized> {
    model: &'m M,
    instructions: Option<String>,
    tools: Vec<Arc<dyn Tool>>,
    system_tools: Vec<SystemTool>,
}

impl<M: LanguageModel + ?Sized> SessionBuilder<'_, M> {
    /// Sets the session instructions.
    #[must_use]
    pub fn instructions(mut self, instructions: impl Into<String>) -> Self {
        self.instructions = Some(instructions.into());
        self
    }

    /// Adds a Rust-implemented tool.
    #[must_use]
    pub fn tool(mut self, tool: Arc<dyn Tool>) -> Self {
        self.tools.push(tool);
        self
    }

    /// Adds a built-in system tool (Foundation Models 27).
    ///
    /// Session creation fails with [`crate::Error::UnsupportedPlatform`] on
    /// pre-27 build SDKs or runtimes.
    #[must_use]
    pub fn system_tool(mut self, tool: SystemTool) -> Self {
        self.system_tools.push(tool);
        self
    }

    /// Builds the session.
    pub fn build(self) -> Result<Session> {
        Session::create_internal(
            self.model,
            self.instructions.as_deref(),
            &self.tools,
            &self.system_tools,
        )
    }
}

impl Session {
    /// Creates a session builder for combining instructions, tools, and
    /// built-in system tools.
    pub fn builder<M: LanguageModel + ?Sized>(model: &M) -> SessionBuilder<'_, M> {
        SessionBuilder {
            model,
            instructions: None,
            tools: Vec::new(),
            system_tools: Vec::new(),
        }
    }

    /// Creates a new session with the given model.
    pub fn new<M: LanguageModel + ?Sized>(model: &M) -> Result<Self> {
        Self::create_internal(model, None, &[], &[])
    }

    /// Creates a new session with instructions.
    ///
    /// Instructions define the model's behavior and role.
    pub fn with_instructions<M: LanguageModel + ?Sized>(
        model: &M,
        instructions: &str,
    ) -> Result<Self> {
        Self::create_internal(model, Some(instructions), &[], &[])
    }

    /// Creates a new session with tools.
    ///
    /// Tools allow the model to call external functions during generation.
    pub fn with_tools<M: LanguageModel + ?Sized>(
        model: &M,
        tools: &[Arc<dyn Tool>],
    ) -> Result<Self> {
        Self::create_internal(model, None, tools, &[])
    }

    /// Creates a new session with both instructions and tools.
    pub fn with_instructions_and_tools<M: LanguageModel + ?Sized>(
        model: &M,
        instructions: &str,
        tools: &[Arc<dyn Tool>],
    ) -> Result<Self> {
        Self::create_internal(model, Some(instructions), tools, &[])
    }

    /// Creates a session from a transcript JSON string.
    ///
    /// This allows restoring a previous conversation.
    /// Note: Restored sessions do not have tools - use `with_tools` for new sessions.
    pub fn from_transcript<M: LanguageModel + ?Sized>(
        model: &M,
        transcript_json: &str,
    ) -> Result<Self> {
        let transcript_c = CString::new(transcript_json)?;
        let mut error: SwiftPtr = ptr::null_mut();

        let ptr = unsafe {
            ffi::fm_session_from_transcript(
                model.raw_model_ptr(),
                transcript_c.as_ptr(),
                &raw mut error,
            )
        };

        if !error.is_null() {
            return Err(error_from_swift(error));
        }

        NonNull::new(ptr).map(|ptr| Self { ptr }).ok_or_else(|| {
            Error::InternalError(
                "Session creation from transcript returned null without error. \
                 The transcript JSON may be malformed or incompatible."
                    .to_string(),
            )
        })
    }

    /// Internal helper to create a session.
    fn create_internal<M: LanguageModel + ?Sized>(
        model: &M,
        instructions: Option<&str>,
        tools: &[Arc<dyn Tool>],
        system_tools: &[SystemTool],
    ) -> Result<Self> {
        let instructions_c = instructions.map(CString::new).transpose()?;
        let instructions_ptr = instructions_c.as_ref().map_or(ptr::null(), |s| s.as_ptr());

        // Serialize built-in system tool names for FFI
        let system_tools_json = system_tools_json(system_tools)?;
        let system_tools_ptr = system_tools_json
            .as_ref()
            .map_or(ptr::null(), |s| s.as_ptr());

        // Build tool map and serialize for FFI
        let mut tool_map = HashMap::new();
        let tools_json = if tools.is_empty() {
            None
        } else {
            let tool_refs: Vec<&dyn Tool> = tools.iter().map(std::convert::AsRef::as_ref).collect();
            for tool in tools {
                // Key by the trimmed name: tools_to_json advertises trimmed
                // names, and Swift trims what the model produces before
                // dispatching.
                tool_map.insert(tool.name().trim().to_string(), Arc::clone(tool));
            }
            let json_str = tools_to_json(&tool_refs)?;
            Some(CString::new(json_str)?)
        };
        let tools_ptr = tools_json.as_ref().map_or(ptr::null(), |s| s.as_ptr());

        // Transfer one strong reference to Swift's ToolDispatcher, which
        // reclaims it in deinit via fm_rust_tool_data_free. Guard it with
        // DropGuard so any error or panic before Swift takes ownership
        // reclaims the Arc automatically.
        let user_data = if tools.is_empty() {
            ptr::null_mut()
        } else {
            Arc::into_raw(Arc::new(ToolCallbackData {
                tools: Mutex::new(tool_map),
            })) as *mut c_void
        };
        let user_data_guard = DropGuard::new(user_data, |ptr| {
            if !ptr.is_null() {
                // SAFETY: `ptr` came from `Arc::into_raw` above and Swift did
                // not take ownership because `fm_session_create` failed.
                unsafe {
                    drop(Arc::from_raw(ptr as *const ToolCallbackData));
                }
            }
        });

        let mut error: SwiftPtr = ptr::null_mut();

        let ptr = unsafe {
            ffi::fm_session_create(
                model.raw_model_ptr(),
                instructions_ptr,
                tools_ptr,
                system_tools_ptr,
                *user_data_guard,
                session_tool_callback,
                &raw mut error,
            )
        };

        if !error.is_null() {
            return Err(error_from_swift(error));
        }

        let ptr = NonNull::new(ptr).ok_or_else(|| {
            Error::InternalError(
                "Session creation returned null without error. \
                 Check model availability and instructions validity."
                    .to_string(),
            )
        })?;
        // Swift's ToolDispatcher now owns the Arc clone and will free it in deinit.
        DropGuard::dismiss(user_data_guard);
        Ok(Self { ptr })
    }

    /// Unwraps a Swift generation string response (`*mut c_char` + error pointer).
    ///
    /// # Safety
    ///
    /// `response_ptr` must be null or a caller-owned `strdup` allocation.
    unsafe fn finish_generation_string(
        response_ptr: *mut c_char,
        error: SwiftPtr,
        label: &str,
    ) -> Result<String> {
        if !error.is_null() {
            if !response_ptr.is_null() {
                // SAFETY: `response_ptr` is a non-null caller-owned `strdup` allocation.
                unsafe { ffi::fm_string_free(response_ptr) };
            }
            return Err(error_from_swift(error));
        }

        if response_ptr.is_null() {
            return Err(Error::GenerationError(format!("Received null {label}")));
        }

        // SAFETY: `response_ptr` is non-null and caller-owned.
        unsafe {
            take_swift_string(response_ptr, |e| {
                Error::GenerationError(format!("Invalid UTF-8 in {label}: {e}"))
            })
        }
    }

    /// Unwraps a Swift response string and attaches the latest response usage.
    ///
    /// # Safety
    ///
    /// `response_ptr` must be null or a caller-owned `strdup` allocation.
    unsafe fn finish_response(
        &self,
        response_ptr: *mut c_char,
        error: SwiftPtr,
        label: &str,
    ) -> Result<Response> {
        // SAFETY: forwarded from caller.
        let content = unsafe { Self::finish_generation_string(response_ptr, error, label) }?;
        Ok(Response::with_usage(
            content,
            self.fetch_last_response_usage(),
        ))
    }

    /// Runs a synchronous Swift streaming call with guarded `StreamState`.
    fn run_stream<F>(&self, on_chunk: F, invoke: impl FnOnce(*mut c_void)) -> Result<()>
    where
        F: FnMut(&str) + Send,
    {
        let state = Box::new(StreamState {
            session_ptr: self.ptr,
            on_chunk: Mutex::new(Box::new(on_chunk)),
            error: Mutex::new(None),
        });
        let state_ptr = Box::into_raw(state).cast::<c_void>();
        let state_guard = DropGuard::new(state_ptr, |ptr| {
            // SAFETY: `ptr` came from `Box::into_raw` above and Swift has returned.
            unsafe {
                drop(Box::from_raw(ptr.cast::<StreamState>()));
            }
        });

        invoke(*state_guard);

        let state_ptr = DropGuard::dismiss(state_guard);
        let state = unsafe { Box::from_raw(state_ptr.cast::<StreamState>()) };
        let error = state.error.lock().map_err(|_| Error::PoisonError)?;
        if let Some((code, message)) = error.as_ref() {
            return Err(error_from_parts(*code, message.clone()));
        }

        Ok(())
    }

    /// Sends a prompt and waits for the complete response.
    ///
    /// This method blocks until the model finishes generating.
    pub fn respond(&self, prompt: &str, options: &GenerationOptions) -> Result<Response> {
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;
        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                &raw mut error,
            )
        };

        unsafe { self.finish_response(response_ptr, error, "response") }
    }

    /// Sends a prompt with Foundation Models 27 extended reasoning.
    ///
    /// Extended reasoning is a Foundation Models 27 `ContextOptions` request.
    /// The framework decides whether the session's model honors the level;
    /// models without the capability report a typed error. On an older build
    /// SDK or runtime, this returns [`Error::UnsupportedPlatform`].
    pub fn respond_with_reasoning(
        &self,
        prompt: &str,
        options: &GenerationOptions,
        reasoning_level: ReasoningLevel,
    ) -> Result<Response> {
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;
        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond_with_reasoning(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                reasoning_level.as_ffi_code(),
                &raw mut error,
            )
        };

        unsafe { self.finish_response(response_ptr, error, "reasoning response") }
    }

    /// Sends a prompt with extended reasoning and waits up to `timeout`.
    ///
    /// If `timeout` is zero, this behaves like
    /// [`respond_with_reasoning`](Self::respond_with_reasoning).
    /// Positive sub-millisecond timeouts are rounded up to one millisecond.
    ///
    /// Timeout cancellation is cooperative: the abandoned generation may keep
    /// running in the background, in which case new requests report
    /// [`Error::ConcurrentRequests`] until it finishes, and an
    /// already-dispatched tool call may still run (side effects included)
    /// after this method has returned [`Error::Timeout`].
    pub fn respond_with_reasoning_timeout(
        &self,
        prompt: &str,
        options: &GenerationOptions,
        reasoning_level: ReasoningLevel,
        timeout: Duration,
    ) -> Result<Response> {
        if timeout.is_zero() {
            return self.respond_with_reasoning(prompt, options, reasoning_level);
        }

        let timeout_ms = timeout_millis(timeout)?;
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;
        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond_with_reasoning_timeout(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                reasoning_level.as_ffi_code(),
                timeout_ms,
                &raw mut error,
            )
        };

        unsafe { self.finish_response(response_ptr, error, "reasoning response") }
    }

    /// Sends a prompt with extended reasoning and streams incremental text deltas
    /// (Foundation Models 27+).
    ///
    /// On an older build SDK or runtime, this returns [`Error::UnsupportedPlatform`].
    /// After completion, [`last_response_usage`](Self::last_response_usage) exposes
    /// the per-response token usage reported by the stream snapshots.
    pub fn stream_response_with_reasoning<F>(
        &self,
        prompt: &str,
        options: &GenerationOptions,
        reasoning_level: ReasoningLevel,
        on_chunk: F,
    ) -> Result<()>
    where
        F: FnMut(&str) + Send,
    {
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;

        self.run_stream(on_chunk, |state_ptr| unsafe {
            ffi::fm_session_stream_with_reasoning(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                reasoning_level.as_ffi_code(),
                state_ptr,
                stream_chunk_callback,
                stream_done_callback,
                stream_error_callback,
            );
        })
    }

    /// Sends a prompt and waits for the complete response, with a timeout.
    ///
    /// If `timeout` is zero, this behaves like [`respond`](Self::respond).
    /// Positive sub-millisecond timeouts are rounded up to one millisecond.
    ///
    /// Timeout cancellation is cooperative: the abandoned generation may keep
    /// running in the background, in which case new requests report
    /// [`Error::ConcurrentRequests`] until it finishes, and an
    /// already-dispatched tool call may still run (side effects included)
    /// after this method has returned [`Error::Timeout`].
    pub fn respond_with_timeout(
        &self,
        prompt: &str,
        options: &GenerationOptions,
        timeout: Duration,
    ) -> Result<Response> {
        if timeout.is_zero() {
            return self.respond(prompt, options);
        }

        let timeout_ms = timeout_millis(timeout)?;
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;
        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond_with_timeout(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                timeout_ms,
                &raw mut error,
            )
        };

        unsafe { self.finish_response(response_ptr, error, "response") }
    }

    /// Sends a prompt and streams the response.
    ///
    /// The `on_chunk` callback is called for each text chunk as it arrives.
    /// Chunks are incremental: concatenating every chunk yields the full
    /// response. This method blocks until streaming is complete.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use fm_rs::{Session, SystemLanguageModel, GenerationOptions};
    ///
    /// let model = SystemLanguageModel::new()?;
    /// let session = Session::new(&model)?;
    ///
    /// session.stream_response("Tell me a story", &GenerationOptions::default(), |chunk| {
    ///     print!("{}", chunk);
    /// })?;
    /// # Ok::<(), fm_rs::Error>(())
    /// ```
    pub fn stream_response<F>(
        &self,
        prompt: &str,
        options: &GenerationOptions,
        on_chunk: F,
    ) -> Result<()>
    where
        F: FnMut(&str) + Send,
    {
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;

        self.run_stream(on_chunk, |state_ptr| unsafe {
            ffi::fm_session_stream(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                state_ptr,
                stream_chunk_callback,
                stream_done_callback,
                stream_error_callback,
            );
        })
    }

    /// Sends a prompt with image attachments and blocks until the response
    /// is ready (Foundation Models 27 multimodal prompting).
    ///
    /// The on-device model accepts images for description, extraction, and
    /// classification; the framework handles scaling and color conversion.
    /// With no attachments this behaves like [`respond`](Self::respond).
    /// Requires a 27 build SDK and runtime; otherwise returns
    /// [`Error::UnsupportedPlatform`]. Models without the image capability
    /// report [`Error::UnsupportedCapability`].
    pub fn respond_with_attachments(
        &self,
        prompt: &str,
        attachments: &[Attachment<'_>],
        options: &GenerationOptions,
    ) -> Result<Response> {
        if attachments.is_empty() {
            return self.respond(prompt, options);
        }

        let (specs_c, buffers, buffer_lens, buffer_count) = prepare_attachment_ffi(attachments)?;
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;
        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond_with_attachments(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                specs_c.as_ptr(),
                buffers.as_ptr(),
                buffer_lens.as_ptr(),
                buffer_count,
                &raw mut error,
            )
        };

        unsafe { self.finish_response(response_ptr, error, "multimodal response") }
    }

    /// Sends a prompt with attachments and waits up to `timeout` (Foundation Models 27+).
    ///
    /// If `timeout` is zero, this behaves like
    /// [`respond_with_attachments`](Self::respond_with_attachments).
    /// With no attachments, this behaves like
    /// [`respond_with_timeout`](Self::respond_with_timeout).
    pub fn respond_with_attachments_timeout(
        &self,
        prompt: &str,
        attachments: &[Attachment<'_>],
        options: &GenerationOptions,
        timeout: Duration,
    ) -> Result<Response> {
        if attachments.is_empty() {
            return self.respond_with_timeout(prompt, options, timeout);
        }
        if timeout.is_zero() {
            return self.respond_with_attachments(prompt, attachments, options);
        }

        let timeout_ms = timeout_millis(timeout)?;
        let (specs_c, buffers, buffer_lens, buffer_count) = prepare_attachment_ffi(attachments)?;
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;
        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond_with_attachments_timeout(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                specs_c.as_ptr(),
                buffers.as_ptr(),
                buffer_lens.as_ptr(),
                buffer_count,
                timeout_ms,
                &raw mut error,
            )
        };

        unsafe { self.finish_response(response_ptr, error, "multimodal response") }
    }

    /// Sends a prompt with attachments and streams incremental text deltas
    /// (Foundation Models 27+).
    ///
    /// With no attachments, this behaves like [`stream_response`](Self::stream_response).
    pub fn stream_response_with_attachments<F>(
        &self,
        prompt: &str,
        attachments: &[Attachment<'_>],
        options: &GenerationOptions,
        on_chunk: F,
    ) -> Result<()>
    where
        F: FnMut(&str) + Send,
    {
        if attachments.is_empty() {
            return self.stream_response(prompt, options, on_chunk);
        }

        let (specs_c, buffers, buffer_lens, buffer_count) = prepare_attachment_ffi(attachments)?;
        let prompt_c = CString::new(prompt)?;
        let options_c = CString::new(options.to_json())?;

        self.run_stream(on_chunk, |state_ptr| unsafe {
            ffi::fm_session_stream_with_attachments(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                options_c.as_ptr(),
                specs_c.as_ptr(),
                buffers.as_ptr(),
                buffer_lens.as_ptr(),
                buffer_count,
                state_ptr,
                stream_chunk_callback,
                stream_done_callback,
                stream_error_callback,
            );
        })
    }

    /// Sends a prompt with attachments and returns a structured JSON response
    /// matching `schema` (Foundation Models 27+).
    ///
    /// With no attachments, this behaves like [`respond_json`](Self::respond_json).
    pub fn respond_json_with_attachments(
        &self,
        prompt: &str,
        attachments: &[Attachment<'_>],
        schema: &serde_json::Value,
        options: &GenerationOptions,
    ) -> Result<String> {
        if attachments.is_empty() {
            return self.respond_json(prompt, schema, options);
        }

        let (specs_c, buffers, buffer_lens, buffer_count) = prepare_attachment_ffi(attachments)?;
        let prompt_c = CString::new(prompt)?;
        let schema_c = CString::new(serde_json::to_string(schema)?)?;
        let options_c = CString::new(options.to_json())?;
        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond_json_with_attachments(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                schema_c.as_ptr(),
                options_c.as_ptr(),
                specs_c.as_ptr(),
                buffers.as_ptr(),
                buffer_lens.as_ptr(),
                buffer_count,
                &raw mut error,
            )
        };

        unsafe { Self::finish_generation_string(response_ptr, error, "multimodal JSON response") }
    }

    /// Sends a prompt with attachments and deserializes the structured JSON
    /// response into `T` (Foundation Models 27+).
    pub fn respond_structured_with_attachments<T: serde::de::DeserializeOwned>(
        &self,
        prompt: &str,
        attachments: &[Attachment<'_>],
        schema: &serde_json::Value,
        options: &GenerationOptions,
    ) -> Result<T> {
        let json_str = self.respond_json_with_attachments(prompt, attachments, schema, options)?;
        serde_json::from_str(&json_str)
            .map_err(|e| Error::InvalidInput(format!("Failed to deserialize response: {e}")))
    }

    /// Returns exact token usage recorded for the most recent completed response
    /// (blocking or streaming on Foundation Models 27+).
    pub fn last_response_usage(&self) -> Option<SessionUsage> {
        self.fetch_last_response_usage()
    }

    /// Logs feedback for this session and returns Apple's serialized Feedback
    /// Assistant attachment bytes (`LanguageModelSession.logFeedbackAttachment`).
    pub fn log_feedback_attachment(
        &self,
        sentiment: Option<FeedbackSentiment>,
        issues: &[FeedbackIssue],
        desired_response_text: Option<&str>,
    ) -> Result<Vec<u8>> {
        let request = FeedbackRequest {
            sentiment: sentiment.map(FeedbackSentiment::as_ffi_name),
            issues: issues
                .iter()
                .map(|issue| FeedbackIssuePayload {
                    category: issue.category.as_ffi_name(),
                    explanation: issue.explanation.as_deref(),
                })
                .collect(),
            desired_response_text,
        };
        let request_json = serde_json::to_string(&request)?;
        let request_c = CString::new(request_json)?;
        let mut out_len: usize = 0;
        let mut error: SwiftPtr = ptr::null_mut();

        let bytes_ptr = unsafe {
            ffi::fm_session_log_feedback_attachment(
                self.ptr.as_ptr(),
                request_c.as_ptr(),
                &raw mut out_len,
                &raw mut error,
            )
        };

        if !error.is_null() {
            if !bytes_ptr.is_null() {
                unsafe { ffi::fm_bytes_free(bytes_ptr) };
            }
            return Err(error_from_swift(error));
        }

        if bytes_ptr.is_null() {
            return Err(Error::InternalError(
                "Feedback attachment returned null without an error".to_string(),
            ));
        }

        let ptr = DropGuard::new(bytes_ptr, |p| {
            // SAFETY: `p` was allocated by `malloc` in Swift and must be freed with `fm_bytes_free`.
            unsafe { ffi::fm_bytes_free(p) };
        });
        if out_len == 0 {
            return Ok(Vec::new());
        }
        // SAFETY: Swift wrote `out_len` initialized bytes into `*ptr`.
        let slice = unsafe { std::slice::from_raw_parts(*ptr, out_len) };
        Ok(slice.to_vec())
    }

    /// Returns exact cumulative token usage for this session.
    ///
    /// Foundation Models 27 reports authoritative input, cached-input,
    /// output, and reasoning token counts across all requests in this
    /// session. To measure a single request, snapshot before and after and
    /// use [`SessionUsage::delta_since`]. Per-response usage is bridged into
    /// [`Response::usage`] on blocking response paths and into
    /// [`last_response_usage`](Self::last_response_usage) on both blocking and
    /// streaming paths. On older build SDKs or runtimes this
    /// returns [`Error::UnsupportedPlatform`]; use [`crate::estimate_tokens`]
    /// there instead.
    pub fn usage(&self) -> Result<SessionUsage> {
        let mut error: SwiftPtr = ptr::null_mut();
        let json_ptr = unsafe { ffi::fm_session_usage(self.ptr.as_ptr(), &raw mut error) };
        let json = unsafe { take_swift_json(json_ptr, error, "Session usage") }?;
        session_usage_from_json(&json)
    }

    /// Replaces this session's transcript (Foundation Models 27).
    ///
    /// The JSON must be a Foundation Models `Transcript`, such as one
    /// returned by [`transcript_json`](Self::transcript_json) and edited. Fails while
    /// the session is responding. On older build SDKs or runtimes this
    /// returns [`Error::UnsupportedPlatform`]; there, create a new session
    /// with [`Session::from_transcript`] instead.
    pub fn set_transcript(&self, transcript_json: &str) -> Result<()> {
        let transcript_c = CString::new(transcript_json)?;
        let mut error: SwiftPtr = ptr::null_mut();

        let replaced = unsafe {
            ffi::fm_session_set_transcript(self.ptr.as_ptr(), transcript_c.as_ptr(), &raw mut error)
        };

        if !error.is_null() {
            return Err(error_from_swift(error));
        }

        if replaced {
            Ok(())
        } else {
            Err(Error::InternalError(
                "Transcript replacement failed without an error".to_string(),
            ))
        }
    }

    /// Sets or clears how the transcript is repaired after a failed request
    /// (Foundation Models 27).
    ///
    /// `None` restores the framework default. On older build SDKs or
    /// runtimes this returns [`Error::UnsupportedPlatform`].
    pub fn set_transcript_error_handling_policy(
        &self,
        policy: Option<TranscriptErrorHandlingPolicy>,
    ) -> Result<()> {
        let code = match policy {
            None => 0,
            Some(TranscriptErrorHandlingPolicy::RevertTranscript) => 1,
            Some(TranscriptErrorHandlingPolicy::PreserveTranscript) => 2,
        };
        let mut error: SwiftPtr = ptr::null_mut();

        let applied = unsafe {
            ffi::fm_session_set_transcript_error_policy(self.ptr.as_ptr(), code, &raw mut error)
        };

        if !error.is_null() {
            return Err(error_from_swift(error));
        }

        if applied {
            Ok(())
        } else {
            Err(Error::InternalError(
                "Transcript policy update failed without an error".to_string(),
            ))
        }
    }

    /// Fetches the usage recorded for the most recent completed response.
    ///
    /// Returns `None` on pre-27 build SDKs or runtimes, or when no response
    /// has completed yet. Unreadable payloads also map to `None`;
    /// [`Response::usage`] documents this as "not reported".
    fn fetch_last_response_usage(&self) -> Option<SessionUsage> {
        let json_ptr = unsafe { ffi::fm_session_last_response_usage(self.ptr.as_ptr()) };
        let json = unsafe { take_swift_string_lossy(json_ptr) }?;
        session_usage_from_json(&json).ok()
    }

    /// Cancels the in-flight generation (blocking or streaming), if any.
    ///
    /// Every generation method blocks the calling thread and `Session` is not
    /// `Sync`, so this cannot be reached while a request is in flight. To
    /// cancel from another thread, obtain a [`CancellationHandle`] via
    /// [`cancellation_handle`](Self::cancellation_handle) before starting.
    pub fn cancel(&self) {
        unsafe {
            ffi::fm_session_cancel(self.ptr.as_ptr());
        }
    }

    /// Returns a thread-safe handle that can cancel this session's in-flight
    /// generation from another thread.
    ///
    /// The handle holds its own reference to the underlying Swift session, so
    /// it remains safe to use (as a no-op) after the `Session` is dropped.
    /// It is session-scoped rather than generation-scoped: [`cancel`](CancellationHandle::cancel)
    /// targets whichever generation is in flight when it is called. A delayed
    /// call intended for an earlier generation can therefore cancel a later
    /// one; coordinate its lifetime with the operation it is meant to cancel.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use fm_rs::{GenerationOptions, Session, SystemLanguageModel};
    ///
    /// let model = SystemLanguageModel::new()?;
    /// let session = Session::new(&model)?;
    /// let handle = session.cancellation_handle();
    ///
    /// let canceller = std::thread::spawn(move || {
    ///     std::thread::sleep(std::time::Duration::from_millis(100));
    ///     handle.cancel();
    /// });
    ///
    /// let result = session.stream_response(
    ///     "Tell me a very long story",
    ///     &GenerationOptions::default(),
    ///     |chunk| print!("{chunk}"),
    /// );
    /// assert!(matches!(result, Err(fm_rs::Error::Cancelled(_))));
    /// canceller.join().expect("canceller thread panicked");
    /// # Ok::<(), fm_rs::Error>(())
    /// ```
    pub fn cancellation_handle(&self) -> CancellationHandle {
        unsafe { ffi::fm_session_retain(self.ptr.as_ptr()) };
        CancellationHandle { ptr: self.ptr }
    }

    /// Checks if the session is currently generating a response.
    pub fn is_responding(&self) -> bool {
        unsafe { ffi::fm_session_is_responding(self.ptr.as_ptr()) }
    }

    /// Gets the session transcript as a JSON string.
    ///
    /// This can be used to persist and restore conversations.
    pub fn transcript_json(&self) -> Result<String> {
        let mut error: SwiftPtr = ptr::null_mut();
        let ptr = unsafe { ffi::fm_session_get_transcript(self.ptr.as_ptr(), &raw mut error) };

        if !error.is_null() {
            return Err(error_from_swift(error));
        }

        if ptr.is_null() {
            return Err(Error::InternalError(
                "Transcript retrieval returned null without error. \
                 The session may be in an invalid state."
                    .to_string(),
            ));
        }

        unsafe {
            take_swift_string(ptr, |e| {
                Error::InternalError(format!("Invalid UTF-8 in transcript: {e}"))
            })
        }
    }

    /// Estimates current context usage based on the session transcript.
    pub fn context_usage(&self, limit: &ContextLimit) -> Result<ContextUsage> {
        let transcript_json = self.transcript_json()?;
        context_usage_from_transcript(&transcript_json, limit)
    }

    /// Returns an error if the estimated context usage exceeds the configured limit.
    pub fn ensure_context_within(&self, limit: &ContextLimit) -> Result<()> {
        let usage = self.context_usage(limit)?;
        if usage.over_limit {
            return Err(Error::InvalidInput(format!(
                "Estimated context usage {} exceeds configured limit {} (reserved: {})",
                usage.estimated_tokens, usage.max_tokens, usage.reserved_response_tokens
            )));
        }
        Ok(())
    }

    /// Prewarms the model with an optional prompt prefix.
    ///
    /// This can reduce latency for the first response.
    pub fn prewarm(&self, prompt_prefix: Option<&str>) -> Result<()> {
        let prefix_c = prompt_prefix.map(CString::new).transpose()?;
        let prefix_ptr = prefix_c.as_ref().map_or(ptr::null(), |s| s.as_ptr());

        unsafe {
            ffi::fm_session_prewarm(self.ptr.as_ptr(), prefix_ptr);
        }

        Ok(())
    }

    /// Sends a prompt and returns a structured JSON response.
    ///
    /// The schema is a JSON Schema that describes the expected output format.
    /// The model is instructed to produce JSON that matches the schema.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use fm_rs::{Session, SystemLanguageModel, GenerationOptions};
    /// use serde::Deserialize;
    /// use serde_json::json;
    ///
    /// #[derive(Deserialize)]
    /// struct Person {
    ///     name: String,
    ///     age: u32,
    /// }
    ///
    /// let model = SystemLanguageModel::new()?;
    /// let session = Session::new(&model)?;
    ///
    /// let schema = json!({
    ///     "type": "object",
    ///     "properties": {
    ///         "name": { "type": "string" },
    ///         "age": { "type": "integer" }
    ///     },
    ///     "required": ["name", "age"]
    /// });
    ///
    /// let json_str = session.respond_json(
    ///     "Generate a fictional person",
    ///     &schema,
    ///     &GenerationOptions::default()
    /// )?;
    ///
    /// let person: Person = serde_json::from_str(&json_str)?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn respond_json(
        &self,
        prompt: &str,
        schema: &serde_json::Value,
        options: &GenerationOptions,
    ) -> Result<String> {
        let prompt_c = CString::new(prompt)?;
        let schema_json = serde_json::to_string(schema)?;
        let schema_c = CString::new(schema_json)?;
        let options_json = options.to_json();
        let options_c = CString::new(options_json)?;

        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond_json(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                schema_c.as_ptr(),
                options_c.as_ptr(),
                &raw mut error,
            )
        };

        if !error.is_null() {
            return Err(error_from_swift(error));
        }

        if response_ptr.is_null() {
            return Err(Error::GenerationError(
                "Received null response from JSON generation".to_string(),
            ));
        }

        let content = unsafe {
            take_swift_string(response_ptr, |e| {
                Error::GenerationError(format!("Invalid UTF-8 in JSON response: {e}"))
            })
        }?;

        Ok(content)
    }

    /// Sends a prompt and returns a structured JSON response with a timeout.
    ///
    /// The response content contains the extracted JSON string. On Foundation Models 27,
    /// [`Response::usage`] also exposes the framework's per-response token usage when
    /// available. If `timeout` is zero, this uses the same path as
    /// [`respond_json`](Self::respond_json). Positive sub-millisecond timeouts are rounded up
    /// to one millisecond, the finest resolution supported by the Swift bridge.
    ///
    /// The timeout bounds only the caller's wait. On expiry, the bridge requests cooperative
    /// task cancellation and returns [`Error::Timeout`]; it cannot force Foundation Models
    /// framework work to stop immediately. While the abandoned generation drains, new
    /// requests report [`Error::ConcurrentRequests`], and an already-dispatched tool call
    /// may still run (side effects included) after this method has returned.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use std::time::Duration;
    ///
    /// use fm_rs::{GenerationOptions, Session, SystemLanguageModel};
    /// use serde_json::json;
    ///
    /// let model = SystemLanguageModel::new()?;
    /// let session = Session::new(&model)?;
    /// let schema = json!({
    ///     "type": "object",
    ///     "properties": { "answer": { "type": "string" } },
    ///     "required": ["answer"]
    /// });
    ///
    /// let response = session.respond_json_with_timeout(
    ///     "Answer briefly",
    ///     &schema,
    ///     &GenerationOptions::default(),
    ///     Duration::from_secs(30),
    /// )?;
    /// let json: serde_json::Value = serde_json::from_str(response.content())?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn respond_json_with_timeout(
        &self,
        prompt: &str,
        schema: &serde_json::Value,
        options: &GenerationOptions,
        timeout: Duration,
    ) -> Result<Response> {
        let Some(timeout_ms) = json_timeout_millis(timeout)? else {
            let content = self.respond_json(prompt, schema, options)?;
            return Ok(Response::with_usage(
                content,
                self.fetch_last_response_usage(),
            ));
        };

        let prompt_c = CString::new(prompt)?;
        let schema_c = CString::new(serde_json::to_string(schema)?)?;
        let options_c = CString::new(options.to_json())?;
        let mut error: SwiftPtr = ptr::null_mut();

        let response_ptr = unsafe {
            ffi::fm_session_respond_json_with_timeout(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                schema_c.as_ptr(),
                options_c.as_ptr(),
                timeout_ms,
                &raw mut error,
            )
        };

        if !error.is_null() {
            return Err(error_from_swift(error));
        }

        if response_ptr.is_null() {
            return Err(Error::GenerationError(
                "Received null response from JSON generation".to_string(),
            ));
        }

        let content = unsafe {
            take_swift_string(response_ptr, |error| {
                Error::GenerationError(format!("Invalid UTF-8 in JSON response: {error}"))
            })
        }?;

        Ok(Response::with_usage(
            content,
            self.fetch_last_response_usage(),
        ))
    }

    /// Sends a prompt and returns a deserialized structured response.
    ///
    /// This is a convenience method that calls `respond_json` and deserializes
    /// the result into the specified type.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use fm_rs::{Session, SystemLanguageModel, GenerationOptions};
    /// use serde::Deserialize;
    /// use serde_json::json;
    ///
    /// #[derive(Deserialize)]
    /// struct Person {
    ///     name: String,
    ///     age: u32,
    /// }
    ///
    /// let model = SystemLanguageModel::new()?;
    /// let session = Session::new(&model)?;
    ///
    /// let schema = json!({
    ///     "type": "object",
    ///     "properties": {
    ///         "name": { "type": "string" },
    ///         "age": { "type": "integer" }
    ///     },
    ///     "required": ["name", "age"]
    /// });
    ///
    /// let person: Person = session.respond_structured(
    ///     "Generate a fictional person",
    ///     &schema,
    ///     &GenerationOptions::default()
    /// )?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn respond_structured<T: serde::de::DeserializeOwned>(
        &self,
        prompt: &str,
        schema: &serde_json::Value,
        options: &GenerationOptions,
    ) -> Result<T> {
        let json_str = self.respond_json(prompt, schema, options)?;
        serde_json::from_str(&json_str)
            .map_err(|e| Error::InvalidInput(format!("Failed to deserialize response: {e}")))
    }

    /// Sends a prompt and returns a deserialized structured response using a derived schema.
    ///
    /// This uses the [`crate::Generable`] implementation to obtain the JSON schema.
    pub fn respond_structured_gen<T>(&self, prompt: &str, options: &GenerationOptions) -> Result<T>
    where
        T: crate::Generable + serde::de::DeserializeOwned,
    {
        self.respond_structured(prompt, &T::schema(), options)
    }

    /// Streams a structured JSON response.
    ///
    /// Unlike [`stream_response`](Self::stream_response), `on_chunk` receives
    /// the *cumulative* partial JSON generated so far on each call, not an
    /// incremental delta — render each snapshot in place rather than
    /// concatenating them. Partial snapshots may not be valid JSON until
    /// streaming completes.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use fm_rs::{Session, SystemLanguageModel, GenerationOptions};
    /// use serde_json::json;
    ///
    /// let model = SystemLanguageModel::new()?;
    /// let session = Session::new(&model)?;
    ///
    /// let schema = json!({
    ///     "type": "object",
    ///     "properties": {
    ///         "items": { "type": "array", "items": { "type": "string" } }
    ///     }
    /// });
    ///
    /// session.stream_json(
    ///     "List 5 programming languages",
    ///     &schema,
    ///     &GenerationOptions::default(),
    ///     |chunk| {
    ///         print!("{chunk}");
    ///     }
    /// )?;
    /// # Ok::<(), fm_rs::Error>(())
    /// ```
    pub fn stream_json<F>(
        &self,
        prompt: &str,
        schema: &serde_json::Value,
        options: &GenerationOptions,
        on_chunk: F,
    ) -> Result<()>
    where
        F: FnMut(&str) + Send,
    {
        let prompt_c = CString::new(prompt)?;
        let schema_c = CString::new(serde_json::to_string(schema)?)?;
        let options_c = CString::new(options.to_json())?;

        self.run_stream(on_chunk, |state_ptr| unsafe {
            ffi::fm_session_stream_json(
                self.ptr.as_ptr(),
                prompt_c.as_ptr(),
                schema_c.as_ptr(),
                options_c.as_ptr(),
                state_ptr,
                stream_chunk_callback,
                stream_done_callback,
                stream_error_callback,
            );
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            ffi::fm_session_free(self.ptr.as_ptr());
        }

        // Swift's ToolDispatcher owns the ToolCallbackData reference (via
        // Arc::into_raw) and reclaims it in deinit; any in-flight tool
        // callback runs inside a dispatcher method, so the data outlives
        // every callback.
    }
}

// SAFETY: Session is a wrapper around a Swift object that uses
// DispatchQueue for thread safety internally.
unsafe impl Send for Session {}

// Note: Session is NOT Sync because streaming callbacks use internal mutable state.
// To cancel or observe an in-flight generation from another thread, use
// Session::cancellation_handle().

/// Thread-safe handle for cancelling a [`Session`]'s in-flight generation.
///
/// Created via [`Session::cancellation_handle`]. Holds its own reference to
/// the Swift session, so it may outlive the `Session`; cancelling after the
/// session is gone is a no-op. The handle is session-scoped, so a delayed
/// cancellation targets whichever generation is active at call time, not
/// necessarily the generation that was active when the handle was created.
pub struct CancellationHandle {
    ptr: NonNull<c_void>,
}

impl CancellationHandle {
    /// Cancels the session's in-flight generation, if any.
    ///
    /// Covers blocking (`respond*`) and streaming calls alike; a cancelled
    /// call returns [`Error::Cancelled`]. Cancellation is cooperative, so the
    /// framework may finish a small amount of work before observing it. This
    /// targets the current generation at call time; discard or otherwise
    /// coordinate stale handles before starting a later generation.
    pub fn cancel(&self) {
        unsafe { ffi::fm_session_cancel(self.ptr.as_ptr()) };
    }

    /// Returns whether the session is currently generating a response.
    pub fn is_responding(&self) -> bool {
        unsafe { ffi::fm_session_is_responding(self.ptr.as_ptr()) }
    }
}

impl Drop for CancellationHandle {
    fn drop(&mut self) {
        unsafe { ffi::fm_session_release(self.ptr.as_ptr()) };
    }
}

// SAFETY: the handle only calls into Swift entry points that guard their
// state with a lock (cancelCurrentTask) or read a framework-owned property
// (isResponding); the retained reference keeps the pointee alive.
unsafe impl Send for CancellationHandle {}
unsafe impl Sync for CancellationHandle {}

/// Type alias for the chunk callback function.
type ChunkCallbackFn<'a> = dyn FnMut(&str) + Send + 'a;

/// An image or typed-data input for Foundation Models 27+ multimodal prompting.
///
/// Create one from a file path, encoded image bytes (PNG, JPEG, HEIC, ...), or
/// (on macOS/iOS 27.2+) raw bytes with a Uniform Type Identifier via
/// [`Attachment::data`]. Label attachments so prompts can reference specific
/// attachments by name.
#[derive(Debug, Clone)]
pub struct Attachment<'a> {
    source: AttachmentSource<'a>,
    orientation: Option<u32>,
    label: Option<String>,
}

#[derive(Debug, Clone)]
enum AttachmentSource<'a> {
    File(std::path::PathBuf),
    ImageBytes(&'a [u8]),
    TypedData {
        content_type: String,
        bytes: &'a [u8],
    },
}

fn system_tools_json(system_tools: &[SystemTool]) -> Result<Option<CString>> {
    if system_tools.is_empty() {
        return Ok(None);
    }

    let mut seen = HashSet::with_capacity(system_tools.len());
    let mut names = Vec::with_capacity(system_tools.len());
    for tool in system_tools {
        if !seen.insert(*tool) {
            return Err(Error::InvalidInput(format!(
                "Duplicate built-in system tool: {}",
                tool.ffi_name()
            )));
        }
        names.push(tool.ffi_name());
    }

    Ok(Some(CString::new(serde_json::to_string(&names)?)?))
}

impl<'a> Attachment<'a> {
    /// Creates an image attachment from a file on disk.
    pub fn file(path: impl Into<std::path::PathBuf>) -> Attachment<'static> {
        Attachment {
            source: AttachmentSource::File(path.into()),
            orientation: None,
            label: None,
        }
    }

    /// Creates an image attachment from encoded image bytes.
    pub fn image_bytes(bytes: &'a [u8]) -> Attachment<'a> {
        Attachment {
            source: AttachmentSource::ImageBytes(bytes),
            orientation: None,
            label: None,
        }
    }

    /// Creates a generic typed-data attachment using a Uniform Type Identifier
    /// (Foundation Models 27.2+, e.g. `"public.plain-text"` or `"com.adobe.pdf"`).
    ///
    /// Query [`crate::LanguageModel::supports_data_attachment_type`] to verify
    /// whether the target model accepts `content_type_uti`. On pre-27.2 SDKs or
    /// runtimes, sending a data attachment returns [`Error::UnsupportedPlatform`].
    pub fn data(content_type_uti: impl Into<String>, bytes: &'a [u8]) -> Attachment<'a> {
        Attachment {
            source: AttachmentSource::TypedData {
                content_type: content_type_uti.into(),
                bytes,
            },
            orientation: None,
            label: None,
        }
    }

    /// Sets an explicit EXIF orientation (`1..=8`) for an image attachment.
    ///
    /// Maps to Apple's `CGImagePropertyOrientation`. Ignored for non-image
    /// typed-data attachments.
    #[must_use]
    pub fn with_orientation(mut self, orientation: u32) -> Self {
        self.orientation = Some(orientation);
        self
    }

    /// Labels the attachment so prompts can reference it by name.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentSpec<'a> {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    buffer_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_type: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    orientation: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<&'a str>,
}

type AttachmentBuffers = (String, Vec<*const u8>, Vec<usize>);
type AttachmentFfiArgs = (CString, Vec<*const u8>, Vec<usize>, c_int);

fn prepare_attachment_ffi(attachments: &[Attachment<'_>]) -> Result<AttachmentFfiArgs> {
    let (specs_json, buffers, buffer_lens) = attachment_specs(attachments)?;
    let buffer_count = c_int::try_from(buffers.len())
        .map_err(|_| Error::InvalidInput("Too many attachments".to_string()))?;
    let specs_c = CString::new(specs_json)?;
    Ok((specs_c, buffers, buffer_lens, buffer_count))
}

/// Serializes attachments to a JSON spec plus parallel byte-buffer arrays.
fn attachment_specs(attachments: &[Attachment<'_>]) -> Result<AttachmentBuffers> {
    let mut specs = Vec::with_capacity(attachments.len());
    let mut buffers = Vec::new();
    let mut buffer_lens = Vec::new();

    for attachment in attachments {
        let label = attachment.label.as_deref();
        let orientation = attachment.orientation;
        match &attachment.source {
            AttachmentSource::File(path) => {
                let path = path.to_str().ok_or_else(|| {
                    Error::InvalidInput(format!(
                        "Attachment path is not valid UTF-8: {}",
                        path.display()
                    ))
                })?;
                specs.push(AttachmentSpec {
                    kind: "file",
                    path: Some(path),
                    buffer_index: None,
                    content_type: None,
                    orientation,
                    label,
                });
            }
            AttachmentSource::ImageBytes(bytes) => {
                specs.push(AttachmentSpec {
                    kind: "data",
                    path: None,
                    buffer_index: Some(buffers.len()),
                    content_type: None,
                    orientation,
                    label,
                });
                buffers.push(bytes.as_ptr());
                buffer_lens.push(bytes.len());
            }
            AttachmentSource::TypedData {
                content_type,
                bytes,
            } => {
                if content_type.trim().is_empty() {
                    return Err(Error::InvalidInput(
                        "Typed data attachment content_type UTType cannot be empty".to_string(),
                    ));
                }
                specs.push(AttachmentSpec {
                    kind: "typedData",
                    path: None,
                    buffer_index: Some(buffers.len()),
                    content_type: Some(content_type.as_str()),
                    orientation: None,
                    label,
                });
                buffers.push(bytes.as_ptr());
                buffer_lens.push(bytes.len());
            }
        }
    }

    let json = serde_json::to_string(&specs)?;
    Ok((json, buffers, buffer_lens))
}

/// Overall sentiment reported in [`Session::log_feedback_attachment`].
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackSentiment {
    /// The model output was positive/satisfactory.
    Positive,
    /// The model output was negative/unsatisfactory.
    Negative,
    /// Neutral feedback.
    Neutral,
}

impl FeedbackSentiment {
    fn as_ffi_name(self) -> &'static str {
        match self {
            Self::Positive => "positive",
            Self::Negative => "negative",
            Self::Neutral => "neutral",
        }
    }
}

/// Issue categories supported by Apple's `LanguageModelFeedback.Issue.Category`.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeedbackIssueCategory {
    /// The response was unhelpful.
    Unhelpful,
    /// The response was too verbose.
    TooVerbose,
    /// The model did not follow instructions.
    DidNotFollowInstructions,
    /// The response contained incorrect information.
    Incorrect,
    /// The response exhibited stereotype or bias.
    StereotypeOrBias,
    /// The response was suggestive or sexual.
    SuggestiveOrSexual,
    /// The response was vulgar or offensive.
    VulgarOrOffensive,
    /// A safety guardrail triggered unexpectedly.
    TriggeredGuardrailUnexpectedly,
}

impl FeedbackIssueCategory {
    fn as_ffi_name(self) -> &'static str {
        match self {
            Self::Unhelpful => "unhelpful",
            Self::TooVerbose => "tooVerbose",
            Self::DidNotFollowInstructions => "didNotFollowInstructions",
            Self::Incorrect => "incorrect",
            Self::StereotypeOrBias => "stereotypeOrBias",
            Self::SuggestiveOrSexual => "suggestiveOrSexual",
            Self::VulgarOrOffensive => "vulgarOrOffensive",
            Self::TriggeredGuardrailUnexpectedly => "triggeredGuardrailUnexpectedly",
        }
    }
}

/// A structured feedback issue passed to [`Session::log_feedback_attachment`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedbackIssue {
    /// Category of the issue.
    pub category: FeedbackIssueCategory,
    /// Optional free-form explanation.
    pub explanation: Option<String>,
}

impl FeedbackIssue {
    /// Creates a feedback issue without an explanation.
    pub fn new(category: FeedbackIssueCategory) -> Self {
        Self {
            category,
            explanation: None,
        }
    }

    /// Creates a feedback issue with an explanation.
    pub fn with_explanation(
        category: FeedbackIssueCategory,
        explanation: impl Into<String>,
    ) -> Self {
        Self {
            category,
            explanation: Some(explanation.into()),
        }
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FeedbackIssuePayload<'a> {
    category: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    explanation: Option<&'a str>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FeedbackRequest<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    sentiment: Option<&'static str>,
    issues: Vec<FeedbackIssuePayload<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    desired_response_text: Option<&'a str>,
}

/// Exact cumulative token usage reported by a Foundation Models 27 session.
///
/// Returned by [`Session::usage`]. Unlike [`crate::estimate_tokens`], these
/// counts are authoritative and include prompt caching and
/// extended-reasoning accounting.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionUsage {
    /// Total input tokens across all requests in this session.
    pub input_tokens: u64,
    /// Input tokens that were served from the prompt cache.
    pub cached_input_tokens: u64,
    /// Total output tokens across all responses in this session.
    pub output_tokens: u64,
    /// Output tokens spent on extended reasoning.
    pub reasoning_tokens: u64,
}

impl SessionUsage {
    /// Returns the usage consumed since an earlier snapshot of this session.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidInput`] if any counter went backwards, which
    /// indicates the snapshots came from different sessions or were taken
    /// out of order.
    pub fn delta_since(&self, earlier: &SessionUsage) -> Result<SessionUsage> {
        let sub = |now: u64, before: u64, field: &str| {
            now.checked_sub(before).ok_or_else(|| {
                Error::InvalidInput(format!(
                    "Usage {field} went backwards ({now} < {before}); snapshots must come \
                     from the same session in order"
                ))
            })
        };

        Ok(SessionUsage {
            input_tokens: sub(self.input_tokens, earlier.input_tokens, "input_tokens")?,
            cached_input_tokens: sub(
                self.cached_input_tokens,
                earlier.cached_input_tokens,
                "cached_input_tokens",
            )?,
            output_tokens: sub(self.output_tokens, earlier.output_tokens, "output_tokens")?,
            reasoning_tokens: sub(
                self.reasoning_tokens,
                earlier.reasoning_tokens,
                "reasoning_tokens",
            )?,
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_field_names,
    reason = "the _tokens suffix maps to the FFI JSON keys and mirrors Apple's usage terminology"
)]
struct SessionUsageDto {
    input_tokens: i64,
    cached_input_tokens: i64,
    output_tokens: i64,
    reasoning_tokens: i64,
}

fn session_usage_from_json(json: &str) -> Result<SessionUsage> {
    let dto: SessionUsageDto = serde_json::from_str(json)
        .map_err(|error| Error::InternalError(format!("Invalid session usage JSON: {error}")))?;

    let count = |value: i64, field: &str| {
        u64::try_from(value).map_err(|_| {
            Error::InternalError(format!("Session usage {field} was negative: {value}"))
        })
    };

    Ok(SessionUsage {
        input_tokens: count(dto.input_tokens, "inputTokens")?,
        cached_input_tokens: count(dto.cached_input_tokens, "cachedInputTokens")?,
        output_tokens: count(dto.output_tokens, "outputTokens")?,
        reasoning_tokens: count(dto.reasoning_tokens, "reasoningTokens")?,
    })
}

/// How a session repairs its transcript after a failed request
/// (Foundation Models 27).
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptErrorHandlingPolicy {
    /// Remove the failed request from the transcript.
    RevertTranscript,
    /// Keep the failed request in the transcript.
    PreserveTranscript,
}

/// Internal state for streaming callbacks.
struct StreamState<'a> {
    session_ptr: NonNull<c_void>,
    on_chunk: Mutex<Box<ChunkCallbackFn<'a>>>,
    error: Mutex<Option<(c_int, String)>>,
}

/// Callback invoked when a chunk arrives during streaming.
extern "C" fn stream_chunk_callback(user_data: *mut c_void, chunk: *const c_char) {
    if user_data.is_null() || chunk.is_null() {
        return;
    }

    let state = unsafe { &*(user_data as *const StreamState) };
    let chunk_str = unsafe { CStr::from_ptr(chunk).to_string_lossy() };

    // A panic here would unwind into Swift and abort the process; convert it
    // into a stream error instead. The poisoned mutex suppresses the user
    // callback for any chunks that arrive after the panic.
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Ok(mut on_chunk) = state.on_chunk.lock() {
            on_chunk(&chunk_str);
        }
    }))
    .is_err();

    if panicked && let Ok(mut error) = state.error.lock() {
        error.get_or_insert((
            ffi::ErrorCode::Unknown as c_int,
            "Stream chunk callback panicked".to_string(),
        ));
    }
    if panicked {
        // Stop generation promptly; the error callback below preserves the
        // more specific callback-panic error already recorded above.
        unsafe { ffi::fm_session_cancel(state.session_ptr.as_ptr()) };
    }
}

/// Callback invoked when streaming is done.
extern "C" fn stream_done_callback(_user_data: *mut c_void) {
    // Nothing to do - state cleanup happens in stream_response
}

/// Callback invoked on error during streaming.
extern "C" fn stream_error_callback(user_data: *mut c_void, code: c_int, message: *const c_char) {
    if user_data.is_null() {
        return;
    }

    let state = unsafe { &*(user_data as *const StreamState) };
    let msg = if message.is_null() {
        "Streaming error occurred (no message provided by Swift)".to_string()
    } else {
        unsafe { CStr::from_ptr(message).to_string_lossy().into_owned() }
    };

    if let Ok(mut error) = state.error.lock() {
        error.get_or_insert((code, msg));
    }
}

/// Callback invoked when a tool needs to be called during session operations.
/// This is used by Swift's `FFITool` to call back into Rust.
extern "C" fn session_tool_callback(
    user_data: *mut c_void,
    tool_name: *const c_char,
    arguments_json: *const c_char,
) -> *mut c_char {
    if user_data.is_null() || tool_name.is_null() {
        let result = ToolResult::error("Invalid callback parameters");
        return string_to_c(result.to_json());
    }

    // user_data is a raw pointer to Arc<ToolCallbackData> (from Arc::into_raw)
    // SAFETY: Swift's ToolDispatcher holds a strong reference to this Arc and
    // is the object invoking this callback, so ARC keeps the data alive for
    // the duration of the call. We must NOT consume the Arc here - just
    // borrow it.
    let callback_data = unsafe { &*(user_data as *const ToolCallbackData) };

    let name = unsafe { CStr::from_ptr(tool_name).to_string_lossy().into_owned() };
    let args_str = if arguments_json.is_null() {
        "{}".to_string()
    } else {
        unsafe {
            CStr::from_ptr(arguments_json)
                .to_string_lossy()
                .into_owned()
        }
    };

    // Parse arguments (with a best-effort auto-close for truncated JSON)
    let arguments: serde_json::Value = match parse_tool_arguments(&args_str) {
        Ok(v) => v,
        Err(message) => {
            let result = ToolResult::error(message);
            return string_to_c(result.to_json());
        }
    };

    // Find and call the tool
    let Ok(tools) = callback_data.tools.lock() else {
        let result = ToolResult::error("Failed to acquire tool lock");
        return string_to_c(result.to_json());
    };

    let Some(tool) = tools.get(&name).map(Arc::clone) else {
        let result = ToolResult::error(format!("Unknown tool: {name}"));
        return string_to_c(result.to_json());
    };

    // Release the lock before calling the tool (it might take a while)
    drop(tools);

    // Invoke the tool. A panic here would unwind into Swift and abort the
    // process; report it as a tool error so the model (and caller) can react.
    let result =
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tool.call(arguments))) {
            Ok(Ok(output)) => ToolResult::success(output),
            Ok(Err(e)) => ToolResult::error(e.to_string()),
            Err(_) => ToolResult::error(format!("Tool '{name}' panicked")),
        };

    string_to_c(result.to_json())
}

/// Copies a Swift-allocated (`strdup`) C string and always frees it, even
/// when the contents are not valid UTF-8.
///
/// # Safety
///
/// `ptr` must be a non-null, NUL-terminated allocation owned by the caller
/// and freeable with `fm_string_free`.
unsafe fn take_swift_string(
    ptr: *mut c_char,
    make_error: impl FnOnce(std::str::Utf8Error) -> Error,
) -> Result<String> {
    let ptr = DropGuard::new(ptr, |p| {
        // SAFETY: `p` is a non-null `strdup` allocation owned by the caller.
        unsafe { ffi::fm_string_free(p) };
    });
    // SAFETY: `*ptr` is valid and NUL-terminated until `ptr` drops.
    unsafe { CStr::from_ptr(*ptr) }
        .to_str()
        .map(str::to_owned)
        .map_err(make_error)
}

/// Helper to convert a Rust string to a C string that can be freed by Swift.
fn string_to_c(s: String) -> *mut c_char {
    match CString::new(s) {
        Ok(cs) => cs.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

fn parse_tool_arguments(input: &str) -> std::result::Result<serde_json::Value, String> {
    match serde_json::from_str(input) {
        Ok(value) => Ok(value),
        Err(err) => {
            if let Some(fixed) = autoclose_json(input) {
                match serde_json::from_str(&fixed) {
                    Ok(value) => Ok(value),
                    Err(fixed_err) => Err(format!(
                        "Failed to parse arguments: {err}; attempted fix: {fixed_err}"
                    )),
                }
            } else {
                Err(format!("Failed to parse arguments: {err}"))
            }
        }
    }
}

fn timeout_millis(timeout: Duration) -> Result<u64> {
    let milliseconds = u64::try_from(timeout.as_millis()).map_err(|_| {
        Error::InvalidInput("Timeout is too large to represent in milliseconds".to_string())
    })?;

    if timeout.is_zero() {
        Ok(0)
    } else {
        Ok(milliseconds.max(1))
    }
}

fn json_timeout_millis(timeout: Duration) -> Result<Option<u64>> {
    if timeout.is_zero() {
        Ok(None)
    } else {
        timeout_millis(timeout).map(Some)
    }
}

/// Maximum input size for `autoclose_json` to prevent resource exhaustion (1 MB).
const AUTOCLOSE_JSON_MAX_SIZE: usize = 1024 * 1024;

fn autoclose_json(input: &str) -> Option<String> {
    // Limit input size to prevent resource exhaustion attacks
    if input.len() > AUTOCLOSE_JSON_MAX_SIZE {
        return None;
    }

    let mut stack: Vec<char> = Vec::new();
    let mut in_string = false;
    let mut escape = false;

    for ch in input.chars() {
        if in_string {
            if escape {
                escape = false;
                continue;
            }
            if ch == '\\' {
                escape = true;
                continue;
            }
            if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => in_string = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' if stack.pop() != Some('}') => return None,
            ']' if stack.pop() != Some(']') => return None,
            _ => {}
        }
    }

    if in_string || stack.is_empty() {
        return None;
    }

    let mut out = input.to_string();
    while let Some(close) = stack.pop() {
        out.push(close);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use std::ffi::{CString, c_void};
    use std::ptr::NonNull;
    use std::sync::Mutex;
    use std::time::Duration;

    use crate::error::Error;
    use crate::session::{
        Attachment, Response, SessionUsage, StreamState, SystemTool, attachment_specs,
        json_timeout_millis, session_usage_from_json, stream_error_callback, system_tools_json,
        timeout_millis,
    };

    #[test]
    fn test_response() {
        let response = Response::with_usage("Hello, world!".to_string(), None);
        assert_eq!(response.content(), "Hello, world!");
        assert_eq!(response.as_ref(), "Hello, world!");
        assert_eq!(format!("{response}"), "Hello, world!");
        assert_eq!(response.into_content(), "Hello, world!");
    }

    #[test]
    fn stream_error_callback_preserves_an_existing_callback_error() {
        let mut state = StreamState {
            session_ptr: NonNull::dangling(),
            on_chunk: Mutex::new(Box::new(|_: &str| {})),
            error: Mutex::new(Some((
                crate::ffi::ErrorCode::Unknown as i32,
                "Stream chunk callback panicked".to_string(),
            ))),
        };
        let message = CString::new("Cancelled").expect("literal has no NUL");

        stream_error_callback(
            std::ptr::from_mut(&mut state).cast::<c_void>(),
            crate::ffi::ErrorCode::Cancelled as i32,
            message.as_ptr(),
        );

        let error = state.error.lock().expect("stream error mutex should lock");
        assert_eq!(
            error.as_ref().map(|(_, message)| message.as_str()),
            Some("Stream chunk callback panicked")
        );
    }

    #[test]
    fn timeout_millis_rejects_values_larger_than_u64() {
        let timeout = Duration::from_secs(u64::MAX);
        assert!(matches!(
            timeout_millis(timeout),
            Err(Error::InvalidInput(_))
        ));
    }

    #[test]
    fn timeout_millis_preserves_zero_and_rounds_positive_sub_millisecond_values_up() {
        assert!(matches!(timeout_millis(Duration::ZERO), Ok(0)));

        for timeout in [
            Duration::from_nanos(1),
            Duration::from_micros(500),
            Duration::from_micros(999),
        ] {
            assert!(matches!(timeout_millis(timeout), Ok(1)));
        }

        assert!(matches!(timeout_millis(Duration::from_millis(1)), Ok(1)));
    }

    const _: fn(
        &crate::Session,
        &str,
        &serde_json::Value,
        &crate::GenerationOptions,
        Duration,
    ) -> crate::Result<Response> = crate::Session::respond_json_with_timeout;

    #[test]
    fn respond_json_with_timeout_zero_selects_existing_json_path() {
        assert!(matches!(json_timeout_millis(Duration::ZERO), Ok(None)));
    }

    #[test]
    fn respond_json_with_timeout_rounds_positive_sub_millisecond_values_up() {
        for timeout in [
            Duration::from_nanos(1),
            Duration::from_micros(500),
            Duration::from_micros(999),
        ] {
            assert!(matches!(json_timeout_millis(timeout), Ok(Some(1))));
        }

        assert!(matches!(
            json_timeout_millis(Duration::from_millis(1)),
            Ok(Some(1))
        ));
    }

    #[test]
    fn respond_json_with_timeout_reuses_timeout_overflow_error() {
        let timeout = Duration::from_secs(u64::MAX);
        assert!(matches!(
            json_timeout_millis(timeout),
            Err(Error::InvalidInput(_))
        ));
    }

    #[test]
    fn session_usage_should_parse_all_counters() {
        let usage = session_usage_from_json(
            r#"{"inputTokens":120,"cachedInputTokens":48,"outputTokens":64,"reasoningTokens":16}"#,
        )
        .expect("session usage JSON should parse");

        assert_eq!(usage.input_tokens, 120);
        assert_eq!(usage.cached_input_tokens, 48);
        assert_eq!(usage.output_tokens, 64);
        assert_eq!(usage.reasoning_tokens, 16);
    }

    #[test]
    fn session_usage_should_reject_negative_counters() {
        let err = session_usage_from_json(
            r#"{"inputTokens":-1,"cachedInputTokens":0,"outputTokens":0,"reasoningTokens":0}"#,
        )
        .expect_err("negative token counts should fail");
        assert!(matches!(err, Error::InternalError(_)));
    }

    #[test]
    fn session_usage_should_reject_invalid_json() {
        let err = session_usage_from_json("not json").expect_err("invalid JSON should fail");
        assert!(matches!(err, Error::InternalError(_)));
    }

    #[test]
    fn response_should_expose_optional_usage() {
        let usage = SessionUsage {
            input_tokens: 10,
            cached_input_tokens: 1,
            output_tokens: 5,
            reasoning_tokens: 0,
        };
        let response = Response::with_usage("ok".to_string(), Some(usage));
        assert_eq!(response.usage(), Some(usage));

        let response = Response::with_usage("ok".to_string(), None);
        assert_eq!(response.usage(), None);
    }

    #[test]
    fn session_usage_delta_should_subtract_counters() {
        let earlier = SessionUsage {
            input_tokens: 100,
            cached_input_tokens: 40,
            output_tokens: 50,
            reasoning_tokens: 10,
        };
        let later = SessionUsage {
            input_tokens: 180,
            cached_input_tokens: 90,
            output_tokens: 75,
            reasoning_tokens: 30,
        };

        let delta = later
            .delta_since(&earlier)
            .expect("in-order snapshots should subtract");
        assert_eq!(delta.input_tokens, 80);
        assert_eq!(delta.cached_input_tokens, 50);
        assert_eq!(delta.output_tokens, 25);
        assert_eq!(delta.reasoning_tokens, 20);
    }

    #[test]
    fn session_usage_delta_should_reject_backwards_counters() {
        let earlier = SessionUsage {
            input_tokens: 100,
            cached_input_tokens: 0,
            output_tokens: 0,
            reasoning_tokens: 0,
        };
        let later = SessionUsage {
            input_tokens: 50,
            cached_input_tokens: 0,
            output_tokens: 0,
            reasoning_tokens: 0,
        };

        let err = later
            .delta_since(&earlier)
            .expect_err("backwards counters should fail");
        assert!(matches!(err, Error::InvalidInput(_)));
    }

    #[test]
    fn attachment_specs_should_index_buffers_and_keep_labels() {
        let bytes = [0_u8, 1, 2, 3];
        let attachments = [
            Attachment::file("/tmp/photo.png").with_label("photo"),
            Attachment::image_bytes(&bytes),
        ];

        let (json, buffers, buffer_lens) =
            attachment_specs(&attachments).expect("attachment specs should serialize");

        assert_eq!(
            json,
            r#"[{"kind":"file","path":"/tmp/photo.png","label":"photo"},{"kind":"data","bufferIndex":0}]"#
        );
        assert_eq!(buffers, vec![bytes.as_ptr()]);
        assert_eq!(buffer_lens, vec![bytes.len()]);
    }

    #[test]
    fn attachment_specs_should_reject_non_utf8_paths() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let path = std::path::PathBuf::from(OsString::from_vec(vec![0x66, 0x6f, 0x80]));
        let attachments = [Attachment::file(path)];
        let err = attachment_specs(&attachments).expect_err("non-UTF-8 path should fail");
        assert!(matches!(err, Error::InvalidInput(_)));
    }

    #[test]
    fn system_tools_should_reject_duplicates() {
        let err = system_tools_json(&[SystemTool::Ocr, SystemTool::Ocr])
            .expect_err("duplicate built-in tools should fail");
        assert!(matches!(err, Error::InvalidInput(_)));
    }

    #[test]
    fn system_tools_compact_spotlight_serializes() {
        let json = system_tools_json(&[SystemTool::SpotlightSearchCompact])
            .expect("compact spotlight should serialize")
            .expect("non-empty tools should produce JSON");
        assert_eq!(json.to_string_lossy(), r#"["spotlightSearchCompact"]"#);
    }

    #[test]
    fn attachment_specs_should_serialize_typed_data_and_orientation() {
        let img = [1_u8, 2, 3];
        let txt = b"hello";
        let attachments = [
            Attachment::image_bytes(&img)
                .with_orientation(6)
                .with_label("rotated"),
            Attachment::data("public.plain-text", txt).with_label("note"),
        ];

        let (json, buffers, buffer_lens) =
            attachment_specs(&attachments).expect("typed data and orientation should serialize");

        assert_eq!(
            json,
            r#"[{"kind":"data","bufferIndex":0,"orientation":6,"label":"rotated"},{"kind":"typedData","bufferIndex":1,"contentType":"public.plain-text","label":"note"}]"#
        );
        assert_eq!(buffers, vec![img.as_ptr(), txt.as_ptr()]);
        assert_eq!(buffer_lens, vec![3, 5]);
    }

    #[test]
    fn attachment_specs_should_reject_empty_content_type() {
        let err = attachment_specs(&[Attachment::data("  ", b"abc")])
            .expect_err("empty content_type should fail");
        assert!(matches!(err, Error::InvalidInput(_)));
    }
}
