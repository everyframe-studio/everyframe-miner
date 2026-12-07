use everyframe_miner::{automatic_offers, cli, display};
use serde_json::json;
fn args(extra: &[&str]) -> cli::Args {
    cli::parse(
        &[&["auto-offers"][..], extra]
            .concat()
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
    )
    .unwrap()
}
fn fields() -> Vec<&'static str> {
    vec![
        "--enable",
        "--provider",
        "fal",
        "--models",
        "studio/media/fal/xai/grok-imagine-image",
        "--max-discount-pct",
        "0",
        "--max-daily-usd",
        "1.000001",
        "--max-job-usd",
        "0.001001",
    ]
}
#[test]
fn exact_explicit_limits_required_and_zero_discount_allowed() {
    let a = args(&fields());
    cli::validate_args(&a).unwrap();
    let p = automatic_offers::limits(&a).unwrap();
    assert_eq!(p["dailyCapMicrousd"], 1000001);
    assert_eq!(p["jobCapMicrousd"], 1001);
    assert_eq!(p["maxDiscountBp"], 0);
    assert_eq!(p["bufferBp"], 2000);
    cli::validate_args(&args(&[])).unwrap();
    assert!(cli::validate_args(&args(&["--enable", "--provider", "fal"])).is_err());
}
#[test]
fn invalid_caps_scope_and_conflicting_flags_fail_before_network() {
    for (flag, value) in [
        ("--max-daily-usd", "0"),
        ("--max-job-usd", "2"),
        ("--max-job-usd", "0.0000001"),
        ("--max-job-usd", "1e-3"),
        ("--max-discount-pct", "100"),
        ("--buffer-pct", "NaN"),
        ("--models", "x,x"),
        ("--provider", "google"),
    ] {
        let mut f = fields();
        if let Some(i) = f.iter().position(|s| *s == flag) {
            f[i + 1] = value;
        } else {
            f.extend([flag, value]);
        }
        assert!(cli::validate_args(&args(&f)).is_err(), "{flag} {value}");
    }
    let mut f = fields();
    f.push("--disable");
    assert!(cli::validate_args(&args(&f)).is_err());
    assert!(
        cli::validate_args(&args(&["--disable", "--provider", "fal", "--models", "x"])).is_err()
    );
}
#[test]
fn terminal_preview_reports_paused_and_costs_without_claiming_income() {
    let text = display::render(
        "auto-offers",
        &json!({"preview":{"rows":[{"model":"test","status":"paused","reason":"automatic_offer_job_limit","estimatedCostMicrousd":250000}]}}),
    );
    assert!(text.contains("$0.250000"));
    assert!(text.contains("paused"));
    assert!(text.contains("No offer was changed"));
}

#[test]
fn preflight_timeout_diagnostic_does_not_suggest_cloud_reconciliation() {
    let value = everyframe_miner::cli_errors::diagnostic(
        &everyframe_miner::Error("automatic_offer_check_timeout"),
        Some(&args(&fields())),
    );
    assert!(
        value["message"]
            .as_str()
            .unwrap()
            .contains("did not submit")
    );
    assert!(
        value["next"]
            .as_str()
            .unwrap()
            .contains("everycli auto-offers")
    );
}

#[test]
fn blocked_preview_diagnostic_contains_only_known_models_and_safe_reasons() {
    let mut error = everyframe_miner::Error("automatic_offer_preview_blocked");
    error.1 = Some(everyframe_miner::ErrorContext::AutomaticOfferIssues(vec![
        (
            "studio/media/fal/blackforestlabs/flux-3".into(),
            "automatic_offer_price_placeholder".into(),
        ),
        (
            "studio/media/fal/xai/grok-imagine-image".into(),
            "RAW_SECRET".into(),
        ),
        ("https://secret.example/key".into(), "RAW_SECRET".into()),
    ]));
    let value = everyframe_miner::cli_errors::diagnostic(&error, Some(&args(&fields())));
    assert_eq!(value["automaticOfferIssues"].as_array().unwrap().len(), 2);
    assert_eq!(
        value["automaticOfferIssues"][1]["reason"],
        "automatic_offer_price_unavailable"
    );
    assert!(!value.to_string().contains("SECRET"));
    assert!(!value.to_string().contains("secret.example"));
    let text = display::render("error", &value);
    assert!(
        text.contains("studio/media/fal/blackforestlabs/flux-3: automatic_offer_price_placeholder")
    );
}

#[test]
fn new_model_defaults_are_explicit_and_independent_of_price_managed_bids() {
    for pct in ["0", "7.25", "99.90"] {
        cli::validate_args(&args(&[
            "--new-models",
            "--enable",
            "--provider",
            "wavespeed",
            "--discount-pct",
            pct,
        ]))
        .unwrap();
    }
    cli::validate_args(&args(&["--new-models", "--disable", "--provider", "fal"])).unwrap();
    for invalid in [
        vec!["--new-models", "--enable", "--provider", "fal"],
        vec![
            "--new-models",
            "--enable",
            "--provider",
            "fal",
            "--discount-pct",
            "100",
        ],
        vec![
            "--new-models",
            "--disable",
            "--provider",
            "fal",
            "--discount-pct",
            "5",
        ],
        vec![
            "--new-models",
            "--enable",
            "--provider",
            "fal",
            "--discount-pct",
            "5",
            "--models",
            "x",
        ],
        vec!["--new-models", "--preview", "--provider", "fal"],
    ] {
        assert!(cli::validate_args(&args(&invalid)).is_err());
    }
}
