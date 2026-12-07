//! Contextual CLI diagnostics. Only fixed codes and explicit local paths/options
//! are displayed. Remote bodies, credential values and arbitrary argv are not.
use crate::{Error, ErrorContext, cli::Args};
use serde_json::{Value, json};

pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(500).collect()
}
// Flag names are useful context; attached values and key-like/oversized names
// are not. Never include an arbitrary credential-bearing argument in output.
fn safe_option(option: &str) -> bool {
    option.starts_with("--")
        && option.len() <= 32
        && option[2..]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'-')
        && !["secret", "token", "password", "api-key"]
            .iter()
            .any(|s| option.contains(s))
}

pub fn registration_command(args: Option<&Args>) -> String {
    let network = args.and_then(|a| a.get("--network")).unwrap_or("mainnet");
    let (netuid, chain) = if network == "testnet" {
        (566, "test")
    } else {
        (117, "finney")
    };
    let name = |key, fallback| {
        args.and_then(|a| a.get(key))
            .filter(|v| {
                !v.is_empty()
                    && v.len() <= 80
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            .unwrap_or(fallback)
    };
    format!(
        "btcli subnet register --netuid {netuid} --subtensor.network {chain} --wallet.name {} --wallet.hotkey {}",
        name("--wallet", "<wallet>"),
        name(
            "--hotkey",
            if args.is_some_and(|a| a.get("--wallet").is_some()) {
                "default"
            } else {
                "<hotkey>"
            }
        )
    )
}

pub fn diagnostic(error: &Error, args: Option<&Args>) -> Value {
    if error.0 == "file_not_found"
        && let Some(ErrorContext::File(path)) = &error.1
        && let Ok(home) = std::env::var("HOME")
        && let Some(out) = wallet_file_diagnostic(
            path,
            &std::path::Path::new(&home).join(".bittensor/wallets"),
        )
    {
        return out;
    }
    if ["profile_not_initialized", "profile_credentials_missing"].contains(&error.0) {
        return crate::miner::profile_diagnostic(error);
    }
    let command = args
        .map(|a| crate::cli_help::public_name(&a.command))
        .filter(|c| crate::cli_help::COMMANDS.contains(c))
        .unwrap_or("");
    let help = if command.is_empty() {
        "Run everycli help for available commands and examples.".into()
    } else {
        format!("Run everycli help {command} for options and an example.")
    };
    let (message, next) = match error.0 {
        "alibaba_workspace_required" | "invalid_alibaba_workspace" | "workspace_requires_alibaba" => (
            "Alibaba Model Studio requires a valid Singapore workspace ID with its API key.".into(),
            "Run everycli set-api-keys --provider alibaba --workspace YOUR_WORKSPACE_ID, or enter the workspace ID in the local setup page. Use an API key from that same workspace and region.".into(),
        ),
        "terms_acceptance_required" => ("Accept the current Miner Terms before joining or enabling new work. --yes does not accept legal terms.".into(), format!("Run everycli terms to read them, then everycli terms --accept-terms {} for the same hotkey/profile, or rerun the command interactively. You must obtain required provider resale permissions and negotiate discounts directly.", crate::terms::VERSION)),
        "terms_review_changed" => ("The selected hotkey or Miner Terms changed after review. No acceptance was recorded.".into(), "Refresh the setup guide and review the current terms for the selected hotkey before accepting.".into()),
        "terms_version_changed" => ("The supplied terms version is no longer current. No acceptance was recorded.".into(), "Read everycli terms and explicitly accept its current version.".into()),
        "terms_hotkey_required" => ("Select a miner hotkey before accepting the Miner Terms.".into(), "Use --wallet NAME --hotkey NAME or --hotkey-file FILE, or check registration in the setup guide first.".into()),
        "invalid_terms_record" => ("The local terms acceptance record is invalid.".into(), "Keep the profile and report this error. No work-enabling action was performed.".into()),
        "replacement_not_supported" => ("This coordinator does not support safe worker replacement yet. No VM was created.".into(), "Update everycli and retry after the coordinator upgrade. Preserve your deletion journal.".into()),
        "active_jobs" => ("This miner still has active or unresolved jobs. No replacement VM was created.".into(), "Wait for those jobs to settle, then retry. Do not delete the local profile.".into()),
        "missing_option" | "missing_option_value" => {
            let option = match &error.1 { Some(ErrorContext::Option(o)) => o.as_str(), _ => "the required option" };
            (if error.0 == "missing_option" { format!("{command} needs {option}.") }
             else { format!("{option} needs a value.") }, help)
        }
        "unknown_command" => {
            let word = match &error.1 { Some(ErrorContext::Command(c)) => c.as_str(), _ => "" };
            let safe = !word.is_empty() && word.len() <= 24 && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
            let message = if safe { format!("Unknown command '{word}'.") } else { "Unknown command (unrecognized input omitted).".into() };
            let next = crate::cli_help::suggestion(word).map(|s| format!("Did you mean everycli {s}? Run everycli help {s}."))
                .unwrap_or_else(|| "Run everycli help to see available commands.".into());
            (message, next)
        }
        "invalid_fal_concurrency" => ("The fal concurrency limit must be a whole number from 1 to 5.".into(), "Run everycli fal-concurrency to view the current limit.".into()),
        "invalid_discount" => ("--discount-pct must be between 0 and 99.90, with at most two decimal places.".into(), "Example: everycli offer --model MODEL --discount-pct 10".into()),
        "conflicting_offer_options" => ("Offers cannot combine --discount-pct with --withdraw.".into(), "Choose a discount to set an offer, or --withdraw to remove it. Run everycli help offer for examples.".into()),
        "conflicting_batch_offer_options" => ("Choose one batch action: set a discount, keep saved discounts, or withdraw offers.".into(), "Do not combine --keep-discounts with --discount-pct or --withdraw. Run everycli help offer-batch for examples.".into()),
        "invalid_offer_batch" => (format!("Choose 1–{} distinct model IDs for this batch.", crate::miner::MAX_OFFER_BATCH), "Use everycli offers, then everycli offer-batch --models ID,ID --discount-pct 10.".into()),
        "worker_capabilities_required" => ("The coordinator needs a current model list from your worker.".into(), "Enable the default after your worker is online and has reported its models.".into()),
        "new_model_provider_unsupported" => ("This provider is unavailable for new model defaults.".into(), "Choose a provider listed by everycli auto-offers --json.".into()),
        "new_model_defaults_unsupported" => ("The coordinator does not advertise provider defaults for new models.".into(), "Check again after the coordinator update.".into()),
        "automatic_offer_result_unknown" => ("The automatic offer change was not confirmed.".into(), "Read everycli auto-offers in the same profile before another change. The policy may already be saved; the CLI did not retry it.".into()),
        "automatic_offer_check_timeout" => ("The coordinator did not finish checking automatic offers before the timeout. This command did not submit a policy change.".into(), "Wait briefly, then refresh Automatic offers or run everycli auto-offers. Your existing offers and policy are unchanged by this command; no cloud reconciliation is needed.".into()),
        "automatic_offers_not_supported" => ("This coordinator does not support automatic offers yet.".into(), "Keep manual offers or wait for the coordinator upgrade. No automatic policy was applied.".into()),
        "conflicting_automatic_offer_options" => ("Choose one automatic offer action.".into(), "Use --preview, --enable or --disable, or no flag to read status.".into()),
        "automatic_offer_provider_unsupported" => ("Automatic pricing is supported for Fal and OpenRouter only.".into(), "Other providers remain available for manual offers.".into()),
        "invalid_automatic_offer_limits" => ("Enter valid automatic offer limits.".into(), "Set a maximum discount, positive daily and job USD limits (up to six decimal places), and a cost buffer. The job limit must not exceed the daily limit.".into()),
        "invalid_automatic_offer_models" | "automatic_offer_pricing_unsupported" => ("Automatic pricing is incomplete for a selected model.".into(), "Select a reviewed model shown in Automatic offers. Unsupported billing units and unknown price components require manual review.".into()),
        "automatic_offer_preview_blocked" => ("A selected model has no safe automatic offer preview.".into(), "Run auto-offers --preview with the same limits to see each reason. No automatic policy was applied.".into()),
        "automatic_offer_policy_changed" => ("The automatic offer policy changed during review.".into(), "Read auto-offers status and review your selection again. No stale policy change was applied.".into()),
        "batch_offers_not_supported" => ("This coordinator does not support batch offers yet.".into(), "No offers were changed. Update the coordinator or use individual offers.".into()),
        "batch_offer_endpoint_unavailable" => ("The coordinator's batch-offer endpoint is unavailable, despite advertising batch support.".into(), "Run everycli offers to verify the current offers, then contact the coordinator operator. This request was not automatically retried or split into individual changes; changing API keys or redeploying the worker will not fix this.".into()),
        "offer_pricing_unavailable" => ("Pricing is temporarily unavailable for a selected model. No discounts were changed.".into(), "The coordinator needs to refresh its pricing. Refresh offers and try again once pricing is available; changing your discount or API keys will not fix this.".into()),
        "provider_model_unavailable" => ("A selected model is no longer available for new offers or work. No discounts were changed.".into(), "Refresh offers and choose a supported model. Existing offers can still be withdrawn; historical jobs are preserved.".into()),
        "offer_revision_conflict" | "offer_pricing_changed" => ("An offer or its pricing changed during review. Nothing in this batch was applied.".into(), "Refresh offers and review the batch again.".into()),
        "invalid_network" | "unknown_network" => ("Invalid --network. Use mainnet or testnet.".into(), "Example: everycli doctor --network mainnet".into()),
        "invalid_history_limit" => ("Job history page size must be a whole number from 1 to 100.".into(), "Example: everycli jobs --limit 20".into()),
        "invalid_history_status" => ("Unknown job history status.".into(), "Use all, active, completed, failed or cancelled.".into()),
        "invalid_history_cursor" => ("This history cursor is invalid or does not match the selected filters.".into(), "Start again without --cursor, then keep the same status and model when loading the next page.".into()),
        "invalid_history_model" | "invalid_history_query" | "history_summary_conflict" => ("Job history filters are invalid. --summary cannot be combined with page filters.".into(), "Run everycli help jobs for supported filters.".into()),
        "invalid_job_history" => ("The coordinator returned history in an unsupported format. No work was submitted.".into(), "Check the CLI/coordinator versions; use everycli jobs --summary for model counts.".into()),
        "unknown_provider" => ("Unknown provider.".into(), format!("Use --provider NAME. Valid providers: {}.", crate::onboarding::credential_providers().join(", "))),
        "hidden_input_required_or_use_stdin_with_provider" => ("Key entry needs an interactive terminal.".into(), "Run everycli set-api-keys in a terminal, or use --provider NAME --stdin to read one key from a pipe. Never put the key in command arguments.".into()),
        "stdin_requires_provider" => ("--stdin needs --provider NAME.".into(), "Pipe one key into everycli set-api-keys --provider NAME --stdin.".into()),
        "stdin_requires_pipe" => ("--stdin needs piped input, not a terminal.".into(), "Pipe one key into the command, or omit --stdin to use a hidden terminal prompt.".into()),
        "empty_credential" => ("The key was empty. Nothing was saved.".into(), "Provide a non-empty key with --provider NAME --stdin, or run everycli set-api-keys in a terminal.".into()),
        "credential_too_short" => ("That key looks too short (minimum 10 characters).".into(), "Nothing was saved. Copy the full API key from the provider and try again; do not share it here.".into()),
        "compute_limit_required" => ("--max-hourly-usd must be a number greater than 0 and at most 100 (USD per hour of compute).".into(), "Example: everycli deploy --max-hourly-usd 0.05. Storage costs extra; this is not a total budget.".into()),
        "confirmation_required" => (format!("{command} needs confirmation, but no interactive terminal is available."), "Review the operation, then add --yes to approve it non-interactively (also required with --json).".into()),
        "setup_requires_terminal" => ("New setup needs an interactive terminal and does not accept --yes or --json. setup --continue also rejects --yes.".into(), "For automation, run register-hotkey, set-api-keys --provider NAME --stdin, init, then deploy --max-hourly-usd N --yes separately. For an existing deployment, setup --continue --json reads only its checklist.".into()),
        "setup_existing_deployment" => ("An existing or uncertain deployment was found. Setup will not create another VM.".into(), "Use the original management profile. Run everycli status; use everycli reconcile for an uncertain operation. After reconciliation, everycli setup --continue shows the remaining checklist without deploying.".into()),
        "setup_no_deployment" => ("There is no local deployment to continue.".into(), "For a new miner, run everycli setup in a terminal. If already deployed elsewhere, use the original management profile; do not create another VM.".into()),
        "setup_continue_options" => ("setup --continue only reads the existing deployment checklist.".into(), "Use the original --network and --state-dir, optionally with --json. Omit wallet, provider and hosting-limit options; no deployment will be created.".into()),
        "setup_status_unavailable" => ("Setup could not verify whether this hotkey already has a deployed worker.".into(), "No new deployment was attempted. Check everycli status and resolve the coordinator error before continuing.".into()),
        "setup_deployment_incomplete" => ("Setup did not confirm a completed deployment.".into(), "Preserve the profile and run everycli status and everycli reconcile before retrying.".into()),
        "hotkey_not_registered" => {
            let network = args.and_then(|a| a.get("--network")).unwrap_or("mainnet");
            let subnet = if network == "testnet" { 566 } else { 117 };
            (format!("This hotkey is not registered on {network} SN{subnet}. No VM was created."),
             format!("Register with the wallet that owns this hotkey (registration may cost TAO):\n{}\nThen rerun {}. No chain transaction was submitted by everycli.", registration_command(args), if command == "setup" { "everycli setup" } else { "everycli register-hotkey and everycli init" }))
        }
        "file_not_found" => ("File not found.".into(), "Check the file path and the current OS user. Do not share the file contents.".into()),
        "file_permission_denied" => ("Cannot read this file: permission denied.".into(), "Use the file owner; do not make private keys world-readable.".into()),
        "insecure_file" => ("This private file has unsafe ownership or permissions.".into(), "Use the file owner and owner-only permissions (0600).".into()),
        "invalid_arguments" | "invalid_option" | "unexpected_argument" => {
            let subject = if command.is_empty() { "this command" } else { command };
            let message = match &error.1 {
                Some(ErrorContext::Option(option)) if safe_option(option) => format!("Unsupported option {option} for {subject}."),
                _ => format!("Invalid arguments for {subject}; an option or extra argument is not supported (unrecognized input omitted)."),
            };
            (message, help)
        }
        "local_hotkey_required_use_wallet_or_hotkey_file" | "hotkey_address_or_wallet_required" => ("Select a hotkey first.".into(), "Use --wallet NAME --hotkey NAME, or --hotkey-file FILE. For a public membership check only, register-hotkey also accepts --hotkey-ss58 ADDRESS.".into()),
        "enrollment_failed_no_vm_created" => ("Enrollment failed; the service did not provide a recognized reason. No VM was created.".into(), "Check everycli register-hotkey, connectivity and the CLI version. This error alone does not mean the hotkey is unregistered.".into()),
        "enrollment_timeout" => ("The coordinator timed out while checking enrollment. No VM was created.".into(), "Retry the same init command with the same wallet and hotkey when the coordinator is healthy. You do not need to register again.".into()),
        "chain_lookup_unavailable" => ("The coordinator could not verify finalized subnet membership.".into(), "Retry enrollment when the chain connection recovers. This does not mean the hotkey is unregistered; no VM was created.".into()),
        "enrollment_busy" => ("The coordinator is processing other enrollment requests.".into(), "Wait briefly, then retry the same command with the same wallet and hotkey. No VM was created.".into()),
        "enrollment_expired" | "enrollment_replayed" | "enrollment_domain_mismatch" => ("The enrollment challenge expired, was already used, or belongs to an earlier coordinator release.".into(), "Rerun the same init command to obtain a fresh challenge. Keep the same wallet and hotkey; no VM was created.".into()),
        "hotkey_ownership_required" => ("The coordinator could not verify this hotkey's enrollment signature.".into(), "Check the selected wallet and hotkey file. No VM was created; never send the wallet file or private key to support.".into()),
        "replacement_os_retired" => ("Phala no longer offers the OS image this deleted VM was built on. No VM was created.".into(), "Run everycli update, then everycli reconnect: it confirms the old VM is gone and fetches the current reviewed deployment. Then run everycli deploy again. Do not bypass the image hash check.".into()),
        "deployment_os_unavailable" => ("Phala no longer lists the OS image approved by EveryFrame. No VM was created.".into(), "Retry after EveryFrame publishes a reviewed replacement OS policy. Keep the same wallet and hotkey.".into()),
        "os_catalog_changed" => ("Phala no longer lists the OS image in this signed profile. No VM was created.".into(), "Run everycli reconnect to fetch the current reviewed deployment, then retry deploy. If reconnect reports deployment_os_unavailable, wait for EveryFrame to publish a reviewed replacement OS policy.".into()),
        "deployment_catalog_unavailable" => ("The service could not verify Phala's OS catalog. No replacement was issued.".into(), if ["init","setup"].contains(&command) { "Retry the same setup command when the service recovers. Keep the same wallet and hotkey; no VM was created.".into() } else { "Retry reconnect when connectivity returns. Your existing workload binding was not retired.".into() }),
        "deleted_workload_reconnect_required" => ("The coordinator still has an old VM binding for this profile.".into(), "Run everycli reconnect. If you deleted the VM, recovery will ask you to confirm retiring its old authorization. No VM is created automatically.".into()),
        "recovery_target_changed" => ("The workload binding changed before recovery completed.".into(), "Run everycli status and reconnect again to inspect the current binding. Do not repeat a cloud deployment blindly.".into()),
        "recovery_active_jobs" => ("This miner still has active or uncertain jobs. Its deployment cannot be retired yet.".into(), "Wait for reconciliation, then retry reconnect. Recovery does not discard paid work.".into()),
        "recovery_worker_still_online" => ("The old worker is still online or has unfinished work. Missing-workload recovery was refused.".into(), "Check the Phala workspace and stop the existing worker normally. A wrong-workspace API key can make a live VM appear missing.".into()),
        "remote_workload_exists_use_original_profile" => ("The bound VM still exists in Phala. It was not retired.".into(), "Use the original management profile, or explicitly delete that VM before replacing it.".into()),
        "public_release_not_available" => ("The requested public CLI release is not available.".into(), "Check the official GitHub releases and try again after publication.".into()),
        "worker_update_conflicting_options" => ("worker-update accepts only one of --check, --release or --abort.".into(), "Use everycli worker-update --check for automatic discovery, --abort to cancel an unfinished update, or --release FILE for the advanced manual flow.".into()),
        "worker_update_original_profile_required" => ("This update needs the original VM management profile, including its deployment journal and provider keys.".into(), "Run everycli worker-update on the device/profile used to deploy this VM. Do not redeploy from a fresh profile.".into()),
        "worker_update_uncertain_operation" => ("A cloud operation was recorded but its result is uncertain. It was not repeated.".into(), "Keep this profile and inspect everycli status and the existing VM in Phala. Reconcile the recorded operation before continuing; do not redeploy or delete the journal.".into()),
        "update_compose_mismatch" => ("Phala's prepared configuration does not match the signed worker release. The update was not committed and the hash check was not bypassed.".into(), "Run everycli reconcile to verify the old worker is unchanged. Then retry with a corrected signed release, or use everycli stop. Keep the profile; do not redeploy.".into()),
        "unapproved_running_compose" => ("The VM's running configuration does not match the signed configuration saved in this profile.".into(), "Run everycli reconcile to check for a known signed update or a corrected environment order. If it still fails, keep the profile and report the miner ID; do not restart, redeploy, or repeat the update.".into()),
        "update_provision_state_changed" => ("The existing VM no longer matches the unchanged worker expected before this update.".into(), "Keep this profile and inspect everycli status and the VM in Phala. No preparation, commit or restart was repeated. Do not delete the journal.".into()),
        "existing_cloud_workload" => ("Your Phala account already has a worker for this miner, probably deployed from another computer or an earlier setup.".into(), "Run everycli status to see its app ID. Keep using it from the computer that deployed it, or delete it with everycli delete --app-id ID and deploy again.".into()),
        "deployment_already_recorded" => ("This profile already manages a worker.".into(), "Use everycli status. To replace it, delete it with everycli delete --app-id ID, then deploy again.".into()),
        "cloud_workload_not_found" => ("No worker with that app ID and this miner's name is in your Phala account.".into(), "It may already be deleted. Run everycli status to list current workers.".into()),
        "invalid_worker_label" => ("A worker label must be 1 to 64 characters, without control characters.".into(), "Choose a shorter name, for example studio-worker-1.".into()),
        "credential_not_saved" => ("No key is saved for this provider yet.".into(), "Paste a key and save it first.".into()),
        "invalid_port" => ("--port must be a number from 1024 to 65535.".into(), "Run everycli ui without --port to use 47117 or the next free port.".into()),
        "ui_port_unavailable" => ("No local port was free for the UI.".into(), "Stop the other everycli ui, or choose one with everycli ui --port N.".into()),
        "public_catalog_unavailable" => ("Public model discovery is not available on this coordinator yet.".into(), "No VM or generation was created. An initialized profile can still use everycli offers to view its signed model catalog.".into()),
        "conflicting_auto_update_options" => ("Choose either --enable or --disable, not both.".into(), "Run everycli auto-update to view the current setting.".into()),
        "invalid_auto_update_settings" => ("The automatic CLI update settings file is invalid.".into(), "Run everycli auto-update --enable or --disable to save a valid setting. Miner profiles are separate and unchanged.".into()),
        "worker_update_state_changed" | "invalid_worker_update_journal" => ("Worker state changed outside the saved update, or its journal does not match this profile.".into(), "Inspect everycli status before continuing. Preserve the profile and update journal; do not create another VM.".into()),
        "worker_update_miner_disabled" => ("The coordinator has disabled this miner. The update will not override that setting.".into(), "The update is saved and work remains paused. Resolve the disabled status before rerunning everycli worker-update.".into()),
        "update_signature_missing" => ("This release has no publisher signature for your platform's binary. Nothing was installed and your current everycli is unchanged.".into(), "Retry later in case the release is still being published. If it persists, report it to EveryFrame; do not install an unsigned binary.".into()),
        "update_signature_invalid" => ("The downloaded binary's publisher signature does not verify against everycli's built-in release key for this version. Nothing was installed and your current everycli is unchanged.".into(), "Do not install this download. Retry later, and report it to EveryFrame if it persists; it can indicate a tampered or mispublished release.".into()),
        "cargo_install_update_disabled" => ("This everycli was installed with cargo install (a source build), so everycli update and auto-update leave it to cargo.".into(), "Run cargo install again to upgrade it, or cargo uninstall everyframe-miner and use the documented installer for automatic updates. everycli update --check still works.".into()),
        // v0.6.0 recovery messages (kept contiguous for easy merging).
        "operation_locked" => ("Another everycli operation holds this miner profile's lock, so this command did not run.".into(), "Check the running operation in everycli ui or the other terminal and wait for it to finish. Then continue the saved worker update if one is pending. An idle UI does not need to be closed. Do not delete profile or lock files.".into()),
        "encryption_key_changed" => ("Phala returned an encryption key that differs from the key saved for this VM.".into(), "For an attested dstack 0.5.15 worker, run everycli reconnect --refresh-encryption-key from the same profile and review the verified change before applying provider keys.".into()),
        "phala_key_refresh_not_supported" | "invalid_phala_encryption_key_proof" => ("The app's current encryption key could not be verified for refresh.".into(), "Check everycli status in the original profile and share the error code with the operator. Keep the saved pin and the existing VM.".into()),
        "resume_not_ready" => ("This profile is not ready to resume work yet.".into(), "Check everycli status. If a worker update is unfinished, continue it with everycli worker-update (Worker → Continue worker update in the UI). Otherwise finish key activation and fresh attestation first. Do not redeploy.".into()),
        "hotkey_delegation_expired_reinitialize" => ("This profile's hotkey authorization has expired. Your VM and saved API keys are unchanged.".into(), "Renew it with the same hotkey: everycli init --wallet <wallet> --hotkey default (or --hotkey-file FILE), then run everycli apply-api-keys to install the new worker authorization.".into()),
        "reconciliation_required" => ("A previous cloud operation in this profile did not finish, so this command did not run. Saved keys were not changed.".into(), "Run everycli reconcile in this same profile. If a worker update was in progress, run everycli worker-update to continue it or everycli worker-update --abort to cancel it. Do not delete profile files or deploy another VM.".into()),
        "update_not_observed" => ("Phala has not confirmed the worker update: the VM still reports the previous release. No update request was repeated.".into(), "Wait a few minutes and run everycli reconcile again. If the VM keeps the previous release, run everycli worker-update --abort to cancel the update and keep the current worker.".into()),
        "update_in_progress_cannot_abort" => ("The VM is already switching to the new worker release, so the update can no longer be cancelled.".into(), "Wait until the VM is running again, then run everycli worker-update to finish the update (or everycli worker-update --abort to close it and keep the new release).".into()),
        "unsafe_install_permissions" | "update_locked_or_directory_not_writable" => ("The CLI install directory is not safely writable or another update is running.".into(), "Check directory ownership and the .everycli-update.lock directory. No installed binary was replaced.".into()),
        _ if crate::diagnostics::message(error.0).is_some() => {
            let d = crate::diagnostics::value(error.0);
            let next = if ["init", "reconnect"].contains(&command) && error.0.starts_with("http_") {
                "Enrollment did not finish locally. Keep the same wallet and profile, and retry this command once the coordinator is healthy. No VM was created by this command.".into()
            } else if ["init", "register-hotkey"].contains(&command) && ["request_timeout", "connection_failed", "dns_failed", "remote_request_failed"].contains(&error.0) {
                "Check network connectivity and retry this setup step. No VM was created.".into()
            } else { d["next"].as_str().unwrap().into() };
            (d["message"].as_str().unwrap().into(), next)
        }
        _ => (format!("{}.", error.0.replace('_', " ")), help),
    };
    let mut out = json!({"ok":false,"error":error.0,"message":message,"next":next});
    if let Some(ErrorContext::OperationCause(cause)) = &error.1 {
        out["cause"] = json!(crate::diagnostics::safe_code(cause));
        out["message"] = json!(format!(
            "{} Cause: {}.",
            out["message"].as_str().unwrap_or("Operation failed."),
            crate::diagnostics::safe_code(cause)
        ));
    }
    if let Some(ErrorContext::AutomaticOfferIssues(issues)) = &error.1 {
        let safe: Vec<_> = issues.iter().take(64).filter(|(model, _)|
            crate::provider_prices::model_request(model).is_some()
        ).map(|(model, reason)| json!({"model":model,"status":"blocked","reason":crate::automatic_offers::safe_preview_reason(reason)})).collect();
        if !safe.is_empty() {
            out["automaticOfferIssues"] = json!(safe);
            out["next"] = json!(
                "Review the listed models. Keep models without verified prices on manual offers, or retry after the provider price check recovers. No automatic policy was applied."
            );
        }
    }
    if let Some(ErrorContext::Phala(detail)) = &error.1 {
        out["phala"] = detail.value();
        out["message"] = json!(format!(
            "{}\n{}",
            out["message"].as_str().unwrap_or(""),
            detail.summary()
        ));
    }
    if let Some(ErrorContext::File(path)) = &error.1 {
        out["file"] = json!(clean(&path.to_string_lossy()));
    }
    if let Some(ErrorContext::Option(option)) = &error.1
        && safe_option(option)
    {
        out["option"] = json!(option);
    }
    if error.0 == "hotkey_not_registered" {
        out["registrationCommand"] = json!(registration_command(args));
    }
    out
}

/// Discover directory names only, never wallet/key contents or symlink targets.
/// Other missing files and permission errors keep their original diagnostics.
pub fn wallet_file_diagnostic(path: &std::path::Path, root: &std::path::Path) -> Option<Value> {
    use std::{fs, io::ErrorKind};
    let relative = path.strip_prefix(root).ok()?;
    let parts = relative
        .iter()
        .map(|p| p.to_str())
        .collect::<Option<Vec<_>>>()?;
    let valid_name = |name: &str| {
        !name.is_empty()
            && name.len() <= 80
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    if parts.len() != 3 || parts[1] != "hotkeys" || !valid_name(parts[0]) || !valid_name(parts[2]) {
        return None;
    }
    crate::state::no_symlink(root).ok()?;
    match fs::symlink_metadata(root.join(parts[0])) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return None,
    }
    let mut wallets = vec![];
    match fs::read_dir(root) {
        Ok(entries) => {
            for entry in entries.take(1000).flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir())
                    && let Ok(name) = entry.file_name().into_string()
                    && valid_name(&name)
                {
                    wallets.push(name);
                }
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    wallets.sort();
    wallets.truncate(100);
    let available = if wallets.is_empty() {
        "No wallets found in this directory.".to_string()
    } else {
        format!("Available wallets (up to 100): {}.", wallets.join(", "))
    };
    Some(json!({
        "ok":false,"error":"wallet_not_found",
        "message":format!("Wallet ‘{}’ not found.", parts[0]),
        "wallet":parts[0],"availableWallets":wallets,
        "walletDirectory":clean(&root.to_string_lossy()),
        "next":format!("{available}\nWallet directory: {}\nUse --wallet NAME for an available wallet, or --hotkey-file FILE for a wallet stored elsewhere. Check that you are using the correct OS user.", clean(&root.to_string_lossy()))
    }))
}
