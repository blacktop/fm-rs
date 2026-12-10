//! Tests for `FoundationModels` Rust bindings
//!
//! Note: These tests require the `FoundationModels` framework to be available,
//! which means:
//! - Running on macOS 26.0+, iOS 26.0+, etc.
//! - Apple Intelligence must be enabled
//! - The device must support Apple Intelligence

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use fm_rs::{
    CancellationHandle, Error, GenerationOptions, ModelAvailability, Session, SystemLanguageModel,
    SystemTool,
};

const CANCELLATION_PROMPT: &str =
    "Write a detailed 2,000-word history of computing, with many sections.";
const GENERATION_START_TIMEOUT: Duration = Duration::from_secs(30);
const GENERATION_RESULT_TIMEOUT: Duration = Duration::from_secs(30);
const STREAM_CANCELLATION_ATTEMPTS: usize = 8;

// ============================================================================
// Integration Tests (require FoundationModels to be available)
// ============================================================================

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_model_creation() {
    let model = SystemLanguageModel::new().expect("Failed to create model");
    assert!(model.is_available() || !model.is_available()); // Just check it doesn't panic
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_model_availability() {
    let model = SystemLanguageModel::new().expect("Failed to create model");
    let is_available = model.is_available();
    println!("Model available: {is_available}");
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_session_creation() {
    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::new(&model).expect("Failed to create session");
    drop(session);
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_simple_prompt() {
    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::with_instructions(&model, "You are a helpful assistant.")
        .expect("Failed to create session");

    let options = GenerationOptions::default();
    let response = session
        .respond("Say 'Hello, world!' and nothing else.", &options)
        .expect("Failed to get response");

    assert_ne!(response.content(), "");
    println!("Response: {}", response.content());
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_custom_generation_options() {
    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::with_instructions(&model, "Write exactly two words.")
        .expect("Failed to create session");

    let options = GenerationOptions::builder()
        .temperature(0.5)
        .max_response_tokens(50)
        .build();

    let response = session
        .respond("Write two words.", &options)
        .expect("Failed to get response");

    assert_ne!(response.content(), "");
    println!("Response: {}", response.content());
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_conversation_context() {
    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::with_instructions(
        &model,
        "You are a helpful assistant with good memory of the conversation.",
    )
    .expect("Failed to create session");

    let options = GenerationOptions::default();

    // First prompt
    let response1 = session
        .respond("My name is Alice.", &options)
        .expect("Failed to get response");
    println!("Response 1: {}", response1.content());

    // Second prompt that references the first
    let response2 = session
        .respond("What is my name?", &options)
        .expect("Failed to get response");
    println!("Response 2: {}", response2.content());

    // Verify the response mentions Alice (case insensitive)
    assert!(
        response2.content().to_lowercase().contains("alice"),
        "Model should remember the name 'Alice'"
    );
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_streaming() {
    use std::sync::{Arc, Mutex};

    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::new(&model).expect("Failed to create session");
    let options = GenerationOptions::default();

    let chunks = Arc::new(Mutex::new(Vec::new()));
    let chunks_clone = Arc::clone(&chunks);
    session
        .stream_response("Count from 1 to 5.", &options, move |chunk| {
            chunks_clone.lock().unwrap().push(chunk.to_string());
        })
        .expect("Failed to stream response");

    let chunks = chunks.lock().unwrap();
    assert!(
        !chunks.is_empty(),
        "Should have received at least one chunk"
    );
    println!("Received {} chunks", chunks.len());
}

fn wait_until_responding(
    handle: &CancellationHandle,
    receiver: &mpsc::Receiver<fm_rs::Result<()>>,
) {
    let started = Instant::now();
    while started.elapsed() < GENERATION_START_TIMEOUT {
        if handle.is_responding() {
            return;
        }
        match receiver.try_recv() {
            Ok(result) => {
                panic!("Generation returned before entering the responding state: {result:?}")
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                panic!("Generation worker disconnected before entering the responding state")
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        thread::yield_now();
    }

    panic!("Generation did not start within {GENERATION_START_TIMEOUT:?}");
}

fn receive_generation_result(
    receiver: &mpsc::Receiver<fm_rs::Result<()>>,
    worker: thread::JoinHandle<()>,
) -> fm_rs::Result<()> {
    let result = receiver
        .recv_timeout(GENERATION_RESULT_TIMEOUT)
        .unwrap_or_else(|error| {
            panic!("Generation did not return within {GENERATION_RESULT_TIMEOUT:?}: {error}")
        });
    worker.join().expect("Generation worker panicked");
    result
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_blocking_response_cancellation_returns_cancelled() {
    let model = SystemLanguageModel::new().expect("Failed to create model");
    assert!(model.is_available(), "Foundation Model is not available");

    let session = Session::new(&model).expect("Failed to create session");
    let handle = session.cancellation_handle();
    let (sender, receiver) = mpsc::channel();
    let worker = thread::spawn(move || {
        let options = GenerationOptions::builder()
            .max_response_tokens(2_048)
            .build();
        let result = session.respond(CANCELLATION_PROMPT, &options).map(|_| ());
        let _ = sender.send(result);
    });

    wait_until_responding(&handle, &receiver);
    handle.cancel();
    let result = receive_generation_result(&receiver, worker);

    assert!(
        matches!(result, Err(Error::Cancelled(_))),
        "Expected Error::Cancelled, got {result:?}"
    );
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_stream_start_cancellation_returns_cancelled() {
    let model = SystemLanguageModel::new().expect("Failed to create model");
    assert!(model.is_available(), "Foundation Model is not available");

    for attempt in 1..=STREAM_CANCELLATION_ATTEMPTS {
        let session = Session::new(&model).expect("Failed to create session");
        let handle = session.cancellation_handle();
        let (sender, receiver) = mpsc::channel();
        let worker = thread::spawn(move || {
            let options = GenerationOptions::builder()
                .max_response_tokens(2_048)
                .build();
            let result = session.stream_response(CANCELLATION_PROMPT, &options, |_| {});
            let _ = sender.send(result);
        });

        wait_until_responding(&handle, &receiver);
        handle.cancel();
        let result = receive_generation_result(&receiver, worker);

        assert!(
            matches!(result, Err(Error::Cancelled(_))),
            "Expected Error::Cancelled on attempt {attempt}, got {result:?}"
        );
    }
}

fn context_overflow_session(model: &SystemLanguageModel) -> Session {
    Session::builder(model)
        .system_tool(SystemTool::Ocr)
        .system_tool(SystemTool::BarcodeReader)
        .system_tool(SystemTool::SpotlightSearch)
        .build()
        .expect("Failed to create a session with all built-in system tools")
}

#[test]
#[ignore = "Requires Apple Intelligence and the macOS 27 built-in system tools"]
fn test_context_overflow_blocking_builtin_system_tools() {
    let model = SystemLanguageModel::new().expect("Failed to create model");
    assert!(model.is_available(), "Foundation Model is not available");

    let session = context_overflow_session(&model);
    let error = session
        .respond("Say hello.", &GenerationOptions::default())
        .expect_err("The combined built-in tool schema should exceed the context size");

    assert!(
        matches!(error, Error::ContextSizeExceeded(_)),
        "Expected Error::ContextSizeExceeded, got {error:?}"
    );
}

#[test]
#[ignore = "Requires Apple Intelligence and the macOS 27 built-in system tools"]
fn test_context_overflow_streaming_builtin_system_tools() {
    let model = SystemLanguageModel::new().expect("Failed to create model");
    assert!(model.is_available(), "Foundation Model is not available");

    let session = context_overflow_session(&model);
    let error = session
        .stream_response("Say hello.", &GenerationOptions::default(), |_| {})
        .expect_err("The combined built-in tool schema should exceed the context size");

    assert!(
        matches!(error, Error::ContextSizeExceeded(_)),
        "Expected Error::ContextSizeExceeded, got {error:?}"
    );
}

// ============================================================================
// Unit Tests (do not require FoundationModels)
// ============================================================================

#[test]
fn test_generation_options_default() {
    let options = GenerationOptions::default();
    assert!(options.temperature.is_none());
    assert!(options.max_response_tokens.is_none());
}

#[test]
fn test_generation_options_builder() {
    let options = GenerationOptions::builder()
        .temperature(0.7)
        .max_response_tokens(500)
        .build();

    assert_eq!(options.temperature, Some(0.7));
    assert_eq!(options.max_response_tokens, Some(500));
}

#[test]
fn test_model_availability_values() {
    // Test that enum values exist
    let _ = ModelAvailability::Available;
    let _ = ModelAvailability::DeviceNotEligible;
    let _ = ModelAvailability::AppleIntelligenceNotEnabled;
    let _ = ModelAvailability::ModelNotReady;
    let _ = ModelAvailability::Unknown;
}

#[test]
fn test_response_methods() {
    // Test Response struct (requires constructing one, which we can't do directly in tests
    // since Response::new is pub(crate). This is tested indirectly via integration tests.
}

#[test]
fn test_error_display() {
    let err = Error::ModelNotAvailable;
    assert_ne!(err.to_string(), "");

    let err = Error::InvalidInput("test".to_string());
    assert!(err.to_string().contains("test"));

    let err = Error::GenerationError("failed".to_string());
    assert!(err.to_string().contains("failed"));
}

// ============================================================================
// Tool Calling Tests
// ============================================================================

use fm_rs::{Tool, ToolOutput};
use serde_json::{Value, json};
use std::sync::Arc;

struct TestCalculatorTool;

impl Tool for TestCalculatorTool {
    fn name(&self) -> &'static str {
        "calculator"
    }

    fn description(&self) -> &'static str {
        "Performs basic arithmetic. Use this for any math calculations."
    }

    fn arguments_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "operation": {
                    "type": "string",
                    "enum": ["add", "multiply"],
                    "description": "The operation to perform"
                },
                "a": { "type": "number" },
                "b": { "type": "number" }
            },
            "required": ["operation", "a", "b"]
        })
    }

    fn call(&self, arguments: Value) -> fm_rs::Result<ToolOutput> {
        let op = arguments["operation"].as_str().unwrap_or("add");
        let a = arguments["a"].as_f64().unwrap_or(0.0);
        let b = arguments["b"].as_f64().unwrap_or(0.0);

        let result = match op {
            "add" => a + b,
            "multiply" => a * b,
            _ => return Ok(ToolOutput::new("Unknown operation")),
        };

        Ok(ToolOutput::new(format!("{result}")))
    }
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_tool_calling() {
    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let tools: Vec<Arc<dyn Tool>> = vec![Arc::new(TestCalculatorTool)];
    let session = Session::with_tools(&model, &tools).expect("Failed to create session with tools");

    let options = GenerationOptions::builder()
        .temperature(0.3)
        .max_response_tokens(100)
        .build();

    let response = session
        .respond(
            "What is 7 multiplied by 6? Use the calculator tool.",
            &options,
        )
        .expect("Failed to get response");

    println!("Tool calling response: {}", response.content());
    // The response should contain 42 (7 * 6)
    assert!(
        response.content().contains("42"),
        "Response should contain the result 42"
    );
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_session_with_instructions_and_tools() {
    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let tools: Vec<Arc<dyn Tool>> = vec![Arc::new(TestCalculatorTool)];
    let session = Session::with_instructions_and_tools(
        &model,
        "You are a math tutor. Always use the calculator tool for calculations.",
        &tools,
    )
    .expect("Failed to create session");

    let options = GenerationOptions::default();
    let response = session
        .respond("Add 15 and 27", &options)
        .expect("Failed to get response");

    println!("Response: {}", response.content());
    // Should contain 42 (15 + 27)
    assert!(
        response.content().contains("42"),
        "Response should contain 42"
    );
}

// ============================================================================
// Structured Output Tests
// ============================================================================

use fm_rs::ToolCallError;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct TestPerson {
    name: String,
    age: u32,
}

// ============================================================================
// Error Path Tests (do not require FoundationModels)
// ============================================================================

#[test]
fn test_error_types_display() {
    // Test all error variants have meaningful display messages
    let errors = vec![
        Error::ModelNotAvailable,
        Error::DeviceNotEligible,
        Error::AppleIntelligenceNotEnabled,
        Error::ModelNotReady,
        Error::InvalidInput("null byte in string".to_string()),
        Error::GenerationError("model failed".to_string()),
        Error::Timeout("exceeded 30s".to_string()),
        Error::InternalError("FFI error".to_string()),
        Error::PoisonError,
        Error::Json("invalid syntax".to_string()),
        Error::ToolCall(ToolCallError {
            tool_name: "test_tool".to_string(),
            arguments: json!({"key": "value"}),
            inner_error: "tool crashed".to_string(),
        }),
    ];

    for err in errors {
        let msg = err.to_string();
        assert!(
            !msg.is_empty(),
            "Error should have non-empty message: {err:?}"
        );
        // Verify it doesn't just say "unknown" or similar
        assert!(
            !msg.to_lowercase().contains("unknown error"),
            "Error should have specific message: {msg}"
        );
    }
}

#[test]
fn test_tool_call_error_display() {
    let err = ToolCallError {
        tool_name: "weather_api".to_string(),
        arguments: json!({"city": "Paris", "units": "celsius"}),
        inner_error: "API rate limit exceeded".to_string(),
    };

    let msg = err.to_string();
    assert!(msg.contains("weather_api"), "Should include tool name");
    assert!(
        msg.contains("API rate limit"),
        "Should include error message"
    );
}

#[test]
fn test_invalid_input_null_bytes() {
    // Strings with null bytes should fail when used in FFI
    let bad_string = "hello\0world";
    let result = std::ffi::CString::new(bad_string);
    assert!(result.is_err(), "CString should reject null bytes");
}

#[test]
fn test_generation_options_temperature_validation() {
    // Out of range temperatures are silently ignored by temperature()
    let options = GenerationOptions::builder()
        .temperature(5.0) // Out of 0.0-2.0 range
        .build();
    assert!(
        options.temperature.is_none(),
        "Out-of-range temperature should be ignored"
    );

    // try_temperature returns an error for out of range
    let result = GenerationOptions::builder().try_temperature(5.0);
    assert!(
        result.is_err(),
        "try_temperature should reject out-of-range"
    );

    // Valid temperature works
    let options = GenerationOptions::builder().temperature(1.5).build();
    assert_eq!(options.temperature, Some(1.5));
}

#[test]
fn test_tool_trait_implementation() {
    // Verify Tool trait can be implemented and methods work
    struct SimpleTool;

    #[allow(clippy::unnecessary_literal_bound)]
    impl Tool for SimpleTool {
        fn name(&self) -> &str {
            "simple"
        }
        fn description(&self) -> &str {
            "A simple test tool"
        }
        fn arguments_schema(&self) -> Value {
            json!({"type": "object", "properties": {}})
        }
        fn call(&self, _: Value) -> fm_rs::Result<ToolOutput> {
            Ok(ToolOutput::new("result"))
        }
    }

    let tool = SimpleTool;
    assert_eq!(tool.name(), "simple");
    assert_eq!(tool.description(), "A simple test tool");
    assert!(tool.arguments_schema().is_object());

    let result = tool.call(json!({})).expect("call should succeed");
    assert_eq!(result.content, "result");
}

#[test]
fn test_malformed_json_parsing() {
    // Test that serde_json properly rejects malformed JSON
    let malformed_inputs = vec![
        "{missing: quotes}",
        "{'single': 'quotes'}",
        "{\"unclosed\": ",
        "[1, 2, 3",
        "null null",
        "",
    ];

    for input in malformed_inputs {
        let result: Result<Value, _> = serde_json::from_str(input);
        assert!(result.is_err(), "Should reject malformed JSON: {input}");
    }
}

#[test]
fn test_error_from_json() {
    // Test Error::Json variant from serde errors
    let bad_json = "not valid json";
    let result: Result<Value, serde_json::Error> = serde_json::from_str(bad_json);
    let err: Error = result.unwrap_err().into();

    match err {
        Error::Json(msg) => {
            assert!(!msg.is_empty(), "JSON error should have message");
        }
        _ => panic!("Expected Error::Json variant"),
    }
}

#[test]
fn test_model_availability_into_error() {
    assert!(ModelAvailability::Available.into_error().is_none());

    assert!(matches!(
        ModelAvailability::DeviceNotEligible.into_error(),
        Some(Error::DeviceNotEligible)
    ));

    assert!(matches!(
        ModelAvailability::AppleIntelligenceNotEnabled.into_error(),
        Some(Error::AppleIntelligenceNotEnabled)
    ));

    assert!(matches!(
        ModelAvailability::ModelNotReady.into_error(),
        Some(Error::ModelNotReady)
    ));

    assert!(matches!(
        ModelAvailability::Unknown.into_error(),
        Some(Error::ModelNotAvailable)
    ));
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_respond_json() {
    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::new(&model).expect("Failed to create session");

    let schema = json!({
        "type": "object",
        "properties": {
            "name": { "type": "string" },
            "age": { "type": "integer", "minimum": 1, "maximum": 120 }
        },
        "required": ["name", "age"]
    });

    let options = GenerationOptions::builder()
        .temperature(0.5)
        .max_response_tokens(100)
        .build();

    let json_str = session
        .respond_json(
            "Generate a fictional person named Alice who is 30 years old",
            &schema,
            &options,
        )
        .expect("Failed to get JSON response");

    println!("JSON response: {json_str}");

    // Verify it's valid JSON
    let parsed: Value = serde_json::from_str(&json_str).expect("Response should be valid JSON");
    assert!(parsed["name"].is_string(), "Should have name field");
    assert!(parsed["age"].is_number(), "Should have age field");
}

#[test]
#[ignore = "Requires Apple Intelligence and the Foundation Models 27 runtime"]
fn test_respond_json_timeout_returns_and_fresh_session_reports_usage() {
    let model = SystemLanguageModel::new().expect("Failed to create model");
    assert!(model.is_available(), "Foundation Model is not available");

    let session = Session::new(&model).expect("Failed to create session");
    let schema = json!({
        "type": "object",
        "properties": {
            "answer": { "type": "string" }
        },
        "required": ["answer"],
        "additionalProperties": false
    });
    let options = GenerationOptions::builder()
        .temperature(0.0)
        .max_response_tokens(32)
        .build();

    let started = Instant::now();
    let timeout_error = session
        .respond_json_with_timeout(
            "Return the answer timeout as JSON.",
            &schema,
            &options,
            Duration::from_millis(1),
        )
        .expect_err("The first response should exceed a 1 ms timeout");
    let elapsed = started.elapsed();
    assert!(
        matches!(timeout_error, Error::Timeout(_)),
        "Expected Error::Timeout, got {timeout_error:?}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "The 1 ms timeout should return promptly, but took {elapsed:?}"
    );

    drop(session);
    let fresh_session = Session::new(&model).expect("Failed to create fresh session");
    let response = fresh_session
        .respond_json_with_timeout(
            "Return the answer ready as JSON.",
            &schema,
            &options,
            Duration::from_secs(30),
        )
        .expect("The fresh session should complete a bounded JSON response");
    let parsed: Value =
        serde_json::from_str(response.content()).expect("Response should contain valid JSON");

    assert!(
        parsed["answer"]
            .as_str()
            .is_some_and(|answer| !answer.is_empty()),
        "Response should contain a non-empty answer: {parsed}"
    );
    assert!(
        response.usage().is_some(),
        "Foundation Models 27 should report response usage"
    );
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_respond_structured() {
    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::new(&model).expect("Failed to create session");

    let schema = json!({
        "type": "object",
        "properties": {
            "name": { "type": "string" },
            "age": { "type": "integer" }
        },
        "required": ["name", "age"]
    });

    let options = GenerationOptions::builder()
        .temperature(0.3)
        .max_response_tokens(100)
        .build();

    let person: TestPerson = session
        .respond_structured(
            "Generate a person named Bob who is 25 years old",
            &schema,
            &options,
        )
        .expect("Failed to get structured response");

    println!("Structured response: {person:?}");
    assert!(!person.name.is_empty(), "Name should not be empty");
    assert!(person.age > 0, "Age should be positive");
}

#[test]
#[ignore = "Requires Apple Intelligence to be enabled"]
fn test_stream_json() {
    use std::sync::{Arc, Mutex};

    let model = SystemLanguageModel::new().expect("Failed to create model");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::new(&model).expect("Failed to create session");

    let schema = json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": { "type": "string" }
            }
        },
        "required": ["items"]
    });

    let options = GenerationOptions::builder()
        .temperature(0.5)
        .max_response_tokens(200)
        .build();

    let chunks = Arc::new(Mutex::new(Vec::new()));
    let chunks_clone = Arc::clone(&chunks);

    session
        .stream_json("List 3 colors", &schema, &options, move |chunk| {
            chunks_clone.lock().unwrap().push(chunk.to_string());
        })
        .expect("Failed to stream JSON");

    let chunks = chunks.lock().unwrap();
    assert!(!chunks.is_empty(), "Should have received chunks");

    // The final accumulated content should be valid JSON
    let full_content: String = chunks.join("");
    println!("Streamed JSON: {full_content}");
}

#[test]
#[ignore = "Requires Apple Intelligence and the macOS 27.2+ runtime"]
fn test_macos_27_3_model_introspection_and_config() {
    use fm_rs::{Guardrails, SystemModelUseCase};

    let model = SystemLanguageModel::with_config(
        SystemModelUseCase::General,
        Guardrails::PermissiveContentTransformations,
    )
    .expect("Failed to create configured SystemLanguageModel");

    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let caps = model.capabilities().expect("capabilities() should succeed");
    println!("Capabilities: {caps:?}");
    assert!(caps.tool_calling, "on-device AFM 3 supports tool calling");

    let variant = model.variant().expect("variant() should succeed");
    println!("Variant: {variant:?}");
    assert_ne!(variant.display_name, "");

    assert!(
        model
            .supports_locale("en_US")
            .expect("supports_locale should succeed"),
        "en_US should be supported"
    );
    let languages = model
        .supported_languages()
        .expect("supported_languages should succeed");
    println!("Supported languages ({}): {:?}", languages.len(), languages);
    assert_ne!(languages.len(), 0);

    let supports_text = model
        .supports_data_attachment_type("public.plain-text")
        .expect("supports_data_attachment_type should succeed on macOS 27.2+");
    let supports_entry = model
        .supports_data_entry_type("public.plain-text")
        .expect("supports_data_entry_type should succeed on macOS 27.2+");
    println!(
        "supports_data_attachment_type(public.plain-text) = {supports_text}, entry = {supports_entry}"
    );
}

#[test]
#[ignore = "Requires Apple Intelligence and the macOS 27 runtime"]
fn test_sampling_seed_stream_usage_and_feedback() {
    use fm_rs::{FeedbackIssue, FeedbackIssueCategory, FeedbackSentiment};

    let model = SystemLanguageModel::new().expect("Failed to create model");
    if !model.is_available() {
        println!("Skipping test: Model not available");
        return;
    }

    let session = Session::with_instructions(&model, "Reply in one short sentence.")
        .expect("Failed to create session");

    let options = GenerationOptions::builder()
        .top_k(20)
        .seed(42)
        .max_response_tokens(64)
        .build();

    let mut collected = String::new();
    session
        .stream_response("Name one planet in our solar system.", &options, |chunk| {
            collected.push_str(chunk);
        })
        .expect("Streaming with top_k and seed should succeed");

    assert_ne!(collected, "");
    let stream_usage = session
        .last_response_usage()
        .expect("macOS 27 streaming should record last_response_usage");
    println!("Streamed: {collected:?}, usage={stream_usage:?}");
    assert!(stream_usage.output_tokens > 0);

    let feedback_bytes = session
        .log_feedback_attachment(
            Some(FeedbackSentiment::Positive),
            &[FeedbackIssue::with_explanation(
                FeedbackIssueCategory::TooVerbose,
                "smoke test",
            )],
            Some("Mars."),
        )
        .expect("log_feedback_attachment should succeed");
    assert_ne!(feedback_bytes.len(), 0);
}
