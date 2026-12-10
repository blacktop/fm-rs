//! Python wrappers for `GenerationOptions` and Sampling.

use pyo3::prelude::*;

/// Sampling strategy for token generation.
#[pyclass(eq, eq_int, module = "fm", from_py_object)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sampling {
    /// Greedy sampling: always pick the most likely token.
    Greedy,
    /// Random sampling with temperature.
    Random,
}

impl From<Sampling> for fm_rs::Sampling {
    fn from(s: Sampling) -> Self {
        match s {
            Sampling::Greedy => fm_rs::Sampling::Greedy,
            Sampling::Random => fm_rs::Sampling::Random,
        }
    }
}

impl From<fm_rs::Sampling> for Sampling {
    fn from(s: fm_rs::Sampling) -> Self {
        match s {
            fm_rs::Sampling::Greedy => Sampling::Greedy,
            fm_rs::Sampling::Random => Sampling::Random,
        }
    }
}

/// Options that control how the model generates its response.
///
/// Example:
///     options = GenerationOptions(temperature=0.7, `max_response_tokens=500`)
#[pyclass(module = "fm", from_py_object)]
#[derive(Debug, Clone, Default)]
pub struct GenerationOptions {
    inner: fm_rs::GenerationOptions,
}

#[pymethods]
impl GenerationOptions {
    /// Creates a new `GenerationOptions` instance.
    ///
    /// Args:
    ///     temperature: Temperature for sampling (0.0-2.0). Higher values produce more random outputs.
    ///     sampling: Sampling strategy (Greedy or Random).
    ///     `max_response_tokens`: Maximum number of tokens in the response.
    ///     `top_k`: Top-k sampling cutoff (must be > 0).
    ///     `probability_threshold`: Nucleus (top-p) sampling threshold in (0.0, 1.0].
    ///     seed: Random seed for reproducible generation when using random sampling.
    ///     `tool_calling_mode`: "allowed", "required", or "disallowed"
    ///         (macOS/iOS 27+; ignored on older SDKs and runtimes).
    #[new]
    #[pyo3(signature = (*, temperature=None, sampling=None, max_response_tokens=None, top_k=None, probability_threshold=None, seed=None, tool_calling_mode=None))]
    fn new(
        temperature: Option<f64>,
        sampling: Option<Sampling>,
        max_response_tokens: Option<u32>,
        top_k: Option<u32>,
        probability_threshold: Option<f64>,
        seed: Option<u64>,
        tool_calling_mode: Option<&str>,
    ) -> PyResult<Self> {
        let tool_calling_mode = match tool_calling_mode {
            None => None,
            Some("allowed") => Some(fm_rs::ToolCallingMode::Allowed),
            Some("required") => Some(fm_rs::ToolCallingMode::Required),
            Some("disallowed") => Some(fm_rs::ToolCallingMode::Disallowed),
            Some(other) => {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "tool_calling_mode must be 'allowed', 'required', or 'disallowed', got '{other}'"
                )));
            }
        };
        // Validate temperature if provided
        if let Some(temp) = temperature
            && !(0.0..=2.0).contains(&temp)
        {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "Temperature must be between 0.0 and 2.0",
            ));
        }
        if let Some(k) = top_k
            && k == 0
        {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "top_k must be greater than 0",
            ));
        }
        if let Some(threshold) = probability_threshold
            && (!threshold.is_finite() || threshold <= 0.0 || threshold > 1.0)
        {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "probability_threshold must be in (0.0, 1.0]",
            ));
        }

        let inner = fm_rs::GenerationOptions {
            temperature,
            sampling: sampling.map(Into::into),
            max_response_tokens,
            top_k,
            probability_threshold,
            seed,
            tool_calling_mode,
        };

        Ok(Self { inner })
    }

    /// Temperature for sampling (0.0-2.0).
    #[getter]
    fn temperature(&self) -> Option<f64> {
        self.inner.temperature
    }

    /// Sampling strategy.
    #[getter]
    fn sampling(&self) -> Option<Sampling> {
        self.inner.sampling.map(Into::into)
    }

    /// Maximum number of tokens in the response.
    #[getter]
    fn max_response_tokens(&self) -> Option<u32> {
        self.inner.max_response_tokens
    }

    /// Top-k sampling cutoff.
    #[getter]
    fn top_k(&self) -> Option<u32> {
        self.inner.top_k
    }

    /// Nucleus (top-p) sampling threshold.
    #[getter]
    fn probability_threshold(&self) -> Option<f64> {
        self.inner.probability_threshold
    }

    /// Random seed for reproducible sampling.
    #[getter]
    fn seed(&self) -> Option<u64> {
        self.inner.seed
    }

    fn __repr__(&self) -> String {
        let mut parts = Vec::new();
        if let Some(t) = self.inner.temperature {
            parts.push(format!("temperature={t}"));
        }
        if let Some(s) = self.inner.sampling {
            let s_str = match s {
                fm_rs::Sampling::Greedy => "Sampling.Greedy",
                fm_rs::Sampling::Random => "Sampling.Random",
            };
            parts.push(format!("sampling={s_str}"));
        }
        if let Some(m) = self.inner.max_response_tokens {
            parts.push(format!("max_response_tokens={m}"));
        }
        if let Some(k) = self.inner.top_k {
            parts.push(format!("top_k={k}"));
        }
        if let Some(p) = self.inner.probability_threshold {
            parts.push(format!("probability_threshold={p}"));
        }
        if let Some(s) = self.inner.seed {
            parts.push(format!("seed={s}"));
        }
        format!("GenerationOptions({})", parts.join(", "))
    }
}

impl GenerationOptions {
    /// Returns a reference to the inner fm-rs `GenerationOptions`.
    pub fn inner(&self) -> &fm_rs::GenerationOptions {
        &self.inner
    }
}
