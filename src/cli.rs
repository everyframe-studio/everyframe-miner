use crate::{
    Error, Result, invitation,
    miner::{Miner, read_secrets},
    need,
    network::PublicHttp,
    onboarding,
    state::{State, read_json},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, IsTerminal, Write},
    path::Path,
};
pub const HELP: &str = "everycli · EveryFrame miner tools

Usage: everycli COMMAND [options]

Setup: setup (guided), terms, register-hotkey, set-api-keys, remove-api-key, init, reconnect
Manage: health, doctor, status, providers, balances, offers, offer, offer-batch, fal-concurrency, auto-offers, jobs, earnings, deploy, activate,
        apply-api-keys, resume, worker-update, stop, start, reconcile, delete, logs, label
Browser: ui (local setup guide and status dashboard on 127.0.0.1)
CLI updates: update, auto-update (--enable / --disable)
Worker automation: worker-auto-update (--enable / --disable; isolated in-VM updater)

Options:
  --network mainnet|testnet (default mainnet SN117; testnet SN566)
  --state-dir DIR
  --wallet NAME --hotkey NAME (register-hotkey/init/reconnect; default hotkey: default)
  --hotkey-file FILE (alternative to wallet/name)
  --hotkey-ss58 ADDRESS (register-hotkey; public address only)
  --provider NAME (set-api-keys/remove-api-key; includes pika, kling, vivix, phala, fal-billing,
                   openrouter-billing; billing-only keys stay on this device)
  --publish (balances; sync amounts only for hotkey-only remote viewing)
  --stdin (set-api-keys --provider NAME; read one key from a pipe)
  --accept-terms VERSION (init/terms; explicit agreement, separate from --yes)
  --invitation FILE (init; optional legacy deployment import)
  --secrets-file FILE (init; optional legacy credential import)
  --release FILE (worker-update)
  --abort (worker-update; cancel an unfinished update, keep the running worker)
  --max-hourly-usd N (deploy/start; storage extra)
  --model ID --discount-pct PCT | --withdraw (offer)
  --models ID,ID --discount-pct PCT | --withdraw (offer-batch)
  --limit N --status all|active|completed|failed|cancelled --cursor CURSOR (jobs)
  --model ID (jobs; filter by model) --summary (jobs; all-time model counts)
  --drain-only (stop)
  --port N --no-open (ui)
  --force (stop; emergency cloud shutdown without coordinator)
  --app-id ID (delete; exact VM ID confirmation, irreversible storage deletion)
  --name NAME (label; local display name only)
  --yes --json --help --version

set-api-keys prompts privately; Enter keeps saved keys or skips missing keys. Local only.
apply-api-keys explicitly drains/restarts a reviewed worker; fresh admission required.
register-hotkey verifies finalized subnet membership; it does not register on-chain.
No Node.js, Python or GPU. Hotkey signs locally; no chain transaction or coldkey access.
Hosting/provider charges are real. No guaranteed earnings or automatic total spending cap.
";
#[derive(Clone)]
pub struct Args {
    pub command: String,
    pub options: HashMap<String, String>,
    pub flags: Vec<String>,
}
pub const UPDATE_HELP: &str = "\nCLI upgrades (no login required):\n  everycli update          Install the latest stable CLI\n  everycli update --check  Check without installing\nWorker upgrades:\n  everycli worker-update          Discover, update and restore previous state\n  everycli worker-update --check  Check without updating\n  everycli worker-update --release FILE  Advanced manual flow\n  everycli worker-update --abort  Cancel an unfinished update; keep the running worker\nCLI upgrades never update the deployed worker.\n";
const VALUE_OPTIONS: &[&str] = &[
    "--network",
    "--state-dir",
    "--accept-terms",
    "--terms-hotkey",
    "--terms-sha256",
    "--invitation",
    "--secrets-file",
    "--hotkey-file",
    "--wallet",
    "--hotkey",
    "--hotkey-ss58",
    "--provider",
    "--release",
    "--max-hourly-usd",
    "--model",
    "--models",
    "--discount-pct",
    "--max-discount-pct",
    "--buffer-pct",
    "--max-daily-usd",
    "--max-job-usd",
    "--port",
    "--app-id",
    "--name",
    "--limit",
    "--cursor",
    "--job-id",
    "--status",
];

pub const MINER_UPDATE_DEPRECATED: &str = "Note: `everycli miner update` is deprecated and will be removed; use `everycli worker-update`.";

/// One-line notice for a deprecated spelling that still runs. Only positional
/// words are inspected; option values are skipped and never echoed.
pub fn deprecation_notice(raw: &[String]) -> Option<&'static str> {
    let mut words = raw.iter();
    let mut positionals = vec![];
    while let Some(word) = words.next() {
        let key = word.split('=').next().unwrap_or("");
        if VALUE_OPTIONS.contains(&key) {
            if !word.contains('=') {
                words.next();
            }
            continue;
        }
        if !word.starts_with('-') {
            positionals.push(word.as_str());
        }
    }
    (positionals == ["miner", "update"]).then_some(MINER_UPDATE_DEPRECATED)
}

// Recover only a recognized command for parse-error help. Never echo positional
// values, unknown-option values or credentials as a command name.
pub fn diagnostic_context(raw: &[String]) -> Option<Args> {
    let mut words = raw.iter();
    while let Some(word) = words.next() {
        let key = word.split('=').next().unwrap_or("");
        if VALUE_OPTIONS.contains(&key) {
            if !word.contains('=') {
                words.next();
            }
            continue;
        }
        if word.starts_with('-') || ["miner", "help"].contains(&word.as_str()) {
            continue;
        }
        if !crate::cli_help::COMMANDS.contains(&word.as_str()) {
            return None;
        }
        let command = match word.as_str() {
            "update" => "self-update",
            "worker-update" => "update",
            c => c,
        };
        return Some(Args {
            command: command.into(),
            options: HashMap::new(),
            flags: vec![],
        });
    }
    None
}
impl Args {
    pub fn flag(&self, k: &str) -> bool {
        self.flags.iter().any(|v| v == k)
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.options.get(k).map(String::as_str)
    }
    pub fn required(&self, k: &str) -> Result<&str> {
        self.get(k).ok_or_else(|| Error("missing_option").option(k))
    }
}
pub fn parse(args: &[String]) -> Result<Args> {
    let mut out = Args {
        command: String::new(),
        options: HashMap::new(),
        flags: vec![],
    };
    let mut positionals = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if [
            "--help",
            "-h",
            "--version",
            "--json",
            "--yes",
            "--drain-only",
            "--withdraw",
            "--keep-discounts",
            "--check",
            "--stdin",
            "--publish",
            "--refresh-encryption-key",
            "--continue",
            "--enable",
            "--disable",
            "--no-open",
            "--force",
            "--abort",
            "--summary",
            "--preview",
            "--new-models",
        ]
        .contains(&a)
        {
            out.flags
                .push(if a == "-h" { "--help".into() } else { a.into() })
        } else if a.starts_with("--") {
            let (key, inline) = a
                .split_once('=')
                .map(|(k, v)| (k, Some(v)))
                .unwrap_or((a, None));
            need(VALUE_OPTIONS.contains(&key), "invalid_option").map_err(|e| e.option(key))?;
            let value = if let Some(v) = inline {
                v
            } else {
                i += 1;
                args.get(i)
                    .map(String::as_str)
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| Error("missing_option_value").option(key))?
            };
            need(!value.is_empty(), "missing_option_value").map_err(|e| e.option(key))?;
            out.options.insert(key.into(), value.into());
        } else {
            positionals.push(a)
        }
        i += 1
    }
    if positionals.first() == Some(&"help") {
        positionals.remove(0);
        out.flags.push("--help".into());
    }
    if out.flag("--version") || positionals.is_empty() || positionals == ["miner"] {
        return Ok(out);
    }
    if positionals == ["update"] {
        out.command = "self-update".into();
        if out.flag("--help") {
            return Ok(out);
        }
        for option in out.options.keys().chain(out.flags.iter()) {
            need(
                ["--check", "--json", "--yes"].contains(&option.as_str()),
                "invalid_option",
            )
            .map_err(|e| e.option(option))?;
        }
        out.command = "self-update".into();
        return Ok(out);
    }
    // Retain the old namespace only as a compatibility alias. Bare `update`
    // always upgrades the CLI; signed worker updates are explicitly named.
    let command = match positionals.as_slice() {
        ["worker-update"] => "update",
        [command] => *command,
        ["miner", command] => *command,
        _ => return Err(Error("unexpected_argument")),
    };
    need(
        [
            "terms",
            "init",
            "reconnect",
            "setup",
            "register-hotkey",
            "set-api-keys",
            "remove-api-key",
            "apply-api-keys",
            "doctor",
            "health",
            "status",
            "providers",
            "balances",
            "offers",
            "offer",
            "offer-batch",
            "auto-offers",
            "fal-concurrency",
            "jobs",
            "earnings",
            "deploy",
            "activate",
            "resume",
            "update",
            "stop",
            "start",
            "reconcile",
            "auto-update",
            "worker-auto-update",
            "ui",
            "delete",
            "logs",
            "label",
        ]
        .contains(&command),
        "unknown_command",
    )
    .map_err(|e| e.command(command))?;
    out.command = command.into();
    if out.flag("--help") {
        return Ok(out);
    }
    let allowed = match out.command.as_str() {
        "auto-update" => vec!["--enable", "--disable"],
        "fal-concurrency" => vec!["--limit"],
        "auto-offers" => vec![
            "--new-models",
            "--discount-pct",
            "--enable",
            "--disable",
            "--preview",
            "--provider",
            "--models",
            "--max-discount-pct",
            "--buffer-pct",
            "--max-daily-usd",
            "--max-job-usd",
        ],
        "worker-auto-update" => vec!["--enable", "--disable"],
        "setup" => vec![
            "--continue",
            "--wallet",
            "--hotkey",
            "--hotkey-file",
            "--provider",
            "--max-hourly-usd",
        ],
        "reconnect" => vec![
            "--hotkey-file",
            "--wallet",
            "--hotkey",
            "--refresh-encryption-key",
        ],
        "terms" => vec![
            "--accept-terms",
            "--terms-hotkey",
            "--terms-sha256",
            "--wallet",
            "--hotkey",
            "--hotkey-file",
        ],
        "init" => vec![
            "--accept-terms",
            "--invitation",
            "--secrets-file",
            "--hotkey-file",
            "--wallet",
            "--hotkey",
        ],
        "deploy" | "start" => vec!["--max-hourly-usd"],
        "register-hotkey" => vec!["--wallet", "--hotkey", "--hotkey-file", "--hotkey-ss58"],
        "set-api-keys" => vec!["--provider", "--stdin", "--workspace"],
        "remove-api-key" => vec!["--provider"],
        "balances" => vec!["--publish"],
        "jobs" => vec![
            "--limit",
            "--cursor",
            "--status",
            "--model",
            "--summary",
            "--job-id",
        ],
        "offer" => vec!["--model", "--discount-pct", "--withdraw"],
        "offer-batch" => vec![
            "--models",
            "--discount-pct",
            "--withdraw",
            "--keep-discounts",
        ],
        "update" => vec!["--release", "--check", "--abort"],
        "ui" => vec!["--port", "--no-open"],
        "stop" => vec!["--drain-only", "--force"],
        "delete" => vec!["--app-id"],
        "label" => vec!["--name"],
        _ => vec![],
    };
    if out.command == "auto-update" {
        for option in out.options.keys().chain(out.flags.iter()) {
            need(
                ["--enable", "--disable", "--json"].contains(&option.as_str()),
                "invalid_option",
            )
            .map_err(|e| e.option(option))?;
        }
        need(
            !(out.flag("--enable") && out.flag("--disable")),
            "conflicting_auto_update_options",
        )?;
    }
    for option in out
        .options
        .keys()
        .map(String::as_str)
        .chain(out.flags.iter().map(String::as_str))
    {
        need(
            ["--network", "--state-dir", "--yes", "--json"].contains(&option)
                || allowed.contains(&option),
            "invalid_option",
        )
        .map_err(|e| e.option(option))?
    }
    if out.command == "reconnect" && out.flag("--refresh-encryption-key") {
        for option in ["--hotkey-file", "--wallet", "--hotkey"] {
            need(out.get(option).is_none(), "invalid_option").map_err(|e| e.option(option))?;
        }
    }
    need(
        !(out.flag("--withdraw") && out.get("--discount-pct").is_some()),
        "conflicting_offer_options",
    )?;
    need(
        !(out.flag("--keep-discounts")
            && (out.flag("--withdraw") || out.get("--discount-pct").is_some())),
        "conflicting_batch_offer_options",
    )?;
    need(
        !(out.command == "worker-auto-update" && out.flag("--enable") && out.flag("--disable")),
        "conflicting_auto_update_options",
    )?;
    Ok(out)
}
fn question(label: &str, json_mode: bool) -> Result<String> {
    need(io::stdin().is_terminal() && !json_mode, "input_required")?;
    eprint!("{label}");
    io::stderr().flush().map_err(|_| Error("input_required"))?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|_| Error("interrupted"))?;
    Ok(line.trim().into())
}
fn local_hotkey(args: &Args) -> Result<Option<std::path::PathBuf>> {
    need(
        !(args.get("--hotkey-file").is_some()
            && (args.get("--wallet").is_some() || args.get("--hotkey").is_some())),
        "choose_wallet_or_hotkey_file",
    )?;
    if let Some(path) = args.get("--hotkey-file") {
        return Ok(Some(Path::new(path).to_path_buf()));
    }
    if args.get("--wallet").is_some() || args.get("--hotkey").is_some() {
        return Ok(Some(onboarding::wallet_path(
            args.required("--wallet")?,
            args.get("--hotkey").unwrap_or("default"),
        )?));
    }
    Ok(None)
}
fn terms_identity(args: &Args, miner: &Miner<'_>) -> Result<Option<String>> {
    let network = args.get("--network").unwrap_or("mainnet");
    let config = miner.state.read("config", true)?;
    let profile = if config.is_null() {
        None
    } else {
        Some(
            miner.validate(&config["invitation"], true)?["hotkey"]
                .as_str()
                .ok_or(Error("terms_hotkey_required"))?
                .to_string(),
        )
    };
    let selected = local_hotkey(args)?
        .map(|p| onboarding::file_address(&p))
        .transpose()?;
    if let (Some(a), Some(b)) = (&profile, &selected) {
        need(a == b, "hotkey_does_not_match_deployment")?;
    }
    if profile.is_some() || selected.is_some() {
        return Ok(profile.or(selected));
    }
    let registration = miner.state.read("registration", true)?;
    if registration["network"] == network && registration["registered"] == true {
        return Ok(registration["hotkey"].as_str().map(str::to_string));
    }
    Ok(None)
}

fn set_keys(args: &Args, state: &State) -> Result<Value> {
    let selected = if let Some(provider) = args.get("--provider") {
        onboarding::credential_key(provider)?;
        vec![provider]
    } else {
        need(!args.flag("--stdin"), "stdin_requires_provider")?;
        std::iter::once("phala")
            .chain(invitation::PROVIDERS.iter().map(|(p, _)| *p))
            .collect()
    };
    if !args.flag("--stdin") {
        need(
            io::stdin().is_terminal() && !args.flag("--json"),
            "hidden_input_required_or_use_stdin_with_provider",
        )?;
    }
    state.prepare()?;
    let saved = state.read("credentials", true)?;
    need(
        saved.is_null() || saved.is_object(),
        "invalid_credentials_file",
    )?;
    let mut updates = json!({});
    for provider in selected {
        let key = onboarding::credential_key(provider)?;
        let value = if args.flag("--stdin") {
            use std::io::Read;
            need(!io::stdin().is_terminal(), "stdin_requires_pipe")?;
            let mut value = String::new();
            io::stdin()
                .take(8003)
                .read_to_string(&mut value)
                .map_err(|_| Error("invalid_credential"))?;
            need(value.len() <= 8002, "invalid_credential")?;
            let value = value.trim_end_matches(['\n', '\r']).to_string();
            need(!value.trim().is_empty(), "empty_credential")?;
            value
        } else {
            rpassword::prompt_password(key_prompt(provider, invitation::configured(&saved[key])))
                .map_err(|_| Error("interrupted"))?
        };
        let value = zeroize::Zeroizing::new(value);
        if !value.is_empty() {
            need(!value.trim().is_empty(), "empty_credential")?;
            updates[key] = json!(*value);
        }
    }
    if let Some(workspace) = args.get("--workspace") {
        need(
            args.get("--provider") == Some("alibaba"),
            "workspace_requires_alibaba",
        )?;
        updates[invitation::ALIBABA_WORKSPACE_KEY] = json!(workspace);
    }
    onboarding::save_keys(state, &updates, None)
}
pub fn key_prompt(provider: &str, saved: bool) -> String {
    let label = if provider == "azure-foundry" {
        "azure-foundry credentials JSON (resource, apiKey, deployments)".into()
    } else {
        format!("{provider} API key")
    };
    format!(
        "{label} (hidden; {}): ",
        if saved {
            "Saved — Enter keeps existing"
        } else {
            "Not saved — Enter skips"
        }
    )
}
pub fn validate_args(args: &Args) -> Result<()> {
    if args.flag("--help") || args.flag("--version") {
        return Ok(());
    }
    if args.command == "auto-offers" {
        crate::automatic_offers::validate(args)?;
    }
    if args.command == "jobs" {
        crate::job_history::query(args)?;
    }
    if let Some(network) = args.get("--network") {
        need(["mainnet", "testnet"].contains(&network), "invalid_network")?;
    }
    if let Some(port) = args.get("--port") {
        need(port.parse::<u16>().is_ok_and(|p| p >= 1024), "invalid_port")
            .map_err(|e| e.option("--port"))?;
    }
    if let Some(discount) = args.get("--discount-pct") {
        invitation::discount(discount)?;
    }
    if let Some(limit) = args.get("--max-hourly-usd") {
        let limit = limit
            .parse::<f64>()
            .map_err(|_| Error("compute_limit_required"))?;
        need(
            limit.is_finite() && limit > 0. && limit <= 100.,
            "compute_limit_required",
        )?;
    }
    match args.command.as_str() {
        "deploy" | "start" => {
            args.required("--max-hourly-usd")?;
        }
        "offer" => {
            args.required("--model")?;
            if !args.flag("--withdraw") {
                args.required("--discount-pct")?;
            }
        }
        "update" => {
            need(
                [
                    args.flag("--check"),
                    args.get("--release").is_some(),
                    args.flag("--abort"),
                ]
                .iter()
                .filter(|v| **v)
                .count()
                    <= 1,
                "worker_update_conflicting_options",
            )?;
        }
        "remove-api-key" => {
            onboarding::credential_key(args.required("--provider")?)?;
        }
        "setup" => {
            need(
                !args.flag("--yes")
                    && (args.flag("--continue")
                        || (!args.flag("--json") && io::stdin().is_terminal())),
                "setup_requires_terminal",
            )?;
            if args.flag("--continue") {
                need(
                    args.options
                        .keys()
                        .all(|k| ["--network", "--state-dir"].contains(&k.as_str())),
                    "setup_continue_options",
                )?;
            }
        }
        _ => {}
    }
    if let Some(provider) = args.get("--provider") {
        onboarding::credential_key(provider)?;
    }
    if ["init", "terms", "reconnect", "register-hotkey", "setup"].contains(&args.command.as_str()) {
        local_hotkey(args)?;
    }
    Ok(())
}

fn setup(args: &Args, miner: &Miner<'_>) -> Result<Value> {
    setup_with(
        args,
        &miner.state,
        &|label| question(label, false),
        &mut run,
    )
}

// Injectable prompts/steps allow the complete wizard to be tested without a
// terminal, real keys, blockchain calls or a paid VM.
pub fn setup_with(
    args: &Args,
    state: &State,
    ask: &dyn Fn(&str) -> Result<String>,
    execute: &mut dyn FnMut(&Args) -> Result<Value>,
) -> Result<Value> {
    state.prepare()?;
    let existing = state.read("deployment", true)?;
    if args.flag("--continue") {
        need(existing.is_object(), "setup_no_deployment")?;
        need(
            !existing["phase"]
                .as_str()
                .unwrap_or("")
                .ends_with("_intent"),
            "setup_existing_deployment",
        )?;
        return Ok(setup_checklist(
            json!({"phase":existing["phase"],"appId":existing["appId"]}),
        ));
    }
    // Any journal (including an incomplete/uncertain one) must be reconciled,
    // never overwritten or treated as a request to provision a second VM.
    need(existing.is_null(), "setup_existing_deployment")?;
    let mut base = args.clone();
    let saved = state.read("registration", true)?;
    if local_hotkey(&base)?.is_none() {
        if let Some(path) = saved["hotkeyFile"].as_str() {
            base.options.insert("--hotkey-file".into(), path.into());
        } else {
            let wallet = ask("Wallet name: ")?;
            let key = ask("Hotkey name [default]: ")?;
            base.options.insert("--wallet".into(), wallet);
            base.options.insert(
                "--hotkey".into(),
                if key.is_empty() {
                    "default".into()
                } else {
                    key
                },
            );
            local_hotkey(&base)?;
        }
    }
    let step = |command: &str, extra: &[&str]| {
        let mut a = base.clone();
        a.command = command.into();
        a.options.retain(|k, _| {
            ["--network", "--state-dir"].contains(&k.as_str()) || extra.contains(&k.as_str())
        });
        a
    };
    eprintln!("Step 1/11 — Check hotkey registration (read-only)");
    let registration = execute(&step(
        "register-hotkey",
        &["--wallet", "--hotkey", "--hotkey-file"],
    ))?;
    if registration["registered"] != true {
        return Ok(crate::cli_errors::diagnostic(
            &Error("hotkey_not_registered"),
            Some(&base),
        ));
    }
    let mut terms_args = step("terms", &["--wallet", "--hotkey", "--hotkey-file"]);
    let agreement = execute(&terms_args)?;
    if agreement["accepted"] != true {
        eprintln!("\n{}", crate::terms::TEXT);
        need(
            ask(&format!(
                "Accept Miner Terms {} for this hotkey? Type yes: ",
                crate::terms::VERSION
            ))? == "yes",
            "cancelled",
        )?;
        terms_args
            .options
            .insert("--accept-terms".into(), crate::terms::VERSION.into());
        terms_args.options.insert(
            "--terms-hotkey".into(),
            agreement["hotkey"]
                .as_str()
                .ok_or(Error("terms_hotkey_required"))?
                .into(),
        );
        terms_args
            .options
            .insert("--terms-sha256".into(), crate::terms::hash());
        execute(&terms_args)?;
    }
    eprintln!(
        "Step 2/11 — Save API keys locally. Phala: Settings → API Tokens, not Private AI. Enter keeps saved keys or skips missing keys."
    );
    if let Some(provider) = args.get("--provider") {
        for p in ["phala", provider] {
            let mut a = step("set-api-keys", &[]);
            a.options.insert("--provider".into(), p.into());
            execute(&a)?;
            if provider == "phala" {
                break;
            }
        }
    } else {
        execute(&step("set-api-keys", &[]))?;
    }
    eprintln!("Step 3/11 — Initialize the signed miner profile (no VM created)");
    execute(&step("init", &["--wallet", "--hotkey", "--hotkey-file"]))?;
    let status = execute(&step("status", &[]))?;
    need(
        status["coordinator"].is_object() && status["coordinatorError"].is_null(),
        "setup_status_unavailable",
    )?;
    let remote = &status["coordinator"];
    need(
        remote["appId"].is_null() || remote["appId"] == "0000000000000000000000000000000000000000",
        "setup_existing_deployment",
    )?;
    eprintln!(
        "Step 4/11 — Review paid deployment. Storage is extra; this is not a total budget. You must confirm the live quote. Activation and model offers follow in steps 5–11."
    );
    let mut deploy = step("deploy", &["--max-hourly-usd"]);
    if deploy.get("--max-hourly-usd").is_none() {
        deploy.options.insert(
            "--max-hourly-usd".into(),
            ask("Maximum compute USD/hour: ")?,
        );
    }
    validate_args(&deploy)?;
    let mut out = execute(&deploy)?;
    need(
        out["ok"] != false && out["appId"].is_string(),
        "setup_deployment_incomplete",
    )?;
    out["deploymentComplete"] = json!(true);
    out["setupComplete"] = json!(false);
    Ok(setup_checklist(out))
}

// A replayable checklist, not an automatic lifecycle runner. The local journal
// cannot establish current admission or authorize paid work.
pub fn setup_checklist(mut out: Value) -> Value {
    out["checklistOnly"] = json!(true);
    out["nextStepNumber"] = json!(5);
    out["readinessVerified"] = json!(false);
    out["next"] = json!(
        "Use everycli setup --continue in the same management profile to show this checklist again. No activation, resume or generation was performed by this checklist."
    );
    out["nextSteps"] = json!([
        "Run everycli status and everycli doctor. Verify the current workload and accepted attestation; a local phase alone does not prove readiness.",
        "If keys have not been activated, run everycli activate after accepted attestation. Review and confirm the restart. Skip this step if already activated.",
        "After activation or any restart, check everycli status and wait for fresh accepted attestation and a current heartbeat. Do not reuse the earlier session.",
        "Run everycli resume only when ready to accept provider-billed work. Review the confirmation; hosting charges continue while waiting.",
        "Run everycli offers. Choose an available model and review its pricing and any existing offer.",
        "To set a bid, run everycli offer --model MODEL --discount-pct PCT with your chosen model and discount. Review and confirm; no guaranteed traffic or profit.",
        "Run everycli doctor again. Resolve any failed checks before expecting work. For stopped or uncertain deployments, use status/reconcile and the original profile; never deploy a duplicate."
    ]);
    out
}

pub fn run(args: &Args) -> Result<Value> {
    let confirm = |text: &str| {
        need(
            args.flag("--yes") || (io::stdin().is_terminal() && !args.flag("--json")),
            "confirmation_required",
        )?;
        // Keep hosting quotes and lifecycle notices visible. Only local key
        // removal suppresses its already-approved question with --yes.
        if !(args.flag("--yes") && args.command == "remove-api-key") {
            eprintln!("\n{text}");
        }
        if args.flag("--yes") {
            Ok(())
        } else {
            need(
                question("Continue? Type yes: ", args.flag("--json"))? == "yes",
                "cancelled",
            )
        }
    };
    let progress = |message: &str| {
        if !args.flag("--json") {
            eprintln!("{message}");
        }
    };
    run_with(args, &PublicHttp, &confirm, &progress)
}

/// The command dispatcher with its confirmation and progress channels injected.
/// The terminal prompts for "yes"; `everycli ui` asks in the browser instead and
/// re-runs the command once that exact question was approved. Paid steps always
/// ask before they spend, so the read-only work before a question is safe to repeat.
pub fn run_with(
    args: &Args,
    http: &dyn crate::network::Http,
    confirm: &dyn Fn(&str) -> Result<()>,
    progress: &dyn Fn(&str),
) -> Result<Value> {
    validate_args(args)?;
    if args.command == "self-update" {
        return crate::update::run(args.flag("--check"), args.flag("--json"));
    }
    if args.command == "auto-update" {
        return crate::auto_update::settings(args.flag("--enable"), args.flag("--disable"));
    }
    for key in ["PHALA_CLOUD_API_PREFIX", "DEBUG", "SSLKEYLOGFILE"] {
        need(
            std::env::var(key).unwrap_or_default().is_empty(),
            "unsafe_environment",
        )?
    }
    if args.command == "ui" {
        return crate::ui::serve(args);
    }
    let network = args.get("--network").unwrap_or("mainnet");
    let miner = Miner {
        state: State::new(network, args.get("--state-dir"))?,
        trust: invitation::trust(network)?,
        http,
    };
    if args.command == "setup" {
        return setup(args, &miner);
    }
    if ![
        "terms",
        "reconnect",
        "status",
        "doctor",
        "health",
        "stop",
        "delete",
        "logs",
    ]
    .contains(&args.command.as_str())
    {
        need(
            miner.state.read("profile-recovery", true)?.is_null(),
            "profile_recovery_pending",
        )?;
    }
    // Fail locally before any transport or paid-operation preparation. Providers
    // and key management intentionally remain usable before initialization.
    if ![
        "terms",
        "register-hotkey",
        "set-api-keys",
        "remove-api-key",
        "init",
        "providers",
        "status",
        "doctor",
        "health",
        "offers",
        "label",
    ]
    .contains(&args.command.as_str())
    {
        miner.state.prepare()?;
        if miner.state.read("config", true)?.is_null() {
            return Ok(crate::miner::profile_diagnostic(
                &Error("profile_not_initialized")
                    .at_file(&miner.state.directory.join("config.json")),
            ));
        }
        if miner.state.read("credentials", true)?.is_null() {
            return Ok(crate::miner::profile_diagnostic(
                &Error("profile_credentials_missing")
                    .at_file(&miner.state.directory.join("credentials.json")),
            ));
        }
    }
    if matches!(
        args.command.as_str(),
        "deploy" | "start" | "activate" | "resume"
    ) || (matches!(args.command.as_str(), "offer" | "offer-batch") && !args.flag("--withdraw"))
        || (args.command == "auto-offers" && args.flag("--enable"))
    {
        let address = terms_identity(args, &miner)?.ok_or(Error("terms_hotkey_required"))?;
        crate::terms::require(
            &miner.state,
            network,
            &address,
            None,
            args.flag("--yes") || args.flag("--json"),
            confirm,
        )?;
    }
    match args.command.as_str() {
        "terms" => {
            let address = terms_identity(args, &miner)?;
            if let Some(version) = args.get("--accept-terms") {
                if let Some(expected) = args.get("--terms-hotkey") {
                    need(address.as_deref() == Some(expected), "terms_review_changed")?;
                }
                if let Some(expected) = args.get("--terms-sha256") {
                    need(expected == crate::terms::hash(), "terms_review_changed")?;
                }
                crate::terms::accept(
                    &miner.state,
                    network,
                    address.as_deref().ok_or(Error("terms_hotkey_required"))?,
                    version,
                )?;
            }
            crate::terms::view(&miner.state, network, address.as_deref())
        }
        "reconnect" if args.flag("--refresh-encryption-key") => {
            miner.refresh_phala_encryption_key(confirm)
        }
        "reconnect" => miner.reconnect(local_hotkey(args)?.as_deref(), confirm),
        "register-hotkey" => {
            let path = local_hotkey(args)?;
            need(
                !(path.is_some() && args.get("--hotkey-ss58").is_some()),
                "choose_address_or_wallet",
            )?;
            let address = if let Some(address) = args.get("--hotkey-ss58") {
                address.to_string()
            } else if let Some(path) = &path {
                onboarding::file_address(path)?
            } else {
                return Err(Error("hotkey_address_or_wallet_required"));
            };
            let mut out = onboarding::check_registration(miner.http, network, &address)?;
            if out["registered"] == true {
                onboarding::save_registration(&miner.state, &out, path.as_deref())?;
            } else {
                out["registrationCommand"] =
                    json!(crate::cli_errors::registration_command(Some(args)));
            }
            Ok(out)
        }
        "set-api-keys" => set_keys(args, &miner.state),
        "remove-api-key" => {
            let provider = args.required("--provider")?;
            let key = onboarding::credential_key(provider)?;
            miner.state.prepare()?;
            let saved = miner.state.read("credentials", true)?;
            need(
                saved.is_null() || saved.is_object(),
                "invalid_credentials_file",
            )?;
            if saved.get(key).is_none() {
                return Ok(
                    json!({"savedLocally":false,"updated":[],"removed":null,"notSaved":key,"workerChanged":false,"next":"Nothing changed. No local key was saved for this provider."}),
                );
            }
            confirm(&format!(
                "Remove the locally saved {provider} key? This does not revoke the key at the provider or remove it from a running worker."
            ))?;
            onboarding::save_keys(&miner.state, &json!({}), Some(provider))
        }
        "apply-api-keys" => miner.apply_api_keys(confirm),
        "init" => {
            miner.state.prepare()?;
            let registration = miner.state.read("registration", true)?;
            let path = local_hotkey(args)?.or_else(|| {
                registration["hotkeyFile"]
                    .as_str()
                    .map(std::path::PathBuf::from)
            });
            if let Some(path) = &path
                && !registration.is_null()
            {
                need(
                    registration["network"] == network
                        && registration["hotkey"] == onboarding::file_address(path)?,
                    "hotkey_does_not_match_deployment",
                )?;
            }
            let legacy = args
                .get("--invitation")
                .map(|file| read_json(Path::new(file), false))
                .transpose()?;
            let address = if let Some(envelope) = &legacy {
                miner.validate(envelope, false)?["hotkey"]
                    .as_str()
                    .ok_or(Error("terms_hotkey_required"))?
                    .to_string()
            } else {
                terms_identity(args, &miner)?
                    .ok_or(Error("local_hotkey_required_use_wallet_or_hotkey_file"))?
            };
            if let Some(path) = &path {
                need(
                    onboarding::file_address(path)? == address,
                    "hotkey_does_not_match_deployment",
                )?;
            }
            crate::terms::require(
                &miner.state,
                network,
                &address,
                args.get("--accept-terms"),
                args.flag("--yes") || args.flag("--json"),
                confirm,
            )?;
            // Attaching the same hotkey to an existing public profile refreshes
            // it in place. Keep provider keys and the deployment journal intact.
            if args.get("--invitation").is_none()
                && args.get("--secrets-file").is_none()
                && !miner.state.read("config", true)?.is_null()
            {
                return miner.reconnect_authorization(path.as_deref());
            }
            let mut fresh_receipt = None;
            let envelope = if let Some(envelope) = legacy {
                envelope
            } else {
                let (envelope, receipt) = onboarding::enroll_with_receipt(
                    miner.http,
                    &miner.trust,
                    path.as_deref()
                        .ok_or(Error("local_hotkey_required_use_wallet_or_hotkey_file"))?,
                )?;
                fresh_receipt = Some(receipt);
                envelope
            };
            let deployment = miner.validate(&envelope, false)?;
            let mut credentials = if let Some(file) = args.get("--secrets-file") {
                read_secrets(Path::new(file))?
            } else {
                json!({})
            };
            if !registration.is_null() {
                need(
                    registration["hotkey"] == deployment["hotkey"]
                        && registration["network"] == network,
                    "hotkey_does_not_match_deployment",
                )?;
            }
            if deployment["authMode"] == "hotkey-v1" {
                let path = path
                    .as_ref()
                    .ok_or(Error("local_hotkey_required_use_wallet_or_hotkey_file"))?;
                credentials.as_object_mut().unwrap().remove("MINER_TOKEN");
                credentials["CONSOLE_AUTH"] = crate::hotkey::create(path, &deployment, "console")?;
                credentials["WORKER_AUTH"] = crate::hotkey::create(path, &deployment, "worker")?;
            } else {
                need(
                    args.get("--hotkey-file").is_none()
                        && args.get("--wallet").is_none()
                        && args.get("--hotkey").is_none(),
                    "hotkey_deployment_required",
                )?;
            }
            let out = miner.init(&envelope, &credentials)?;
            if let Some(receipt) = fresh_receipt {
                onboarding::save_registration(&miner.state, &receipt, path.as_deref())?;
            }
            Ok(out)
        }
        "doctor" => miner.doctor(),
        "health" => miner.health_with_progress(progress),
        "status" => miner.status(),
        "providers" => miner.providers(),
        "balances" => miner.balances(args.flag("--publish")),
        "fal-concurrency" => {
            let mut payload = json!({});
            if let Some(raw) = args.get("--limit") {
                let limit: u8 = raw.parse().map_err(|_| Error("invalid_fal_concurrency"))?;
                need((1..=5).contains(&limit), "invalid_fal_concurrency")?;
                payload["limit"] = json!(limit);
            }
            miner.api(&miner.load(false)?, "fal-concurrency", payload)
        }
        "offers" => miner.offers(),
        "auto-offers" => miner.automatic_offers(args, confirm),
        "earnings" => miner.earnings(),
        "jobs" if args.flag("--summary") => miner.jobs(),
        "jobs" => miner.job_history(crate::job_history::query(args)?),
        "offer-batch" if args.flag("--keep-discounts") => {
            miner.offer_batch_preserving(args.required("--models")?, confirm)
        }
        "offer-batch" => miner.offer_batch(
            args.required("--models")?,
            args.get("--discount-pct"),
            args.flag("--withdraw"),
            confirm,
        ),
        "offer" => miner.offer(
            args.required("--model")?,
            args.get("--discount-pct"),
            args.flag("--withdraw"),
            confirm,
        ),
        "deploy" | "start" => {
            let limit = args
                .required("--max-hourly-usd")?
                .parse::<f64>()
                .map_err(|_| Error("compute_limit_required"))?;
            if args.command == "deploy" {
                miner.deploy(limit, confirm)
            } else {
                miner.start(limit, confirm)
            }
        }
        "activate" => miner.activate(confirm),
        "resume" => miner.resume(confirm),
        "stop" => miner.stop_mode(args.flag("--drain-only"), args.flag("--force"), confirm),
        "delete" => miner.delete(args.required("--app-id")?, confirm),
        "label" => miner.label(args.get("--name")),
        "worker-auto-update" => miner.worker_auto_settings(
            if args.flag("--enable") {
                Some(true)
            } else if args.flag("--disable") {
                Some(false)
            } else {
                None
            },
            confirm,
        ),
        "logs" => miner.logs(),
        "update" => {
            if args.flag("--abort") {
                miner.worker_update_abort()
            } else if let Some(file) = args.get("--release") {
                miner.update(&read_json(Path::new(file), false)?, confirm)
            } else {
                miner.worker_update(args.flag("--check"), confirm, progress)
            }
        }
        "reconcile" => miner.reconcile(),
        _ => Err(Error("unknown_command")),
    }
}
pub fn main_entry() -> i32 {
    unsafe { libc::umask(0o077) };
    let raw = std::env::args().skip(1).collect::<Vec<_>>();
    if crate::auto_update::internal(&raw) {
        return crate::auto_update::background_entry();
    }
    let json_mode = raw.iter().any(|a| a == "--json");
    let parsed = parse(&raw);
    if parsed.is_ok()
        && let Some(notice) = deprecation_notice(&raw)
    {
        eprintln!("{notice}");
    }
    let diagnostic_args = parsed
        .as_ref()
        .ok()
        .cloned()
        .or_else(|| diagnostic_context(&raw));
    let result = parsed.and_then(|a| {
        if a.flag("--version") {
            println!(
                "{}",
                if json_mode {
                    json!({"version":env!("CARGO_PKG_VERSION"),"implementation":"rust"}).to_string()
                } else {
                    format!("everycli {} (Rust)", env!("CARGO_PKG_VERSION"))
                }
            );
            return Ok(0);
        }
        if a.flag("--help") || a.command.is_empty() {
            println!(
                "{}",
                if json_mode {
                    json!({"help":crate::cli_help::render(&a.command)}).to_string()
                } else {
                    crate::cli_help::render(&a.command)
                }
            );
            return Ok(0);
        }
        let out = run(&a)?;
        println!(
            "{}",
            if json_mode {
                out.to_string()
            } else {
                crate::display::render_with_color(
                    &a.command,
                    &out,
                    io::stdout().is_terminal()
                        && std::env::var_os("NO_COLOR").is_none()
                        && std::env::var("TERM").as_deref() != Ok("dumb"),
                )
            }
        );
        Ok(if result_failed(&a.command, &out) {
            2
        } else {
            0
        })
    });
    let exit_code = match result {
        Ok(n) => n,
        Err(e) => {
            let d = crate::cli_errors::diagnostic(&e, diagnostic_args.as_ref());
            if json_mode {
                println!("{d}")
            } else {
                eprintln!("{}", crate::display::render("error", &d))
            }
            2
        }
    };
    if let Some(args) = diagnostic_args.as_ref() {
        // Never auto-update on parse/validation failures. The command itself
        // completes using the current executable; a new version is for next time.
        if exit_code == 0 {
            crate::auto_update::maybe_launch(args);
        }
    }
    exit_code
}

/// A completed command whose result still needs attention (exit code 2).
pub fn result_failed(command: &str, out: &Value) -> bool {
    out["ok"] == false
        || (["activate", "apply-api-keys"].contains(&command)
            && (out["ok"] != true || out["phase"] != "awaiting_readmission"))
        || (command == "register-hotkey" && out["registered"] != true)
        || (["doctor", "health"].contains(&command) && out["ok"] != true)
        || (command == "status"
            && (out["ok"] == false
                || !out["coordinatorError"].is_null()
                || !out["cloudError"].is_null()
                || out["cloud"]["osMatchesSigned"] == false))
        || (command == "reconcile" && out["resolved"] == false)
        || (command == "balances" && balance_check_failed(out))
}

pub fn balance_check_failed(out: &Value) -> bool {
    (out["publishRequested"] == true && out["published"] != true)
        || out["balances"]
            .as_array()
            .is_none_or(|rows| rows.is_empty() || rows.iter().any(|r| r["status"] == "unavailable"))
}
