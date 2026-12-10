//! Fixed, non-secret diagnostics; never infer rejection from a lost response.
pub fn rejected(code: &str) -> Option<&'static str> {
    match code {
        "provider_auth_rejected" => Some("provider_auth_rejected"),
        "provider_billing_required" => Some("provider_billing_required"),
        "provider_budget_exhausted" => Some("provider_budget_exhausted"),
        "provider_budget_unverified" => Some("provider_capacity_limited"),
        "provider_capacity_limited" => Some("provider_capacity_limited"),
        "provider_content_rejected" => Some("provider_content_rejected"),
        "provider_invalid_request" | "alibaba_workspace_required" | "invalid_alibaba_workspace" => {
            Some("provider_invalid_request")
        }
        "http_401"
        | "vivix_auth_rejected"
        | "kling_auth_rejected"
        | "minimax_auth_rejected"
        | "wavespeed_auth_rejected" => Some("provider_auth_rejected"),
        "http_402"
        | "vivix_billing_required"
        | "fal_billing_required"
        | "kling_billing_required"
        | "pika_billing_required"
        | "wavespeed_billing_required"
        | "minimax_billing_required" => Some("provider_billing_required"),
        "submission_deadline_elapsed" => Some("provider_invalid_request"),
        "http_429"
        | "vivix_capacity_limited"
        | "kling_capacity_limited"
        | "pika_capacity_limited"
        | "wavespeed_capacity_limited"
        | "minimax_capacity_limited" => Some("provider_capacity_limited"),
        "provider_key_required" | "foundry_deployment_required" | "invalid_foundry_credentials" => {
            Some("provider_key_required")
        }
        // Catalog refusal happens before any paid provider request.
        "provider_model_unavailable" => Some("provider_model_unavailable"),
        "vivix_content_rejected"
        | "kling_content_rejected"
        | "pika_content_rejected"
        | "wavespeed_content_rejected"
        | "minimax_content_rejected" => Some("provider_content_rejected"),
        // Generic 403 may be moderation. It must never cause cross-miner retry.
        "http_400"
        | "http_403"
        | "http_404"
        | "http_405"
        | "http_422"
        | "vivix_invalid_parameters"
        | "kling_invalid_parameters"
        | "pika_invalid_parameters"
        | "wavespeed_invalid_parameters"
        | "minimax_invalid_parameters" => Some("provider_invalid_request"),
        // These local validation failures happen before a generation POST.
        "invalid_native_schema"
        | "native_prompt_mismatch"
        | "unbound_native_reference"
        | "unverified_native_reference"
        | "invalid_native_reference_slot"
        | "invalid_native_media_fields"
        | "invalid_native_media_prompt"
        | "invalid_native_media_references"
        | "invalid_native_image_format"
        | "invalid_native_image_count"
        | "invalid_native_image_background"
        | "invalid_native_image_compression"
        | "invalid_native_image_size"
        | "invalid_native_image_quality"
        | "invalid_native_video_format"
        | "invalid_native_video_voices"
        | "invalid_native_reference_format"
        | "invalid_native_keyframe"
        | "invalid_native_video_source"
        | "invalid_native_video_duration"
        | "invalid_native_audio_voice"
        | "invalid_native_audio_format"
        | "invalid_native_audio_parameter"
        | "invalid_native_audio_replacements"
        | "invalid_reference_role"
        | "invalid_reference_origin"
        | "invalid_reference_size"
        | "invalid_reference_type"
        | "invalid_reference_duration"
        | "invalid_reference_dimensions"
        | "reference_integrity_mismatch"
        | "google_file_mime_mismatch"
        | "google_file_size_mismatch"
        | "google_file_sha256_mismatch"
        | "reference_count_mismatch"
        | "unsupported_model_version" => Some("provider_invalid_request"),
        _ => None,
    }
}

/// Stable Pika job codes only; never retain the upstream message.
pub fn pika_error(code: &str) -> crate::Error {
    crate::Error(match code {
        "insufficient_balance"
        | "membership_required"
        | "cycle_limit_exceeded"
        | "admission_suspended"
        | "usage_limit_exceeded" => "pika_billing_required",
        "rate_limited" => "pika_capacity_limited",
        "content_moderation" => "pika_content_rejected",
        "invalid_input" => "pika_invalid_parameters",
        "provider_unavailable" => "pika_unavailable",
        _ => "pika_generation_failed",
    })
}
pub fn pika_http_error(status: u16, bytes: &[u8]) -> crate::Error {
    // A lost response or server error does not prove that submission was free.
    if (400..500).contains(&status)
        && status != 408
        && bytes.len() <= 64000
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes)
        && v["status"] == "failed"
        && v["id"].is_string()
        && let Some(code) = v["error"]["code"].as_str()
    {
        return pika_error(code);
    }
    crate::diagnostics::http_error(status)
}
/// Hosts whose 4xx error bodies are read for a refusal code. The failure code
/// itself still comes from the status (or the provider-specific parsers above).
pub const PROVIDER_ERROR_HOSTS: &[&str] = &[
    "api.vidu.com",
    "vidlab.ai",
    "api.aigateway.sh",
    "api.revana.si",
    "api.higgsfield.ai",
    "api.kie.ai",
    "api.piapi.ai",
    "api.stability.ai",
    "api.wavespeed.ai",
    "api.nanoapi.ai",
    "openrouter.ai",
    "api.openai.com",
    "api.x.ai",
    "agents.lumalabs.ai",
    "api.minimax.io",
    "api.bfl.ai",
    "api.replicate.com",
    "generativelanguage.googleapis.com",
    "api.dev.runwayml.com",
    "api.lumalabs.ai",
    "api.elevenlabs.io",
];
/// Tags a provider's 4xx failure with the refusal its body states. A 5xx, a
/// timeout or a rate limit stays untagged: those are not the provider's verdict
/// on the request.
pub fn with_body_refusal(
    error: crate::Error,
    status: u16,
    host: &str,
    bytes: &[u8],
) -> crate::Error {
    with_body_provider_error(error, status, host, bytes, &[])
}
pub fn with_body_provider_error(
    error: crate::Error,
    status: u16,
    host: &str,
    bytes: &[u8],
    secrets: &[String],
) -> crate::Error {
    let http_status = (400..=599).contains(&status).then_some(status);
    if bytes.len() > 64000 {
        return error.with_provider_error(http_status.map(|status| {
            crate::provider_error::ProviderError {
                http_status: Some(status),
                truncated: true,
                ..Default::default()
            }
        }));
    }
    let parsed = serde_json::from_slice::<serde_json::Value>(bytes).ok();
    let value = parsed
        .clone()
        .unwrap_or_else(|| serde_json::Value::String(String::from_utf8_lossy(bytes).into_owned()));
    let refusal = if (400..500).contains(&status) && !matches!(status, 408 | 429) {
        parsed.as_ref().and_then(|value| {
            crate::providers::refusal(
                if host == "api.wavespeed.ai" {
                    "wavespeed"
                } else if host == "api.dev.pika.art" {
                    "pika"
                } else {
                    ""
                },
                value,
            )
        })
    } else {
        None
    };
    let mut detail = crate::provider_error::extract(&value, secrets);
    if let Some(status) = http_status {
        detail
            .get_or_insert_with(crate::provider_error::ProviderError::default)
            .http_status = Some(status);
    }
    error.with_refusal(refusal).with_provider_error(detail)
}

/// Only the documented account-lock billing response is safe to fail over.
/// Generic 403 (including moderation) and 5xx are deliberately not reclassified.
pub fn fal_http_error(status: u16, bytes: &[u8]) -> crate::Error {
    if status == 403
        && bytes.len() <= 64000
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes)
        && let Some(detail) = v["detail"].as_str()
        && detail.starts_with("User is locked.")
        && detail.contains("Exhausted balance")
    {
        return crate::Error("fal_billing_required");
    }
    crate::diagnostics::http_error(status)
}
pub fn transient_poll(code: &str) -> bool {
    matches!(
        code,
        "request_timeout"
            | "connection_failed"
            | "dns_failed"
            | "remote_request_failed"
            | "response_read_failed"
            | "http_408"
            | "http_429"
            | "http_500"
            | "http_502"
            | "http_503"
            | "http_504"
            | "vivix_unavailable"
            | "kling_unavailable"
            | "kling_capacity_limited"
            | "wavespeed_unavailable"
            | "wavespeed_capacity_limited"
            | "provider_not_complete"
    )
}
/// Fixed codes from Kling's current API. Never expose upstream message text.
pub fn kling_error(code: i64) -> crate::Error {
    crate::Error(match code {
        1000..=1004 | 1103 => "kling_auth_rejected",
        1101 | 1102 => "kling_billing_required",
        1302 | 1303 => "kling_capacity_limited",
        1300 | 1301 => "kling_content_rejected",
        1200..=1203 | 1304 => "kling_invalid_parameters",
        5000..=5002 => "kling_unavailable",
        _ => "provider_rejected",
    })
}
pub fn kling_http_error(status: u16, bytes: &[u8]) -> crate::Error {
    // Contradictory bodies cannot turn ambiguous server failures into safe retries.
    if (400..500).contains(&status)
        && status != 408
        && bytes.len() <= 64000
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes)
        && let Some(code) = v["code"].as_i64().filter(|code| *code != 0)
    {
        return kling_error(code);
    }
    crate::diagnostics::http_error(status)
}
pub fn uncertain(code: &str) -> &'static str {
    match code {
        "request_timeout" => "request_timeout",
        "connection_failed" => "connection_failed",
        "remote_request_failed" => "remote_request_failed",
        "response_read_failed" => "response_read_failed",
        "invalid_provider_response" => "invalid_provider_response",
        "invalid_provider_ref" => "invalid_provider_ref",
        "http_500" | "http_502" | "http_503" | "http_504" | "vivix_unavailable" => {
            "provider_unavailable"
        }
        _ => "submission_unknown",
    }
}
pub fn vivix_error(code: i64) -> crate::Error {
    crate::Error(match code {
        10001 | 10003 => "vivix_auth_rejected",
        10004 | 10005 => "vivix_billing_required",
        10008 | 30008 => "vivix_capacity_limited",
        20004 | 20008 => "vivix_invalid_parameters",
        20005 => "vivix_job_not_found",
        30001 => "vivix_content_rejected",
        50001 | 50003 => "vivix_unavailable",
        _ => "provider_rejected",
    })
}
pub fn vivix_http_error(status: u16, bytes: &[u8]) -> crate::Error {
    // 5xx remains ambiguous even when a contradictory body contains a client code.
    if status < 500
        && bytes.len() <= 64000
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes)
        && let Some(code) = v["code"].as_i64().filter(|code| *code != 0)
    {
        return vivix_error(code);
    }
    crate::diagnostics::http_error(status)
}
/// Only documented MiniMax admission errors qualify as rejected submissions.
pub fn minimax_error(code: i64) -> crate::Error {
    crate::Error(match code {
        1004 | 2049 => "minimax_auth_rejected",
        1008 => "minimax_billing_required",
        1002 => "minimax_capacity_limited",
        1026 => "minimax_content_rejected",
        2013 => "minimax_invalid_parameters",
        _ => "provider_rejected",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fal_billing_is_not_confused_with_moderation_or_ambiguous_5xx() {
        let body=br#"{"detail":"User is locked. Reason: Exhausted balance. Top up your balance at fal.ai/dashboard/billing"}"#;
        assert_eq!(
            rejected(fal_http_error(403, body).0),
            Some("provider_billing_required")
        );
        assert_eq!(fal_http_error(500, body).0, "http_500");
        assert_eq!(
            fal_http_error(403, br#"{"detail":"Content blocked"}"#).0,
            "http_403"
        );
        assert_eq!(fal_http_error(403, b"malformed").0, "http_403");
    }
    #[test]
    fn vivix_non_success_envelopes_preserve_fixed_codes_not_messages() {
        assert_eq!(
            vivix_http_error(403, br#"{"code":30001,"message":"secret prompt"}"#).0,
            "vivix_content_rejected"
        );
        assert_eq!(
            vivix_http_error(403, br#"{"code":10003,"message":"secret key"}"#).0,
            "vivix_auth_rejected"
        );
        assert_eq!(
            vivix_http_error(402, br#"{"code":10005}"#).0,
            "vivix_billing_required"
        );
        assert_eq!(vivix_http_error(503, br#"{"code":10005}"#).0, "http_503");
        assert_eq!(vivix_http_error(403, b"invalid JSON").0, "http_403");
        assert_eq!(vivix_http_error(403, &vec![b'x'; 64001]).0, "http_403");
    }
    #[test]
    fn ambiguity_and_moderation_never_become_retryable_rejections() {
        assert_eq!(
            rejected("provider_model_unavailable"),
            Some("provider_model_unavailable")
        );
        for code in [
            "request_timeout",
            "http_408",
            "http_409",
            "http_500",
            "http_503",
            "invalid_provider_response",
            "invalid_provider_ref",
            "secret upstream body",
        ] {
            assert_eq!(rejected(code), None);
        }
        assert_eq!(rejected("http_403"), Some("provider_invalid_request"));
        assert_eq!(
            rejected(vivix_error(30001).0),
            Some("provider_content_rejected")
        );
        assert_eq!(uncertain("secret upstream body"), "submission_unknown");
        assert_eq!(
            rejected(vivix_error(10005).0),
            Some("provider_billing_required")
        );
    }
}
