pub mod asian_media;
mod asian_provider;
pub mod auto_update;
pub mod automatic_offers;
mod azure_foundry;
pub mod balances;
pub mod bfl;
pub mod catalog_adapters;
pub mod cli;
pub mod cli_errors;
pub mod cli_help;
pub mod cloud;
pub mod destination_diagnostics;
pub mod diagnostics;
pub mod display;
pub mod execution_diagnostics;
mod fal_happywan;
pub mod google;
pub mod google_settings;
pub mod gpt_image26;
mod gpt_image26_provider;
pub mod h3_image;
mod h3_image_provider;
pub mod health;
pub mod hotkey;
pub mod invitation;
pub mod job_history;
pub mod key_check;
mod kie_video;
pub mod miner;
pub mod model_availability;
pub mod models;
pub mod native_media;
mod native_provider;
pub mod native_schema;
mod native_websocket;
pub mod network;
pub mod offer_catalog;
pub mod onboarding;
mod ordinal_references;
pub mod phala_error;
mod pika_happywan;
pub mod protocol;
pub mod provider_budget;
pub mod provider_error;
pub mod provider_prices;
pub mod providers;
pub mod reconnect;
mod schema_provider;
pub mod seedance20;
pub mod seedance25_premium;
pub mod state;
pub mod studio_media;
pub mod studio_video;
pub mod ui;
pub mod update;
mod updater_enrollment;
pub mod updater_vm;
pub mod upgrade_notes;
mod vidu_stability;
pub mod wavespeed;
pub mod worker;
pub mod worker_auto_update;
pub mod worker_balances;
pub mod worker_catalog;
pub mod worker_diagnostic;
pub mod worker_heartbeat;
pub mod worker_pricing;
pub mod worker_progress;
pub mod worker_trace;
pub mod worker_update;
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorContext {
    RetryAfter(u64),
    File(std::path::PathBuf),
    Option(String),
    Command(String),
    /// A fixed local diagnostic code, never a remote response body.
    OperationCause(&'static str),
    Phala(Box<phala_error::PhalaError>),
    /// Known model identifiers and fixed reason codes, never upstream bodies.
    AutomaticOfferIssues(Vec<(String, String)>),
    /// Why a provider refused a job, as a fixed code from
    /// `providers::refusal`. Never provider text.
    Refusal(&'static str),
    Provider {
        refusal: Option<&'static str>,
        detail: Option<provider_error::ProviderError>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure(pub &'static str, pub Option<ErrorContext>);
pub type Error = Failure;
// Keep the existing code-only constructor; context is explicit and bounded.
// Raw provider responses and credential values are never retained here.
#[allow(non_snake_case)]
pub fn Error(code: &'static str) -> Error {
    Failure(code, None)
}
impl Failure {
    pub fn caused_by(mut self, cause: &Error) -> Self {
        self.1 = Some(ErrorContext::OperationCause(cause.0));
        self
    }
    pub fn at_file(mut self, path: &std::path::Path) -> Self {
        self.1 = Some(ErrorContext::File(path.to_path_buf()));
        self
    }
    pub fn option(mut self, option: &str) -> Self {
        self.1 = Some(ErrorContext::Option(option.into()));
        self
    }
    pub fn command(mut self, command: &str) -> Self {
        self.1 = Some(ErrorContext::Command(command.into()));
        self
    }
    /// Tags a provider failure with its refusal code. The failure code itself is
    /// unchanged, so classification, pausing and failover behave as before.
    pub fn with_refusal(mut self, refusal: Option<&'static str>) -> Self {
        if let Some(r) = refusal {
            if let Some(ErrorContext::Provider { refusal, .. }) = &mut self.1 {
                *refusal = Some(r);
            } else {
                self.1 = Some(ErrorContext::Refusal(r));
            }
        }
        self
    }
    pub fn with_provider_error(mut self, detail: Option<provider_error::ProviderError>) -> Self {
        if detail.is_some() {
            self.1 = Some(ErrorContext::Provider {
                refusal: self.refusal(),
                detail,
            });
        }
        self
    }
    pub fn provider_error(&self) -> Option<&provider_error::ProviderError> {
        match &self.1 {
            Some(ErrorContext::Provider { detail, .. }) => detail.as_ref(),
            _ => None,
        }
    }
    pub fn refusal(&self) -> Option<&'static str> {
        match &self.1 {
            Some(ErrorContext::Refusal(r)) => Some(*r),
            Some(ErrorContext::Provider { refusal, .. }) => *refusal,
            _ => None,
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Error {}
pub fn need(ok: bool, code: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error(code)) }
}
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
pub fn s(v: &serde_json::Value) -> Result<&str> {
    v.as_str().ok_or(Error("invalid_string"))
}
pub fn n(v: &serde_json::Value) -> Result<i64> {
    v.as_i64()
        .filter(|n| n.unsigned_abs() <= 9007199254740991)
        .ok_or(Error("invalid_integer"))
}
pub fn matches(pattern: &str, v: &serde_json::Value) -> bool {
    v.as_str().is_some_and(|s| {
        regex::Regex::new(&format!("^(?:{pattern})$")).is_ok_and(|r| r.is_match(s))
    })
}
pub mod submission;
pub mod terms;

pub mod studio_tools;

pub mod ltx25;

pub mod media_policy;
pub mod wav;
