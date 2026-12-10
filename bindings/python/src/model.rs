//! Python wrapper for `SystemLanguageModel` and `ModelAvailability`.

use std::sync::Arc;

use pyo3::prelude::*;

use crate::error::to_py_err;

/// Represents the availability status of a `FoundationModel`.
#[pyclass(eq, eq_int, module = "fm", from_py_object)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelAvailability {
    /// Model is available and ready to use.
    Available,
    /// Device is not eligible for Apple Intelligence.
    DeviceNotEligible,
    /// Apple Intelligence is not enabled in system settings.
    AppleIntelligenceNotEnabled,
    /// Model is not ready (downloading or other system reasons).
    ModelNotReady,
    /// Unavailability for an unknown reason.
    Unknown,
}

impl From<fm_rs::ModelAvailability> for ModelAvailability {
    fn from(a: fm_rs::ModelAvailability) -> Self {
        match a {
            fm_rs::ModelAvailability::Available => ModelAvailability::Available,
            fm_rs::ModelAvailability::DeviceNotEligible => ModelAvailability::DeviceNotEligible,
            fm_rs::ModelAvailability::AppleIntelligenceNotEnabled => {
                ModelAvailability::AppleIntelligenceNotEnabled
            }
            fm_rs::ModelAvailability::ModelNotReady => ModelAvailability::ModelNotReady,
            _ => ModelAvailability::Unknown,
        }
    }
}

/// Capabilities advertised by a Foundation Models 27+ model.
#[pyclass(module = "fm", from_py_object)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelCapabilities {
    inner: fm_rs::ModelCapabilities,
}

#[pymethods]
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "PyO3 #[pymethods] receivers must borrow &self"
)]
impl ModelCapabilities {
    /// Whether the model accepts image attachments.
    #[getter]
    fn vision(&self) -> bool {
        self.inner.vision
    }

    /// Whether the model supports guided / structured generation.
    #[getter]
    fn guided_generation(&self) -> bool {
        self.inner.guided_generation
    }

    /// Whether the model supports extended reasoning.
    #[getter]
    fn reasoning(&self) -> bool {
        self.inner.reasoning
    }

    /// Whether the model supports tool calling.
    #[getter]
    fn tool_calling(&self) -> bool {
        self.inner.tool_calling
    }

    fn __repr__(&self) -> String {
        format!(
            "ModelCapabilities(vision={}, guided_generation={}, reasoning={}, tool_calling={})",
            self.inner.vision,
            self.inner.guided_generation,
            self.inner.reasoning,
            self.inner.tool_calling
        )
    }
}

/// Variant metadata for the on-device `SystemLanguageModel` (Foundation Models 27+).
#[pyclass(module = "fm", from_py_object)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelVariant {
    display_name: String,
    kind: &'static str,
}

#[pymethods]
impl ModelVariant {
    /// Human-readable variant display name.
    #[getter]
    fn display_name(&self) -> &str {
        &self.display_name
    }

    /// Variant identifier ("core3", "`core_advanced3`", or "unknown").
    #[getter]
    fn kind(&self) -> &str {
        self.kind
    }

    fn __repr__(&self) -> String {
        format!(
            "ModelVariant(display_name={:?}, kind={:?})",
            self.display_name, self.kind
        )
    }
}

/// The system language model provided by Apple Intelligence.
///
/// This is the main entry point for using on-device AI capabilities.
///
/// Example:
///     model = `SystemLanguageModel()`
///     if `model.is_available`:
///         print("Model is ready to use!")
#[pyclass(module = "fm", from_py_object)]
#[derive(Clone)]
pub struct SystemLanguageModel {
    inner: Arc<fm_rs::SystemLanguageModel>,
}

#[pymethods]
impl SystemLanguageModel {
    /// Creates a system language model.
    ///
    /// Args:
    ///     `use_case`: Optional use case ("general" or "`content_tagging`").
    ///     guardrails: Optional guardrails mode ("default" or "`permissive_content_transformations`").
    ///
    /// Raises:
    ///     `ModelNotAvailableError`: If the model cannot be created.
    ///     `ValueError`: If `use_case` or `guardrails` is unrecognized.
    #[new]
    #[pyo3(signature = (*, use_case=None, guardrails=None))]
    fn new(use_case: Option<&str>, guardrails: Option<&str>) -> PyResult<Self> {
        let model = if use_case.is_none() && guardrails.is_none() {
            fm_rs::SystemLanguageModel::new().map_err(to_py_err)?
        } else {
            let uc = match use_case.unwrap_or("general") {
                "general" => fm_rs::SystemModelUseCase::General,
                "content_tagging" => fm_rs::SystemModelUseCase::ContentTagging,
                other => {
                    return Err(pyo3::exceptions::PyValueError::new_err(format!(
                        "use_case must be 'general' or 'content_tagging', got '{other}'"
                    )));
                }
            };
            let gr = match guardrails.unwrap_or("default") {
                "default" => fm_rs::Guardrails::Default,
                "permissive_content_transformations" => {
                    fm_rs::Guardrails::PermissiveContentTransformations
                }
                other => {
                    return Err(pyo3::exceptions::PyValueError::new_err(format!(
                        "guardrails must be 'default' or 'permissive_content_transformations', got '{other}'"
                    )));
                }
            };
            fm_rs::SystemLanguageModel::with_config(uc, gr).map_err(to_py_err)?
        };
        Ok(Self {
            inner: Arc::new(model),
        })
    }

    /// Returns True if the model is available and ready to use.
    #[getter]
    fn is_available(&self) -> bool {
        self.inner.is_available()
    }

    /// Gets the current availability status of the model.
    ///
    /// Returns:
    ///     `ModelAvailability`: The availability status.
    #[getter]
    fn availability(&self) -> ModelAvailability {
        self.inner.availability().into()
    }

    /// Returns an error if the model is unavailable.
    ///
    /// Raises:
    ///     `DeviceNotEligibleError`: If device is not eligible.
    ///     `AppleIntelligenceNotEnabledError`: If Apple Intelligence is not enabled.
    ///     `ModelNotReadyError`: If model is not ready.
    ///     `ModelNotAvailableError`: If unavailable for unknown reason.
    fn ensure_available(&self) -> PyResult<()> {
        self.inner.ensure_available().map_err(to_py_err)
    }

    /// Returns the model context window size in tokens.
    ///
    /// Requires building fm-rs with the macOS/iOS 26.4 SDK or later; older
    /// build SDKs raise `UnsupportedPlatformError`. Pre-27 runtimes report
    /// the back-deployed default of 4096 tokens.
    ///
    /// Returns:
    ///     int: The context window size in tokens.
    ///
    /// Raises:
    ///     `UnsupportedPlatformError`: If the build SDK cannot report a size.
    fn context_size(&self) -> PyResult<u64> {
        self.inner.context_size().map_err(to_py_err)
    }

    /// Returns the capabilities advertised by this model (macOS/iOS 27+).
    fn capabilities(&self) -> PyResult<ModelCapabilities> {
        self.inner
            .capabilities()
            .map(|inner| ModelCapabilities { inner })
            .map_err(to_py_err)
    }

    /// Returns the active on-device model variant (macOS/iOS 27+).
    fn variant(&self) -> PyResult<ModelVariant> {
        let variant = self.inner.variant().map_err(to_py_err)?;
        let kind = match variant.kind {
            fm_rs::ModelVariantKind::Core3 => "core3",
            fm_rs::ModelVariantKind::CoreAdvanced3 => "core_advanced3",
            _ => "unknown",
        };
        Ok(ModelVariant {
            display_name: variant.display_name,
            kind,
        })
    }

    /// Checks whether the model supports the given locale identifier (e.g. "`en_US`").
    fn supports_locale(&self, locale_identifier: &str) -> PyResult<bool> {
        self.inner
            .supports_locale(locale_identifier)
            .map_err(to_py_err)
    }

    /// Returns the sorted BCP-47 language identifiers supported by this model.
    fn supported_languages(&self) -> PyResult<Vec<String>> {
        self.inner.supported_languages().map_err(to_py_err)
    }

    /// Checks whether the model supports attaching raw data of the given `UTType` (macOS/iOS 27.2+).
    fn supports_data_attachment_type(&self, uti: &str) -> PyResult<bool> {
        self.inner
            .supports_data_attachment_type(uti)
            .map_err(to_py_err)
    }

    /// Checks whether the model supports transcript data entries of the given `UTType` (macOS/iOS 27.2+).
    fn supports_data_entry_type(&self, uti: &str) -> PyResult<bool> {
        self.inner.supports_data_entry_type(uti).map_err(to_py_err)
    }

    fn __repr__(&self) -> String {
        let avail = match self.inner.availability() {
            fm_rs::ModelAvailability::Available => "Available",
            fm_rs::ModelAvailability::DeviceNotEligible => "DeviceNotEligible",
            fm_rs::ModelAvailability::AppleIntelligenceNotEnabled => "AppleIntelligenceNotEnabled",
            fm_rs::ModelAvailability::ModelNotReady => "ModelNotReady",
            _ => "Unknown",
        };
        format!("SystemLanguageModel(availability={avail})")
    }
}

impl SystemLanguageModel {
    /// Returns a reference to the inner fm-rs model wrapped in Arc.
    pub fn inner(&self) -> &Arc<fm_rs::SystemLanguageModel> {
        &self.inner
    }
}
