use crate::{
    Error, Result,
    cloud::{Cloud, compose_hash, encrypt},
    invitation::{self, PROVIDERS, configured},
    matches, n, need,
    network::{Http, Request},
    now,
    protocol::{canonical, id, sha, verified},
    s,
    state::{State, read},
};
use serde_json::{Value, json};
use std::path::Path;
pub(crate) const MAX_OFFER_BATCH: usize = 512;

pub const PENDING: &str = "Waiting for automatic workload attestation. No working provider key was released. Hosting continues until stopped. Run everycli status; once online with accepted attestation, run everycli activate.";

fn attestation_ready(status: &Value, at: i64) -> Result<()> {
    let a = &status["attestation"];
    match a["state"].as_str() {
        Some("accepted") => {}
        Some("pending") => return Err(Error("attestation_pending")),
        Some("rejected") => return Err(Error("attestation_rejected")),
        _ => return Err(Error("attestation_unavailable")),
    }
    let verified_at = n(&a["at"]).map_err(|_| Error("attestation_timestamp_invalid"))?;
    need(verified_at > 0, "attestation_timestamp_invalid")?;
    need(verified_at <= at + 30000, "attestation_clock_skew")?;
    // The coordinator's admitted session is authoritative. A fixed quote-age
    // limit can expire before a healthy worker's normal session renewal.
    let expires =
        n(&status["sessionExpires"]).map_err(|_| Error("attestation_session_not_ready"))?;
    need(
        status["attested"] == true && expires > at && expires > verified_at,
        "attestation_session_not_ready",
    )?;
    let last_seen = n(&status["lastSeen"]).map_err(|_| Error("worker_offline"))?;
    need(
        status["online"] == true && last_seen > at - 30000 && last_seen <= at + 30000,
        "worker_offline",
    )
}

/// A Phala hourly rate (string or number) as a dollar amount: "$0.05".
pub fn usd_rate(v: &Value) -> String {
    let rate = v
        .as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|r: &f64| r.is_finite() && *r >= 0.);
    let Some(rate) = rate else {
        return "an unreported rate".into();
    };
    let mut text = format!("{rate:.4}");
    while text.ends_with('0') && text.len() - text.find('.').unwrap_or(0) > 3 {
        text.pop();
    }
    format!("${text}")
}

/// A Phala 4xx (other than a timeout) proves the request was not applied.
fn definitive_rejection(code: &str) -> bool {
    let code = code.strip_prefix("phala_").unwrap_or(code);
    [
        "http_400",
        "http_401",
        "http_402",
        "http_403",
        "http_404",
        "http_405",
        "http_409",
        "http_422",
        "http_429",
        "http_client_error",
    ]
    .contains(&code)
}

fn readiness_detail(code: &str) -> String {
    let d = crate::diagnostics::value(code);
    format!(
        "{} {}",
        d["message"].as_str().unwrap(),
        d["next"].as_str().unwrap()
    )
}

pub fn profile_diagnostic(error: &Error) -> Value {
    let (state, message, next) = match error.0 {
        "profile_recovery_pending" => (
            "reconnect_pending",
            "An approved local profile reconnect was interrupted. No cloud mutation was requested by reconnect.",
            "Run everycli reconnect in this same profile to finish the local commit. Keep the profile and recovery journal intact; do not redeploy.",
        ),
        "profile_not_initialized" => (
            "not_initialized",
            "No local miner profile found for the selected network and OS user. Hotkey registration and linking have not been checked.",
            "Connect your hotkey: everycli init --wallet <wallet> --hotkey default. For a new miner, everycli setup guides you through all steps. If you already initialized here, use the original OS user and --state-dir/--network options.",
        ),
        "profile_credentials_missing" => (
            "profile_incomplete",
            "The local miner profile exists, but its credentials file is missing. This does not mean your hotkey is unregistered.",
            "Use the original OS user and profile, or reconnect with everycli init --wallet <wallet> --hotkey default. Preserve your existing profile and deployment records.",
        ),
        "file_permission_denied" | "insecure_file" | "insecure_directory" => (
            "profile_error",
            "The local miner profile cannot be read securely because of its ownership or permissions. Hotkey registration has not been checked.",
            "Use the OS user who initialized this profile. Profile directories must be owner-only (0700), and files owner-only (0600). Do not delete the profile or share credentials.",
        ),
        "invalid_json_file" | "invalid_file" => (
            "profile_error",
            "A local miner profile file is invalid or damaged. Hotkey registration has not been checked.",
            "Preserve the profile and restore a trusted backup, or reconnect using everycli init with your hotkey. Do not delete deployment records or share credentials.",
        ),
        "unsafe_path" => (
            "profile_error",
            "The local miner profile path is unsafe or inaccessible. Hotkey registration has not been checked.",
            "Use an owner-only profile directory without symbolic links; check your OS user and --state-dir option. Do not disable the security checks.",
        ),
        _ => (
            "profile_error",
            "The local miner profile could not be loaded or verified. Hotkey registration has not been checked.",
            "Check the diagnostic code and your OS user, network and profile selection. Preserve the existing profile; do not retry deployment or share credentials.",
        ),
    };
    let mut out = json!({"ok":false,"state":state,"error":error.0,"message":message,"registration":"not_checked","next":next});
    if let Some(crate::ErrorContext::File(path)) = &error.1 {
        out["file"] = json!(path.to_string_lossy());
    }
    out
}

pub fn read_secrets(path: &Path) -> Result<Value> {
    let data =
        String::from_utf8(read(path, true, 64000)?).map_err(|_| Error("invalid_credential"))?;
    let mut result = json!({});
    for line in data.lines() {
        let line = line.trim().strip_prefix("export ").unwrap_or(line.trim());
        if line.is_empty() || line.starts_with('#') {
            continue;
        };
        let Some((k, v)) = line.split_once('=') else {
            return Err(Error("invalid_credential"));
        };
        let k = k.trim().trim_matches('\'');
        if ![
            "MINER_TOKEN",
            "PHALA_CLOUD_API_KEY",
            "DSTACK_DOCKER_USERNAME",
            "DSTACK_DOCKER_PASSWORD",
        ]
        .contains(&k)
            && k != invitation::ALIBABA_WORKSPACE_KEY
            && !PROVIDERS.iter().any(|(_, key)| key == &k)
        {
            continue;
        };
        let v = v.trim();
        let mut parsed = String::new();
        if v.starts_with('"') || v.starts_with('\'') {
            let q = v.as_bytes()[0] as char;
            let mut chars = v[1..].char_indices();
            let mut end = None;
            while let Some((offset, ch)) = chars.next() {
                if ch == q {
                    end = Some(offset + 2);
                    break;
                }
                if ch == '\\' {
                    let (_, escaped) = chars.next().ok_or(Error("invalid_credential"))?;
                    match escaped {
                        '\\' => parsed.push('\\'),
                        ch if ch == q => parsed.push(ch),
                        'n' | 'r' if q == '"' => return Err(Error("invalid_credential")),
                        't' if q == '"' => parsed.push('\t'),
                        'a' if q == '"' => parsed.push('\u{7}'),
                        'b' if q == '"' => parsed.push('\u{8}'),
                        'f' if q == '"' => parsed.push('\u{c}'),
                        'v' if q == '"' => parsed.push('\u{b}'),
                        other => {
                            parsed.push('\\');
                            parsed.push(other);
                        }
                    }
                } else {
                    parsed.push(ch);
                }
            }
            let end = end.ok_or(Error("invalid_credential"))?;
            need(
                v[end..].trim().is_empty() || v[end..].trim().starts_with('#'),
                "invalid_credential",
            )?;
        } else {
            let end = v
                .char_indices()
                .find(|(i, ch)| *ch == '#' && *i > 0 && v[..*i].ends_with(char::is_whitespace))
                .map(|(i, _)| i)
                .unwrap_or(v.len());
            parsed = v[..end].trim_end().to_string();
        };
        let v = parsed;
        need(
            v.len() <= 8000 && !v.contains(['\r', '\n', '\0']),
            "invalid_credential",
        )?;
        if !v.is_empty() {
            result[k] = json!(v)
        }
    }
    Ok(result)
}
pub struct Context {
    pub config: Value,
    pub credentials: Value,
    pub invitation: Value,
    pub deployment: Value,
}
pub struct Miner<'a> {
    pub state: State,
    pub trust: Value,
    pub http: &'a dyn Http,
}
impl Miner<'_> {
    pub fn validate(&self, v: &Value, expired: bool) -> Result<Value> {
        invitation::validate(v, &self.trust, now(), expired)
    }
    pub fn token(creds: &Value, inv: &Value) -> Result<()> {
        if inv["authMode"] == "hotkey-v1" {
            crate::hotkey::validate(&creds["CONSOLE_AUTH"], inv, "console")?;
            crate::hotkey::validate(&creds["WORKER_AUTH"], inv, "worker")?;
            return Ok(());
        }
        let token = s(&creds["MINER_TOKEN"])?;
        need(
            token.len() >= 32 && sha(format!("Bearer {token}")) == inv["tokenHash"],
            "credential_mismatch",
        )
    }
    pub fn load(&self, current: bool) -> Result<Context> {
        self.state.prepare()?;
        need(
            self.state.read("profile-recovery", true)?.is_null(),
            "profile_recovery_pending",
        )?;
        let config = self.state.read("config", false).map_err(|e| {
            if e.0 == "file_not_found" {
                Error("profile_not_initialized").at_file(&self.state.directory.join("config.json"))
            } else {
                e
            }
        })?;
        let credentials = self.state.read("credentials", false).map_err(|e| {
            if e.0 == "file_not_found" {
                Error("profile_credentials_missing")
                    .at_file(&self.state.directory.join("credentials.json"))
            } else {
                e
            }
        })?;
        let invitation = self.validate(&config["invitation"], true)?;
        Self::token(&credentials, &invitation)?;
        let d = self.state.read("deployment", true)?;
        let mut context = Context {
            config,
            credentials,
            invitation,
            deployment: if d.is_null() { json!({}) } else { d },
        };
        if current && n(&context.invitation["expiresAt"])? <= now() {
            need(
                context.invitation["hotkeyDelegationVersion"] == 2
                    && context.credentials["CONSOLE_AUTH"]["certificate"]["value"]["kind"]
                        == "everyframe-hotkey-delegation-v2",
                "invitation_expired",
            )?;
            let response = self.api(&context, "configuration", json!({}))?;
            let fresh = self.validate(&response["configuration"], false)?;
            let mut before = context.invitation.clone();
            let mut after = fresh.clone();
            for value in [&mut before, &mut after] {
                value.as_object_mut().unwrap().remove("issuedAt");
                value.as_object_mut().unwrap().remove("expiresAt");
            }
            need(
                canonical(&before)? == canonical(&after)?,
                "configuration_refresh_changed_profile",
            )?;
            need(
                self.state.read("config", false)? == context.config,
                "configuration_refresh_profile_race",
            )?;
            context.config["invitation"] = response["configuration"].clone();
            self.state.write("config", &context.config)?;
            context.invitation = fresh;
        }
        Ok(context)
    }
    pub fn api(&self, c: &Context, action: &str, mut payload: Value) -> Result<Value> {
        let action = if ["drain", "resume"].contains(&action)
            && self.state.read("worker-auto-update", true)?["controller"] == true
        {
            if action == "drain" {
                "worker-auto-drain"
            } else {
                "worker-auto-resume"
            }
        } else {
            action
        };
        if ["worker-auto-drain", "worker-auto-resume"].contains(&action) {
            payload["capsuleId"] =
                self.state.read("worker-auto-update", false)?["capsuleId"].clone();
        }
        if ["worker-update-prepare", "worker-rollback"].contains(&action)
            && self.state.read("worker-auto-update", true)?["controller"] == true
        {
            payload["capsuleId"] =
                self.state.read("worker-auto-update", false)?["capsuleId"].clone();
        }
        need(
            [
                "status",
                "configuration",
                "drain",
                "resume",
                "offer",
                "offer-batch",
                "offer-preview",
                "fal-concurrency",
                "automatic-offers",
                "automatic-offers-preview",
                "automatic-offers-policy",
                "bind-app",
                "balances",
                "worker-update",
                "worker-update-prepare",
                "worker-rollback",
                "worker-auto-update",
                "worker-auto-update-policy",
                "worker-auto-update-report",
                "worker-auto-drain",
                "worker-auto-resume",
                "jobs",
            ]
            .contains(&action),
            "unsupported_action",
        )?;
        let nonce = id();
        let base = s(&self.trust["coordinatorUrl"])?;
        let mut r = Request::get(
            format!("{}/v1/miner/{action}", base.trim_end_matches('/')),
            &["subnet.everyframe.studio"],
        );
        // Catalog rate schedules plus all-time per-model counts can exceed 100 KB.
        // Keep a hard bound shared with public discovery, never unbounded reads.
        r.limit = 1000000;
        if [
            "automatic-offers",
            "automatic-offers-preview",
            "automatic-offers-policy",
            "worker-auto-update",
            "worker-auto-update-policy",
        ]
        .contains(&action)
        {
            // These owner operations can wait behind coordinator load. Keep a
            // finite deadline; a timed-out policy save is never replayed.
            r.timeout = 30;
        }
        let compact_reply = matches!(action, "offer-preview" | "fal-concurrency")
            || (matches!(action, "offer" | "offer-batch") && payload["compact"] == true);
        let mut auth_body = Value::Null;
        if [
            "status",
            "configuration",
            "worker-update",
            "jobs",
            "worker-auto-update",
            "automatic-offers",
        ]
        .contains(&action)
        {
            let mut url =
                url::Url::parse(&r.url).map_err(|_| Error("invalid_coordinator_response"))?;
            url.query_pairs_mut().append_pair("nonce", &nonce);
            // Asks for the per-endpoint video profiles this release can price.
            if action == "automatic-offers" {
                url.query_pairs_mut().append_pair("profiles", "2");
            }
            if action == "worker-update"
                && [
                    "pika-v1",
                    "native-v1",
                    "native-v2",
                    "native-v3",
                    "native-v4",
                ]
                .contains(&payload["providerEnvironment"].as_str().unwrap_or(""))
            {
                let mode = s(&payload["providerEnvironment"])?;
                let mut query = url.query_pairs_mut();
                query.append_pair("providerEnvironment", mode);
                if mode == "native-v4" {
                    // Older coordinators still see the compatible native-v4/Foundry mode.
                    query.append_pair("foundry", "1");
                    if payload["seedanceProviders"] == true {
                        query.append_pair("seedanceProviders", "1");
                    }
                    if payload["aiGateway"] == true {
                        query.append_pair("aiGateway", "1");
                    }
                    if payload["magiProviders"] == true {
                        query.append_pair("magiProviders", "1");
                    }
                    if payload["mediaProviders"] == true {
                        query.append_pair("mediaProviders", "1");
                    }
                }
            }
            if action == "jobs" {
                crate::job_history::validate_query(&payload)?;
                for (key, value) in payload.as_object().ok_or(Error("invalid_history_query"))? {
                    url.query_pairs_mut()
                        .append_pair(key, value.as_str().ok_or(Error("invalid_history_query"))?);
                }
            }
            r.url = url.into();
        } else {
            let mut body = payload;
            body["nonce"] = json!(nonce);
            auth_body = body.clone();
            r = r.json("POST", &body)
        }
        if c.invitation["authMode"] == "hotkey-v1" {
            crate::hotkey::authorize(&mut r, &c.credentials["CONSOLE_AUTH"], &auth_body)?;
        } else {
            r.headers.push((
                "authorization".into(),
                format!("Bearer {}", s(&c.credentials["MINER_TOKEN"])?),
            ));
        }
        let response = self.http.json(r).map_err(|e| {
            if e.0 == "http_401" {
                Error("coordinator_auth_rejected")
            } else {
                e
            }
        })?;
        let out = verified(&response, s(&self.trust["publicKey"])?)?;
        need(
            out["protocol"] == 1
                && out["nonce"] == nonce
                && out["action"] == action
                && out["minerId"] == c.invitation["minerId"]
                && (n(&out["at"])? - now()).abs() < 30000
                && (compact_reply || (n(&out["activeJobs"])? >= 0 && out["draining"].is_boolean())),
            "invalid_coordinator_response",
        )?;
        if action == "fal-concurrency" {
            need(
                out["limit"].as_u64().is_some_and(|v| (1..=5).contains(&v))
                    && (auth_body.get("limit").is_none() || out["limit"] == auth_body["limit"]),
                "invalid_coordinator_response",
            )?;
        }
        Ok(out)
    }
    pub(crate) fn cloud<'a>(&'a self, c: &Context) -> Result<Cloud<'a>> {
        Cloud::new(self.http, &c.credentials)
    }
    pub fn init(&self, envelope: &Value, creds: &Value) -> Result<Value> {
        let _lock = self.state.lock()?;
        let inv = self.validate(envelope, false)?;
        let registration = self.state.read("registration", true)?;
        if !registration.is_null() {
            need(
                registration["hotkey"] == inv["hotkey"]
                    && registration["network"] == inv["network"],
                "hotkey_does_not_match_deployment",
            )?;
        }
        let mut merged = self.state.read("credentials", true)?;
        if merged.is_null() {
            merged = json!({});
        }
        let object = merged
            .as_object_mut()
            .ok_or(Error("invalid_credentials_file"))?;
        for (k, v) in creds.as_object().ok_or(Error("invalid_credential"))? {
            object.insert(k.clone(), v.clone());
        }
        if inv["authMode"] == "hotkey-v1" {
            object.remove("MINER_TOKEN");
        }
        Self::token(&merged, &inv)?;
        need(
            compose_hash(&inv["request"]["compose_file"])? == inv["composeHash"],
            "compose_hash_mismatch",
        )?;
        let old = self.state.read("config", true)?;
        if !old.is_null() {
            let mut before = self.validate(&old["invitation"], true)?;
            let mut after = inv.clone();
            for v in [&mut before, &mut after] {
                v.as_object_mut().unwrap().remove("issuedAt");
                v.as_object_mut().unwrap().remove("expiresAt");
            }
            need(
                canonical(&before)? == canonical(&after)?,
                "already_initialized",
            )?;
            let d = self.state.read("deployment", true)?;
            need(
                !d["phase"].as_str().unwrap_or("").ends_with("_intent"),
                "reconciliation_required",
            )?
        };
        self.state.write("credentials", &merged)?;
        self.state.write("config",&json!({"version":1,"invitation":envelope,"initializedAt":old.get("initializedAt").cloned().unwrap_or(json!(now()))}))?;
        Ok(
            json!({"state":"configured","minerId":inv["minerId"],"network":inv["network"],"netuid":inv["netuid"],"hotkey":inv["hotkey"],"generationSubmitted":false,"next":"Run everycli doctor, then review hosting with everycli deploy --max-hourly-usd."}),
        )
    }
    pub fn target(&self, c: &Context, new: bool) -> Result<Value> {
        need(!c.deployment["appId"].is_null(), "deployment_not_recorded")?;
        need(
            matches("[0-9a-f]{40}", &c.deployment["appId"]),
            "invalid_deployment_app_id",
        )?;
        let app = s(&c.deployment["appId"])?;
        let info = self.cloud(c)?.info(app)?;
        need(
            info["app_id"] == app && info["name"] == c.invitation["request"]["name"],
            "target_mismatch",
        )?;
        // An aborted update whose commit was uncertain may still land later;
        // read-only/recovery paths must keep recognizing that signed release.
        let mut allowed = info["compose_hash"] == c.invitation["composeHash"];
        for key in ["pendingInvitation", "abandonedInvitation"] {
            allowed = allowed
                || (new
                    && !c.deployment[key].is_null()
                    && info["compose_hash"]
                        == self.validate(&c.deployment[key], true)?["composeHash"]);
        }
        need(allowed, "unapproved_running_compose")?;
        Ok(info)
    }

    /// Starting work or loading credentials needs the approved guest OS as
    /// well as the exact app and compose. The cloud readback is an additional
    /// check. Admission still requires a verified TEE quote.
    pub(crate) fn approved_target(&self, c: &Context) -> Result<Value> {
        let info = self.target(c, false)?;
        need(
            workload_os_matches(&info, &c.invitation) != Some(false),
            "unapproved_running_os",
        )?;
        Ok(info)
    }
    pub fn status(&self) -> Result<Value> {
        let c = match self.load(false) {
            Ok(c) => c,
            Err(e) => return Ok(profile_diagnostic(&e)),
        };
        let inv = &c.invitation;
        let d = &c.deployment;
        let mut out = json!({"minerId":inv["minerId"],"network":inv["network"],"netuid":inv["netuid"],"release":inv["release"],"phase":d["phase"].as_str().unwrap_or("not_deployed"),"appId":d["appId"],"invitationExpired":n(&inv["expiresAt"])?<=now()});
        out["label"] = self.state.read("label", true)?["name"].clone();
        out["signedVmName"] = inv["request"]["name"].clone();
        out["signedOsImage"] = inv["request"]["image"].clone();
        let auth = &c.credentials["WORKER_AUTH"]["certificate"]["value"];
        if !auth.is_null() {
            out["authorization"] = json!({"expiresAt":auth["expiresAt"],"nonExpiring":auth["kind"]=="everyframe-hotkey-delegation-v2","remainingDays":auth["expiresAt"].as_i64().map(|x|(x-now()).max(0)/86400000),"migration":"For a legacy authorization, run everycli reconnect with the same hotkey, then everycli apply-api-keys once. New authorizations do not expire."});
        }
        match self.api(&c, "status", json!({})) {
            Ok(v) => out["coordinator"] = v,
            Err(e) => {
                let mut diagnostic = crate::diagnostics::value(e.0);
                diagnostic["code"] = json!(e.0);
                out["coordinatorError"] = diagnostic;
            }
        };
        if !d["appId"].is_null() && !c.credentials["PHALA_CLOUD_API_KEY"].is_null() {
            match self.target(&c, true) {
                Ok(v) => {
                    out["cloud"] = json!({
                        "status":v["status"],
                        "composeHash":v["compose_hash"],
                        "osMatchesSigned":workload_os_matches(&v, inv)
                    })
                }
                Err(e) => {
                    out["cloudError"] = json!({"code":e.0,"message":crate::diagnostics::message(e.0).unwrap_or_else(|| e.0.into())})
                }
            }
        }
        let managed_here = d["appId"].is_string() && d["phase"] != "deleted";
        if !managed_here && configured(&c.credentials["PHALA_CLOUD_API_KEY"]) {
            match self.cloud_workloads(&c) {
                Ok(list) => out["cloudWorkloads"] = json!(list),
                Err(e) => out["cloudWorkloadsError"] = json!({"code":e.0}),
            }
        }
        out["next"] = json!(
            "Use everycli doctor for readiness. Reconcile uncertain operations; never blindly repeat a cloud mutation."
        );
        Ok(out)
    }
    /// Phala workloads carrying this miner's signed VM name. A workload listed here
    /// while this profile records none was deployed from another computer or an
    /// earlier setup; it can be deleted with `everycli delete --app-id ID`.
    fn cloud_workloads(&self, c: &Context) -> Result<Vec<Value>> {
        let catalog = self.cloud(c)?.catalog("/cvms/paginated")?;
        Ok(catalog["items"]
            .as_array()
            .ok_or(Error("invalid_cloud_response"))?
            .iter()
            .filter(|v| v["name"] == c.invitation["request"]["name"])
            .filter(|v| matches("[0-9a-f]{40}", &v["app_id"]))
            .take(20)
            .map(|v| {
                json!({"appId":v["app_id"],"name":v["name"],
                    "status":v["status"].as_str().filter(|s| s.len() <= 40 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')),
                    "sameRelease":v["compose_hash"] == c.invitation["composeHash"]})
            })
            .collect())
    }
    pub fn doctor(&self) -> Result<Value> {
        self.diagnose(false, &|_| {})
    }
    pub fn health(&self) -> Result<Value> {
        self.diagnose(true, &|_| {})
    }
    /// Health with a line before each slow step, so `everycli ui` can show
    /// what is being checked while the network calls run.
    pub fn health_with_progress(&self, progress: &dyn Fn(&str)) -> Result<Value> {
        self.diagnose(true, progress)
    }
    fn diagnose(&self, health: bool, progress: &dyn Fn(&str)) -> Result<Value> {
        let c = match self.load(false) {
            Ok(c) => c,
            Err(e) => {
                let mut out = profile_diagnostic(&e);
                out["checks"] = json!([{"name":"Local miner profile","ok":false,"detail":e.0,"message":out["message"]}]);
                return Ok(out);
            }
        };
        progress("Checking your local miner profile and keys…");
        let inv = &c.invitation;
        let providers = invitation::provider_summary(inv, &c.credentials);
        let mut snapshot = Value::Null;
        let mut checks = vec![];
        let mut add = |name: &str, ok: bool, detail: &str| {
            checks.push(json!({"name":name,"ok":ok,"detail":detail}))
        };
        add(
            "Rust runtime",
            true,
            "Native executable; no Node.js or Python required.",
        );
        add(
            "Profile and permissions",
            true,
            "Signature, token binding, and owner-only files checked.",
        );
        add(
            "Deployment configuration",
            n(&inv["expiresAt"])? > now()
                || c.credentials["CONSOLE_AUTH"]["certificate"]["value"]["kind"]
                    == "everyframe-hotkey-delegation-v2",
            if n(&inv["expiresAt"])? > now() {
                "Signed setup configuration is current. Miner authorization has its own lifetime."
            } else {
                "Setup configuration refreshes automatically before management changes. Non-expiring miner authorization remains valid; the running worker is unaffected."
            },
        );
        add(
            "Phala credential",
            configured(&c.credentials["PHALA_CLOUD_API_KEY"]),
            "Your Phala account pays hosting.",
        );
        add(
            "Wallet enrollment",
            true,
            "Signed enrollment verified; no blockchain transaction is signed.",
        );
        for provider in providers.as_array().unwrap() {
            if provider["configured"] == true {
                add(
                    &format!("Provider: {}", s(&provider["provider"])?),
                    provider["releaseAllows"] == true,
                    invitation::provider_check_detail(provider["releaseAllows"] == true),
                );
            }
        }
        add(
            "Provider credentials",
            providers
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["usable"] == true),
            "Presence only; not a balance check.",
        );
        add(
            "Registry",
            !invitation::registry_required(inv)
                || configured(&c.credentials["DSTACK_DOCKER_PASSWORD"]),
            "Public releases do not send registry credentials.",
        );
        add(
            "Operation journal",
            !c.deployment["phase"]
                .as_str()
                .unwrap_or("")
                .ends_with("_intent"),
            "Unknown operations require reconciliation.",
        );
        progress("Contacting the EveryFrame coordinator…");
        match self.api(&c, "status", json!({})) {
            Ok(v) => {
                snapshot = v.clone();
                add(
                    "Coordinator",
                    true,
                    "Signature, nonce, timestamp and miner identity verified.",
                );
                let enabled_detail = if v["enabled"] == true {
                    "Miner is enabled on the coordinator.".into()
                } else {
                    readiness_detail("miner_disabled")
                };
                add("Miner enabled", v["enabled"] == true, &enabled_detail);
                let attestation = attestation_ready(&v, now());
                add(
                    "Workload attestation",
                    attestation.is_ok(),
                    &match attestation {
                        Ok(()) => {
                            "Automatic attestation accepted; session and heartbeat are current."
                                .into()
                        }
                        Err(e) => readiness_detail(e.0),
                    },
                );
                add(
                    "Accepting new work",
                    v["routingEnabled"] == true && v["draining"] == false,
                    if v["routingEnabled"] != true {
                        "Coordinator routing is disabled or unreported. Inspect everycli status."
                    } else if v["draining"] != false {
                        "Miner is draining or paused. Review everycli health before choosing to resume provider-billed work."
                    } else {
                        "Routing enabled and miner is not draining."
                    },
                );
                if v["routingPolicy"] == "discount-lottery-v1" {
                    add(
                        "Current model bid",
                        v["offers"].as_array().is_some_and(|a| {
                            a.iter()
                                .any(|o| o["offered"] == true && o["pricingCurrent"] == true)
                        }),
                        "At least one active offer with current pricing is required. Use everycli offers to review bids and model readiness.",
                    )
                };
                if !c.deployment["appId"].is_null() {
                    add(
                        "Deployment binding",
                        v["appId"] == c.deployment["appId"]
                            && v["composeHash"] == inv["composeHash"],
                        "Exact workload policy required.",
                    )
                }
            }
            Err(e) => add("Coordinator", false, e.0),
        };
        progress("Checking your worker in Phala Cloud…");
        let workload = self.approved_target(&c);
        let cloud_status = workload
            .as_ref()
            .ok()
            .and_then(|v| v["status"].as_str())
            .map(str::to_string);
        let workload_reason = workload
            .as_ref()
            .err()
            .and_then(|e| crate::diagnostics::message(e.0));
        match workload {
            Ok(v) => add(
                "Phala workload",
                v["status"] == "running",
                if v["status"] == "running" {
                    "Pinned app/name/compose checked; VM is running."
                } else {
                    "The verified VM is not running. Use everycli start for this same VM if it is stopped; do not deploy another worker."
                },
            ),
            Err(e) => add(
                "Phala workload",
                false,
                match e.0 {
                    "deployment_not_recorded"
                        if c.deployment.as_object().is_some_and(|d| d.is_empty()) =>
                    {
                        "No workload deployed in this local profile. For a new miner, next: everycli deploy --max-hourly-usd <limit>. Review the hosting quote; storage costs extra and this is not a total budget. If already deployed elsewhere, use the original management profile; do not redeploy."
                    }
                    "deployment_not_recorded" => {
                        "The local deployment record has no app ID; an interrupted operation may have created a paid workload. Preserve the profile and run everycli reconcile. Do not redeploy."
                    }
                    "invalid_deployment_app_id" => {
                        "The local deployment app ID is invalid. Preserve the profile and restore a trusted deployment record before cloud operations. Do not redeploy."
                    }
                    _ => workload_reason.as_deref().unwrap_or(e.0),
                },
            ),
        };
        if health {
            checks.extend(crate::health::runtime_checks(&snapshot, now()));
            Ok(json!({
                "ok":checks.iter().all(|c|c["ok"]==true),"checks":checks,
                "minerId":inv["minerId"],"network":inv["network"],"netuid":inv["netuid"],
                "checkedAt":now(),"cloudStatus":cloud_status,"activity":crate::health::activity(&snapshot),
                "generationSubmitted":false,"label":self.state.read("label",true)?["name"]
            }))
        } else {
            Ok(
                json!({"ok":checks.iter().all(|c|c["ok"]==true),"checks":checks,"cloudStatus":cloud_status}),
            )
        }
    }
    pub fn providers(&self) -> Result<Value> {
        self.state.prepare()?;
        if self.state.read("config", true)?.is_null() {
            let creds = self.state.read("credentials", true)?;
            return Ok(
                json!({"providers":invitation::provider_summary(&json!({}), &creds),"phalaConfigured":configured(&creds["PHALA_CLOUD_API_KEY"]),"note":"Local credential presence only. Initialize a signed deployment to determine release permissions."}),
            );
        }
        let c = self.load(false)?;
        Ok(
            json!({"providers":invitation::provider_summary(&c.invitation,&c.credentials),"phalaConfigured":configured(&c.credentials["PHALA_CLOUD_API_KEY"]),"note":"Local credential presence only; saved changes are not automatically applied to a running worker. Admission and pricing remain required."}),
        )
    }
    pub fn balances(&self, publish: bool) -> Result<Value> {
        if self.state.read("config", true)?.is_null() {
            need(!publish, "profile_not_initialized")?;
            let credentials = self.state.read("credentials", true)?;
            let rows = crate::balances::merge(
                &Value::Null,
                crate::balances::collect(self.http, &credentials),
                now(),
            );
            return Ok(
                json!({"minerId":null,"balances":rows,"published":false,"publishRequested":false,"localOnly":true,
                "note":"Account balances for keys saved on this computer. Shared balances must not be added across miners."}),
            );
        }
        let c = self.load(false)?;
        let local = crate::balances::collect(self.http, &c.credentials);
        let remote_result = if publish {
            need(!local.is_empty(), "no_local_api_keys_to_check")?;
            self.api(
                &c,
                "balances",
                json!({"balances":crate::balances::reports(&local)}),
            )
        } else {
            self.api(&c, "status", json!({}))
        };
        let remote_error = remote_result
            .as_ref()
            .err()
            .map(|e| crate::diagnostics::value(e.0));
        let remote = remote_result.ok();
        let rows = crate::balances::merge(
            &remote
                .as_ref()
                .map(|v| v["balances"].clone())
                .unwrap_or(Value::Null),
            local,
            now(),
        );
        Ok(
            json!({"minerId":c.invitation["minerId"],"balances":rows,"published":publish && remote.is_some(),"publishRequested":publish,"remoteUnavailable":remote.is_none(),"remoteError":remote_error,
            "note":"Account-level USD credit snapshots; not miner profit or spend allowance. Shared account balances must not be added across miners."}),
        )
    }
    pub fn offers(&self) -> Result<Value> {
        if self.state.read("config", true)?.is_null() {
            return self.catalog();
        }
        let c = self.load(false)?;
        let v = self.api(&c, "status", json!({}))?;
        need(v["offers"].is_array(), "offers_not_supported")?;
        Ok(crate::offer_catalog::offers(
            &v,
            &c.invitation,
            &c.credentials,
        ))
    }
    pub fn catalog(&self) -> Result<Value> {
        let nonce = id();
        let mut req = Request::get(
            format!(
                "{}/v1/catalog?nonce={nonce}",
                s(&self.trust["coordinatorUrl"])?.trim_end_matches('/')
            ),
            &["subnet.everyframe.studio"],
        );
        req.limit = 1000000;
        let response = self.http.json(req).map_err(|e| {
            if e.0 == "http_404" {
                Error("public_catalog_unavailable")
            } else {
                e
            }
        })?;
        let out = verified(&response, s(&self.trust["publicKey"])?)?;
        need(
            out["protocol"] == 1
                && out["action"] == "catalog"
                && out["nonce"] == nonce
                && (n(&out["at"])? - now()).abs() < 30000
                && out["chain"] == crate::hotkey::chain(&self.trust)?,
            "invalid_coordinator_response",
        )?;
        let rows = out["models"]
            .as_array()
            .ok_or(Error("invalid_coordinator_response"))?;
        need(rows.len() <= 512, "invalid_coordinator_response")?;
        Ok(
            json!({"discovery":true,"offers":rows,"note":out["note"],"next":"No wallet, provider key or VM needed to view this catalog. Run everycli setup when ready; pricing does not guarantee earnings."}),
        )
    }
    pub fn earnings(&self) -> Result<Value> {
        let c = self.load(false)?;
        let v = self.api(&c, "status", json!({}))?;
        let mut out = v["earnings"].clone();
        need(out.is_object(), "invalid_coordinator_response")?;
        out["minerId"] = v["minerId"].clone();
        out["asOf"] = v["at"].clone();
        Ok(out)
    }
    pub fn jobs(&self) -> Result<Value> {
        let c = self.load(false)?;
        let v = self.api(&c, "status", json!({}))?;
        Ok(
            json!({"minerId":v["minerId"],"asOf":v["at"],"jobsByModel":v["jobsByModel"],
            "note":"All-time completed jobs are accepted, verified outputs. Failed and cancelled counts describe attempts, not payments or alpha rewards."}),
        )
    }
    pub fn job_history(&self, query: Value) -> Result<Value> {
        crate::job_history::validate_query(&query)?;
        let c = self.load(false)?;
        match self.api(&c, "jobs", query) {
            Ok(v) => {
                crate::job_history::validate_page(&v["history"])?;
                Ok(
                    json!({"minerId":v["minerId"],"asOf":v["at"],"historyAvailable":true,"history":v["history"]}),
                )
            }
            Err(e) if e.0 == "http_404" => {
                let mut out = self.jobs()?;
                out["historyAvailable"] = json!(false);
                out["note"] = json!(
                    "Individual history is not available on this coordinator yet. Only all-time model counts are shown; no generation or retry was submitted."
                );
                Ok(out)
            }
            Err(e) => Err(e),
        }
    }
    pub fn offer_batch(
        &self,
        models: &str,
        discount: Option<&str>,
        withdraw: bool,
        confirm: &dyn Fn(&str) -> Result<()>,
    ) -> Result<Value> {
        self.offer_batch_inner(models, discount, withdraw, false, confirm)
    }
    pub fn offer_batch_preserving(
        &self,
        models: &str,
        confirm: &dyn Fn(&str) -> Result<()>,
    ) -> Result<Value> {
        self.offer_batch_inner(models, None, false, true, confirm)
    }
    fn offer_preview(&self, c: &Context, models: &[&str]) -> Result<Value> {
        match self.api(c, "offer-preview", json!({"models":models})) {
            Ok(preview) => {
                let rows = preview["offers"]
                    .as_array()
                    .ok_or(Error("invalid_coordinator_response"))?;
                need(
                    rows.len() == models.len()
                        && rows
                            .iter()
                            .zip(models)
                            .all(|(row, model)| row["model"] == **model),
                    "invalid_coordinator_response",
                )?;
                Ok(preview)
            }
            // Older coordinators only expose the signed status read.
            Err(e) if e.0 == "http_404" => self.api(c, "status", json!({})),
            Err(e) => Err(e),
        }
    }
    fn offer_batch_inner(
        &self,
        models: &str,
        discount: Option<&str>,
        withdraw: bool,
        keep_discounts: bool,
        confirm: &dyn Fn(&str) -> Result<()>,
    ) -> Result<Value> {
        let models: Vec<_> = models.split(',').collect();
        let unique: std::collections::HashSet<_> = models.iter().copied().collect();
        need(
            !models.is_empty()
                && models.len() <= MAX_OFFER_BATCH
                && unique.len() == models.len()
                && models.iter().all(|m| {
                    !m.is_empty()
                        && m.len() <= 150
                        && m.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"/-_.".contains(&b))
                }),
            "invalid_offer_batch",
        )?;
        let discount_bp = if withdraw || keep_discounts {
            0
        } else {
            invitation::discount(discount.ok_or(Error("missing_option").option("--discount-pct"))?)?
        };
        let _lock = self.state.lock()?;
        let c = self.load(false)?;
        let status = self.offer_preview(&c, &models)?;
        need(
            status["batchOffersSupported"] == true,
            "batch_offers_not_supported",
        )?;
        let entries = status["offers"]
            .as_array()
            .ok_or(Error("offers_not_supported"))?;
        let mut changes = Vec::new();
        let mut lines = Vec::new();
        for model in models {
            let entry = entries
                .iter()
                .find(|e| e["model"] == model)
                .ok_or(Error("model_not_allowed"))?;
            if (withdraw && entry["offered"] != true && entry["automaticOffer"]["managed"] != true)
                || (keep_discounts && entry["offered"] == true)
            {
                continue;
            }
            let bp = if withdraw || keep_discounts {
                if entry["discountBp"].is_null() {
                    0
                } else {
                    n(&entry["discountBp"])?
                }
            } else {
                discount_bp
            };
            need((0..=9990).contains(&bp), "invalid_discount")?;
            if !withdraw {
                need(
                    crate::model_availability::retired(model).is_none()
                        && !matches!(
                            entry["providerAvailability"]["status"].as_str(),
                            Some("removed" | "deprecated")
                        ),
                    "provider_model_unavailable",
                )?;
            }
            if withdraw {
                lines.push(format!("Withdraw {model}"));
            } else {
                let base = n(&entry["baseMinerRewardMicrousd"])
                    .map_err(|_| Error("offer_pricing_unavailable"))?;
                need(
                    base > 0 && entry["pricingHash"].is_string(),
                    "offer_pricing_unavailable",
                )?;
                let reward = base
                    .checked_mul(10000 - bp)
                    .and_then(|v| v.checked_add(9999))
                    .ok_or(Error("invalid_price"))?
                    / 10000;
                lines.push(format!(
                    "{model}: {:.2}% discount · ${:.6} reference work value",
                    bp as f64 / 100.,
                    reward as f64 / 1e6
                ));
            }
            changes.push(json!({"model":model,"discountBp":bp,"active":!withdraw,
                "expectedRevision":entry["revision"],"pricingHash":entry["pricingHash"]}));
        }
        if changes.is_empty() {
            return Ok(json!({"minerId":status["minerId"],"offers":[],"unchanged":true}));
        }
        // Include the entire reviewed payload in the question fingerprint. Even
        // equal reference prices with changed rate schedules need fresh approval.
        let review =
            crate::protocol::digest(&json!({"minerId":status["minerId"],"offers":changes}))?;
        confirm(&format!(
            "Apply {} offers together? If any price or revision changed, none are applied.\n{}\nActual job value varies by settings; provider bills do not decrease. No guaranteed traffic or profit. Existing jobs keep their locked price.\nReview ID: {review}",
            changes.len(),
            lines.join("\n")
        ))?;
        // One POST, never retried on an uncertain transport result.
        let mut payload = json!({"offers":changes});
        if status["action"] == "offer-preview" {
            payload["compact"] = json!(true);
        }
        let out = self.api(&c, "offer-batch", payload).map_err(|e| {
            if e.0 == "http_404" {
                Error("batch_offer_endpoint_unavailable")
            } else {
                e
            }
        })?;
        let saved = out["offers"]
            .as_array()
            .ok_or(Error("invalid_coordinator_response"))?;
        need(saved.len() == changes.len(), "invalid_coordinator_response")?;
        for change in &changes {
            let matching: Vec<_> = saved
                .iter()
                .filter(|e| e["model"] == change["model"])
                .collect();
            need(matching.len() == 1, "invalid_coordinator_response")?;
            let entry = matching[0];
            need(
                n(&entry["revision"])? == n(&change["expectedRevision"])? + 1
                    && entry["offered"] == change["active"]
                    && entry["discountBp"] == change["discountBp"],
                "invalid_coordinator_response",
            )?;
        }
        Ok(out)
    }
    pub fn offer(
        &self,
        model: &str,
        discount: Option<&str>,
        withdraw: bool,
        confirm: &dyn Fn(&str) -> Result<()>,
    ) -> Result<Value> {
        if !withdraw {
            invitation::discount(
                discount.ok_or(Error("missing_option").option("--discount-pct"))?,
            )?;
        }
        need(!model.is_empty() && model.len() <= 150, "model_required")?;
        let _lock = self.state.lock()?;
        let c = self.load(false)?;
        let status = self.offer_preview(&c, &[model])?;
        let entry = status["offers"]
            .as_array()
            .and_then(|a| a.iter().find(|o| o["model"] == model))
            .ok_or(Error("model_not_allowed"))?;
        let bp = if withdraw {
            entry["discountBp"].as_i64().unwrap_or(0)
        } else {
            invitation::discount(discount.ok_or(Error("invalid_discount"))?)?
        };
        if !withdraw {
            need(
                crate::model_availability::retired(model).is_none()
                    && !matches!(
                        entry["providerAvailability"]["status"].as_str(),
                        Some("removed" | "deprecated")
                    ),
                "provider_model_unavailable",
            )?;
            let base = n(&entry["baseMinerRewardMicrousd"])
                .map_err(|_| Error("offer_pricing_unavailable"))?;
            need(
                base > 0 && entry["pricingHash"].is_string(),
                "offer_pricing_unavailable",
            )?;
            let reward =
                (base.checked_mul(10000 - bp).ok_or(Error("invalid_price"))? + 9999) / 10000;
            let scope = if model.starts_with("studio/media/") {
                "example media work-value target; each job is repriced for its settings and references. This is not an actual provider invoice. Review everycli offers --json for the rate schedule"
            } else if model.starts_with("studio/") {
                "five-second reference target; actual job value varies with duration, resolution, aspect and reference media. Review everycli offers --json for the rate schedule"
            } else {
                "job target"
            };
            confirm(&format!(
                "Offer {model} at {}% discount, ${:.6}/{scope}. Provider bills do not decrease; no guaranteed traffic or profit.",
                bp as f64 / 100.,
                reward as f64 / 1e6
            ))?
        } else {
            confirm("Withdraw this offer? Existing assignments retain their locked price.")?
        };
        let mut payload = json!({"model":model,"discountBp":bp,"active":!withdraw,"expectedRevision":entry["revision"],"pricingHash":entry["pricingHash"]});
        if status["action"] == "offer-preview" {
            payload["compact"] = json!(true);
        }
        let out = self.api(&c, "offer", payload)?;
        let saved = out["offers"]
            .as_array()
            .and_then(|a| a.iter().find(|o| o["model"] == model))
            .ok_or(Error("invalid_coordinator_response"))?;
        need(
            n(&saved["revision"])? == n(&entry["revision"])? + 1
                && saved["offered"] == !withdraw
                && saved["discountBp"] == bp,
            "invalid_coordinator_response",
        )?;
        Ok(json!({"minerId":out["minerId"],"routingPolicy":out["routingPolicy"],"offers":[saved]}))
    }
    pub fn hosting(&self, c: &Context, limit: f64) -> Result<Value> {
        need(
            limit.is_finite() && limit > 0. && limit <= 100.,
            "compute_limit_required",
        )?;
        let families = self.cloud(c)?.get("/instance-types")?;
        let offer = families["result"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|f| f["items"].as_array().into_iter().flatten())
            .find(|v| v["id"] == c.invitation["request"]["instance_type"])
            .ok_or(Error("hosting_limit_exceeded"))?;
        let rate = offer["hourly_rate"]
            .as_f64()
            .or_else(|| offer["hourly_rate"].as_str()?.parse().ok())
            .unwrap_or(f64::INFINITY);
        need(
            offer["requires_gpu"] == false && rate.is_finite() && rate >= 0. && rate <= limit,
            "hosting_limit_exceeded",
        )?;
        Ok(offer.clone())
    }
    pub fn ensure_ready(&self, c: &Context, status: &Value) -> Result<()> {
        need(status["enabled"] == true, "miner_disabled")?;
        need(
            status["appId"] == c.deployment["appId"],
            "deployment_app_mismatch",
        )?;
        need(
            status["composeHash"] == c.invitation["composeHash"],
            "deployment_compose_mismatch",
        )?;
        attestation_ready(status, now())
    }
    pub fn drain(&self, c: &Context) -> Result<Value> {
        let status = self.api(c, "drain", json!({}))?;
        need(status["draining"] == true, "drain_not_confirmed")?;
        need(status["activeJobs"] == 0, "draining_in_progress")?;
        Ok(status)
    }
    pub fn deploy(&self, limit: f64, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        let _lock = self.state.lock()?;
        let mut c = self.load(true)?;
        let mut replacing = c.deployment["phase"] == "deleted";
        need(
            c.deployment.as_object().is_some_and(|o| o.is_empty())
                || c.deployment["phase"] == "deleted",
            "deployment_already_recorded",
        )?;
        // Refresh an attached same-hotkey profile once, before any paid action.
        // Never retry deploy itself: a later error may follow a successful POST.
        let mut status = if c.invitation["publicOnboarding"] == true {
            Some(match self.api(&c, "status", json!({})) {
                Err(e) if e.0 == "coordinator_auth_rejected" => {
                    self.reconnect_locked(None, &|_| Ok(()))?;
                    c = self.load(true)?;
                    self.api(&c, "status", json!({}))?
                }
                other => other?,
            })
        } else {
            None
        };
        // `reconnect` retired the deleted VM's binding and fetched a fresh
        // deployment: create a new VM, not a same-release replacement.
        if replacing
            && c.invitation["appId"].is_null()
            && c.invitation["previousComposeHash"].is_null()
            && status
                .as_ref()
                .is_some_and(|s| s["appId"] == "0".repeat(40))
        {
            replacing = false;
        }
        if !replacing && let Some(current) = &status {
            // A fresh device must not pay to create a second VM while the
            // coordinator is still bound to the first one.
            need(
                current["appId"] == "0".repeat(40),
                "deleted_workload_reconnect_required",
            )?;
            need(
                matches("[0-9a-f]{64}", &current["composeHash"]),
                "invalid_coordinator_response",
            )?;
            if current["deploymentRefreshAvailable"] == true
                || current["composeHash"] != c.invitation["composeHash"]
            {
                self.reconnect_locked(None, &|_| Ok(()))?;
                c = self.load(true)?;
                let refreshed = self.api(&c, "status", json!({}))?;
                need(
                    refreshed["appId"] == "0".repeat(40)
                        && refreshed["composeHash"] == c.invitation["composeHash"],
                    "reconnect_target_mismatch",
                )?;
                status = Some(refreshed);
            }
        }
        let inv = &c.invitation;
        need(
            (inv["appId"].is_null() && inv["previousComposeHash"].is_null())
                || (replacing && inv["publicOnboarding"] == true),
            "initial_invitation_required",
        )?;
        if replacing && inv["publicOnboarding"] == true {
            let status = status
                .as_ref()
                .ok_or(Error("invalid_coordinator_response"))?;
            need(
                status["replacementSupported"] == true,
                "replacement_not_supported",
            )?;
            need(
                status["appId"] == c.deployment["appId"]
                    && status["composeHash"] == inv["composeHash"],
                "deployment_binding_mismatch",
            )?;
            need(status["activeJobs"] == 0, "active_jobs")?;
        }
        let cloud = self.cloud(&c)?;
        let images = cloud.catalog("/os-images")?;
        need(
            os_listed(&images, inv),
            if replacing {
                "replacement_os_retired"
            } else {
                "os_catalog_changed"
            },
        )?;
        let offer = self.hosting(&c, limit)?;
        let current = cloud.catalog("/cvms/paginated")?;
        need(
            !current["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["name"] == inv["request"]["name"] && v["status"] != "deleted"),
            "existing_cloud_workload",
        )?;
        need(
            compose_hash(&inv["request"]["compose_file"])? == inv["composeHash"],
            "compose_hash_mismatch",
        )?;
        encrypt(inv, &c.credentials, &"11".repeat(32), false)?;
        confirm(&format!(
            "Create {} on {}: compute {}/hour plus 20GB storage. No automatic total spending cap or shutdown. No video generated by this command.",
            s(&inv["request"]["name"])?,
            s(&inv["request"]["image"])?,
            usd_rate(&offer["hourly_rate"])
        ))?;
        if replacing && inv["publicOnboarding"] == true {
            let status = self.api(&c, "drain", json!({}))?;
            need(
                status["draining"] == true && status["activeJobs"] == 0,
                "active_jobs",
            )?;
        }
        let mut state = json!({"phase":"provision_intent","startedAt":now(),"computeHourlyUsd":offer["hourly_rate"].as_str().map(str::to_string).unwrap_or(offer["hourly_rate"].to_string()),"appId":null});
        if replacing && inv["publicOnboarding"] == true {
            state["replacesAppId"] = c.deployment["appId"].clone();
        }
        self.state.write("deployment", &state)?;
        let p = cloud.mutate("/cvms/provision", "POST", &inv["request"], false)?;
        let mut diagnostic = json!({});
        for k in ["app_id", "compose_hash", "os_image_hash", "instance_type"] {
            if p[k].as_str().is_some_and(|s| s.len() <= 200) {
                diagnostic[k] = p[k].clone()
            }
        }
        state["provisionResponse"] = diagnostic;
        self.state.write("deployment", &state)?;
        let mismatch = if !matches("[0-9a-f]{40}", &p["app_id"]) {
            Some("invalid_provision_app_id")
        } else if p["compose_hash"] != inv["composeHash"] {
            Some("provision_compose_mismatch")
        } else if p["os_image_hash"] != inv["osImageHash"] {
            Some("provision_os_image_mismatch")
        } else if !matches("[0-9a-fA-F]{64}", &p["app_env_encrypt_pubkey"]) {
            Some("invalid_provision_encryption_key")
        } else if !p["kms_info"]["slug"].is_string() {
            Some("invalid_provision_kms")
        } else {
            None
        };
        if let Some(reason) = mismatch {
            return Err(Error("unexpected_provision").caused_by(&Error(reason)));
        }
        state["phase"] = json!("provisioned");
        state["appId"] = p["app_id"].clone();
        state["encryptionKey"] = p["app_env_encrypt_pubkey"].clone();
        state["kms"] = p["kms_info"]["slug"].clone();
        self.state.write("deployment", &state)?;
        let mut body = encrypt(inv, &c.credentials, s(&state["encryptionKey"])?, false)?;
        body["app_id"] = state["appId"].clone();
        body["compose_hash"] = inv["composeHash"].clone();
        state["phase"] = json!("commit_intent");
        self.state.write("deployment", &state)?;
        let out = cloud.mutate("/cvms", "POST", &body, false)?;
        need(
            out["app_id"] == state["appId"] && out["name"] == inv["request"]["name"],
            "unexpected_commit",
        )?;
        state["phase"] = json!("awaiting_attestation");
        self.state.write("deployment", &state)?;
        self.bind_public_app(&c, &state)?;
        Ok(
            json!({"phase":state["phase"],"appId":state["appId"],"composeHash":inv["composeHash"],"next":PENDING}),
        )
    }
    pub fn activate(&self, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        self.activate_keys(confirm, false)
    }
    fn bind_public_app(&self, c: &Context, deployment: &Value) -> Result<()> {
        if c.invitation["publicOnboarding"] != true {
            return Ok(());
        }
        let mut body =
            json!({"appId":deployment["appId"],"composeHash":c.invitation["composeHash"]});
        if deployment["replacesAppId"].is_string() {
            body["previousAppId"] = deployment["replacesAppId"].clone();
        }
        let out = self.api(c, "bind-app", body)?;
        need(
            out["appId"] == deployment["appId"]
                && out["composeHash"] == c.invitation["composeHash"],
            "deployment_binding_mismatch",
        )?;
        if deployment["replacesAppId"].is_string() {
            let mut updated = self.validate(&out["deployment"], false)?;
            need(
                updated["appId"] == deployment["appId"],
                "deployment_binding_mismatch",
            )?;
            let mut expected = c.invitation.clone();
            for k in ["appId", "issuedAt", "expiresAt"] {
                updated.as_object_mut().unwrap().remove(k);
                expected.as_object_mut().unwrap().remove(k);
            }
            need(updated == expected, "deployment_binding_mismatch")?;
            let mut config = c.config.clone();
            config["invitation"] = out["deployment"].clone();
            self.state.write("config", &config)?;
        }
        Ok(())
    }
    pub fn apply_api_keys(&self, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        self.activate_keys(confirm, true)
    }
    fn activate_keys(&self, confirm: &dyn Fn(&str) -> Result<()>, refresh: bool) -> Result<Value> {
        let _lock = self.state.lock()?;
        self.activate_keys_locked(confirm, refresh)
    }
    pub(crate) fn activate_keys_locked(
        &self,
        confirm: &dyn Fn(&str) -> Result<()>,
        refresh: bool,
    ) -> Result<Value> {
        self.activate_keys_locked_mode(confirm, refresh, false)
    }
    pub(crate) fn activate_keys_locked_mode(
        &self,
        confirm: &dyn Fn(&str) -> Result<()>,
        refresh: bool,
        enrolling_updater: bool,
    ) -> Result<Value> {
        let c = self.load(true)?;
        need(
            if refresh {
                ["running", "drained", "awaiting_readmission"]
                    .contains(&c.deployment["phase"].as_str().unwrap_or(""))
            } else {
                c.deployment["phase"] == "awaiting_attestation"
            },
            "activation_not_ready",
        )?;
        self.ensure_ready(&c, &self.api(&c, "status", json!({}))?)?;
        let info = self.approved_target(&c)?;
        need(info["status"] == "running", "worker_not_running")?;
        let cloud = self.cloud(&c)?;
        let key = cloud.deployment_encryption_key(&info, &c.deployment)?;
        let body = encrypt(&c.invitation, &c.credentials, &key, true)?;
        confirm(
            "Release provider keys into this verified workload and restart it? Work remains paused until fresh attestation and everycli resume.",
        )?;
        let drained = if enrolling_updater {
            let v = self.api(&c, "worker-auto-drain", json!({}))?;
            need(
                v["draining"] == true && v["activeJobs"] == 0,
                "draining_in_progress",
            )?;
            v
        } else {
            self.drain(&c)?
        };
        self.ensure_ready(&c, &drained)?;
        let mut state = c.deployment.clone();
        state["phase"] = json!("activate_intent");
        state["operationAt"] = json!(now());
        self.state.write("deployment", &state)?;
        let out = cloud.mutate(
            &format!("{}/envs", Cloud::app_path(s(&state["appId"])?)?),
            "PATCH",
            &body,
            false,
        )?;
        need(
            out["status"] == "in_progress" && out["allowed_envs_changed"] == false,
            "unexpected_environment_update",
        )?;
        state["phase"] = json!("awaiting_readmission");
        state["providerConfigured"] = json!(true);
        self.state.write("deployment", &state)?;
        Ok(
            json!({"ok":true,"phase":state["phase"],"next":"Wait for fresh post-restart TEE admission, then everycli resume. No generation submitted."}),
        )
    }
    pub fn resume(&self, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        let _lock = self.state.lock()?;
        self.resume_locked(confirm)
    }
    pub(crate) fn resume_locked(&self, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        let c = self.load(true)?;
        let phase = s(&c.deployment["phase"])?;
        need(
            ["awaiting_readmission", "running", "drained"].contains(&phase),
            "resume_not_ready",
        )?;
        let status = self.api(&c, "status", json!({}))?;
        need(
            self.approved_target(&c)?["status"] == "running",
            "worker_not_running",
        )?;
        self.ensure_ready(&c, &status)?;
        if phase == "awaiting_readmission" {
            need(
                n(&status["attestation"]["at"])? > n(&c.deployment["operationAt"])?
                    && n(&status["attestation"]["at"])?
                        > c.deployment["previousAttestationAt"].as_i64().unwrap_or(0),
                "post_restart_attestation_required",
            )?
        };
        confirm(
            "Accept paid provider work when routing is enabled? Your provider account pays for assignments.",
        )?;
        self.ensure_ready(&c, &self.api(&c, "status", json!({}))?)?;
        let out = self.api(&c, "resume", json!({}))?;
        need(out["draining"] == false, "resume_not_confirmed")?;
        let mut d = c.deployment;
        d["phase"] = json!("running");
        self.state.write("deployment", &d)?;
        Ok(json!({"phase":"running","draining":false,"routingEnabled":out["routingEnabled"]}))
    }
    pub fn stop(&self, drain_only: bool, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        self.stop_mode(drain_only, false, confirm)
    }
    fn cloud_context(&self) -> Result<Context> {
        // Cloud shutdown must survive expired delegates and coordinator outages.
        // Still verify the signed target, local permissions and cloud identity.
        self.state.prepare()?;
        let config = self.state.read("config", false)?;
        let invitation = self.validate(&config["invitation"], true)?;
        Ok(Context {
            config,
            invitation,
            credentials: self.state.read("credentials", false)?,
            // A profile that never deployed has no record; commands that need
            // one fail with deployment_not_recorded below.
            deployment: match self.state.read("deployment", true)? {
                Value::Null => json!({}),
                d => d,
            },
        })
    }
    fn recover_cloud_target(&self, c: &mut Context) -> Result<()> {
        if c.deployment["appId"].is_string() {
            return Ok(());
        }
        need(
            c.deployment["phase"] == "provision_intent",
            "deployment_not_recorded",
        )?;
        let catalog = self.cloud(c)?.catalog("/cvms/paginated")?;
        let matches = catalog["items"]
            .as_array()
            .ok_or(Error("invalid_cloud_response"))?
            .iter()
            .filter(|v| v["name"] == c.invitation["request"]["name"])
            .collect::<Vec<_>>();
        need(
            matches.len() == 1,
            "cloud_target_ambiguous_use_phala_console",
        )?;
        c.deployment["appId"] = matches[0]["app_id"].clone();
        self.target(c, true)?;
        self.state.write("deployment", &c.deployment)
    }
    pub fn stop_mode(
        &self,
        drain_only: bool,
        force: bool,
        confirm: &dyn Fn(&str) -> Result<()>,
    ) -> Result<Value> {
        let _lock = self.state.lock()?;
        need(!(drain_only && force), "conflicting_stop_options")?;
        let mut c = self.cloud_context()?;
        if !drain_only {
            self.recover_cloud_target(&mut c)?;
        }
        let phase = c.deployment["phase"].as_str().unwrap_or("");
        confirm(if drain_only {
            "Block new assignments while current work finishes?"
        } else if force {
            "Emergency shutdown of the verified VM, even if the coordinator is unreachable or a job is active? Paid in-flight work may be lost. Storage remains billable."
        } else {
            "Drain then gracefully shut down this exact VM? Storage may still cost money. No VM or data deleted."
        })?;
        let status = self.api(&c, "drain", json!({}));
        if !force && status.is_err() {
            return Err(Error("coordinator_unavailable_use_stop_force"));
        }
        let status = status.unwrap_or(Value::Null);
        if !force {
            need(status["draining"] == true, "drain_not_confirmed")?;
        }
        if drain_only || (!force && n(&status["activeJobs"])? > 0) {
            return Ok(
                json!({"phase":"draining","activeJobs":status["activeJobs"],"next":"VM still incurs charges; run stop after active work finishes."}),
            );
        };
        let info = self.target(&c, true)?;
        if ["stopped", "exited"].contains(&s(&info["status"])?) {
            let mut state = c.deployment.clone();
            state["phase"] = json!("stopped");
            self.state.write("deployment", &state)?;
            return Ok(
                json!({"phase":"stopped","next":"Already stopped. Reconcile local state; storage may still be billed."}),
            );
        };
        if ["stopping", "stop_intent"].contains(&phase) {
            return Ok(
                json!({"phase":phase,"cloudStatus":info["status"],"next":"Shutdown already requested; no duplicate request sent. If shutdown is stuck, use the Phala console or everycli delete with the exact app ID."}),
            );
        }
        let cloud = self.cloud(&c)?;
        let mut state = c.deployment.clone();
        state["phase"] = json!("stop_intent");
        state["operationAt"] = json!(now());
        self.state.write("deployment", &state)?;
        cloud.mutate(
            &format!("{}/shutdown", Cloud::app_path(s(&state["appId"])?)?),
            "POST",
            &json!({}),
            true,
        )?;
        state["phase"] = json!("stopping");
        self.state.write("deployment", &state)?;
        Ok(
            json!({"phase":"stopping","next":"Reconcile shutdown completion; storage may still be billed."}),
        )
    }
    pub fn delete(&self, app_id: &str, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        let _lock = self.state.lock()?;
        let mut c = self.cloud_context()?;
        let recorded = c.deployment["appId"].is_string();
        if !recorded && c.deployment["phase"] != "provision_intent" {
            return self.delete_unrecorded(&c, app_id, confirm);
        }
        self.recover_cloud_target(&mut c)?;
        need(c.deployment["appId"] == app_id, "deployment_app_mismatch")?;
        if c.deployment["phase"] == "deleted" {
            return Ok(json!({"phase":"deleted","appId":app_id}));
        }
        let info = match self.deletion_target(&c) {
            Err(e)
                if e.0 == "phala_http_404"
                    && ["delete_intent", "deleting"]
                        .contains(&c.deployment["phase"].as_str().unwrap_or("")) =>
            {
                let mut state = c.deployment.clone();
                state["phase"] = json!("deleted");
                self.state.write("deployment", &state)?;
                return Ok(json!({"phase":"deleted","appId":app_id}));
            }
            other => other?,
        };
        if ["delete_intent", "deleting"].contains(&c.deployment["phase"].as_str().unwrap_or("")) {
            return Ok(
                json!({"phase":c.deployment["phase"],"appId":app_id,"next":"Deletion not yet confirmed; no duplicate request sent. Check the Phala console, or rerun this command to check removal."}),
            );
        }
        confirm(&format!(
            "Permanently DELETE VM {app_id} ({}) and its storage? This is irreversible; active jobs and local VM data will be lost. Other cloud resources and provider subscriptions are not deleted.",
            s(&info["name"])?
        ))?;
        let drained = self.api(&c, "drain", json!({})).is_ok();
        let mut state = c.deployment.clone();
        state["phase"] = json!("delete_intent");
        state["operationAt"] = json!(now());
        self.state.write("deployment", &state)?;
        self.cloud(&c)?
            .request(&Cloud::app_path(app_id)?, "DELETE", None, false, true)?;
        state["phase"] = json!("deleting");
        self.state.write("deployment", &state)?;
        Ok(
            json!({"phase":"deleting","appId":app_id,"coordinatorDrained":drained,"next":"VM deletion accepted, not yet confirmed. Rerun this command to verify removal and check final storage charges in Phala Billing. Other resources/subscriptions are unchanged; preserve this local management record."}),
        )
    }
    /// Deletes a workload with this miner's signed name that this profile did not
    /// deploy (another computer, or an earlier setup). Journal the exact target
    /// before deletion so a lost response cannot cause another destructive call.
    fn delete_unrecorded(
        &self,
        c: &Context,
        app_id: &str,
        confirm: &dyn Fn(&str) -> Result<()>,
    ) -> Result<Value> {
        Cloud::app_path(app_id)?;
        let found = self
            .cloud_workloads(c)?
            .into_iter()
            .find(|w| w["appId"] == app_id);
        let Some(workload) = found else {
            // Already gone, or not one of this miner's workloads.
            return Err(Error("cloud_workload_not_found"));
        };
        let info = self.cloud(c)?.info(app_id)?;
        need(
            info["app_id"] == app_id
                && info["name"] == c.invitation["request"]["name"]
                && matches("[0-9a-f]{64}", &info["compose_hash"]),
            "target_mismatch",
        )?;
        if ["deleting", "deleted"].contains(&workload["status"].as_str().unwrap_or("")) {
            self.state.write("deployment", &json!({"phase":"deleting","appId":app_id,"deletionComposeHash":info["compose_hash"],"operationAt":now()}))?;
            return Ok(
                json!({"phase":"deleting","appId":app_id,"recordedHere":false,"next":"Deletion already requested; no duplicate request sent. Check again with everycli status."}),
            );
        }
        confirm(&format!(
            "Permanently DELETE VM {app_id} ({}), which this computer did not deploy? This is irreversible; active jobs and its VM data will be lost. Other cloud resources and provider subscriptions are not deleted.",
            s(&info["name"])?
        ))?;
        let drained = self.api(c, "drain", json!({})).is_ok();
        let mut state = json!({"phase":"delete_intent","appId":app_id,"deletionComposeHash":info["compose_hash"],"operationAt":now()});
        self.state.write("deployment", &state)?;
        self.cloud(c)?
            .request(&Cloud::app_path(app_id)?, "DELETE", None, false, true)?;
        state["phase"] = json!("deleting");
        self.state.write("deployment", &state)?;
        Ok(
            json!({"phase":"deleting","appId":app_id,"recordedHere":false,"coordinatorDrained":drained,"next":"Deletion journal saved. Rerun everycli delete with this app ID to confirm removal before deploying again."}),
        )
    }
    fn deletion_target(&self, c: &Context) -> Result<Value> {
        if c.deployment["deletionComposeHash"].is_null() {
            return self.target(c, true);
        }
        let info = self.cloud(c)?.info(s(&c.deployment["appId"])?)?;
        need(
            info["app_id"] == c.deployment["appId"]
                && info["name"] == c.invitation["request"]["name"]
                && info["compose_hash"] == c.deployment["deletionComposeHash"],
            "target_mismatch",
        )?;
        Ok(info)
    }
    pub fn label(&self, name: Option<&str>) -> Result<Value> {
        if let Some(name) = name {
            need(
                !name.trim().is_empty()
                    && name.chars().count() <= 64
                    && !name.chars().any(char::is_control),
                "invalid_worker_label",
            )?;
            let _lock = self.state.lock()?;
            self.state.write("label", &json!({"name":name.trim()}))?;
        }
        Ok(
            json!({"label":self.state.read("label",true)?["name"],"scope":"local-profile","signedVmNameChanged":false}),
        )
    }
    pub fn logs(&self) -> Result<Value> {
        let c = self.cloud_context()?;
        self.target(&c, true)?;
        let composition = self.cloud(&c)?.get(&format!(
            "{}/composition",
            Cloud::app_path(s(&c.deployment["appId"])?)?
        ))?;
        let containers = composition["containers"]
            .as_array()
            .ok_or(Error("worker_logs_unavailable"))?;
        let mut events = vec![];
        for container in containers.iter().take(8) {
            let Some(endpoint) = container["log_endpoint"].as_str() else {
                continue;
            };
            let mut url = crate::network::safe_url(
                endpoint,
                &["*.phala.network".into(), "*.phala.com".into()],
            )?;
            url.query_pairs_mut()
                .append_pair("tail", "100")
                .append_pair("text", "true")
                .append_pair("bare", "true");
            let mut request = Request::get(url.to_string(), &["*.phala.network", "*.phala.com"]);
            request.limit = 512000;
            // Never forward the Phala API token to a log host, or expose raw
            // container lines: publish only structured worker diagnostic fields.
            let bytes = self.http.bytes(request)?;
            for line in String::from_utf8_lossy(&bytes).lines().take(200) {
                let Ok(value) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if ![
                    "worker_cycle",
                    "worker_cycle_failed",
                    "generation_failed",
                    "submission_rejected",
                    "submission_uncertain",
                ]
                .iter()
                .any(|e| value["event"] == *e)
                {
                    continue;
                }
                let mut event = json!({"event":value["event"]});
                for key in ["reason", "state", "jobId", "attemptId"] {
                    let field = if value[key].is_null() {
                        &value["result"][key]
                    } else {
                        &value[key]
                    };
                    if crate::matches("[a-zA-Z0-9_-]{1,160}", field) {
                        event[key] = field.clone();
                    }
                }
                events.push(event);
            }
        }
        Ok(
            json!({"appId":c.deployment["appId"],"label":self.state.read("label",true)?["name"],"events":events,"note":"Last 100 lines per container; only structured worker events are shown. No public-log setting was changed. For boot or private logs, use the authenticated Phala console."}),
        )
    }
    pub fn start(&self, limit: f64, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        let _lock = self.state.lock()?;
        let c = self.load(true)?;
        need(
            !["start_intent", "starting"].contains(&c.deployment["phase"].as_str().unwrap_or("")),
            "start_pending_reconciliation",
        )?;
        need(
            [
                "stopped",
                "running",
                "drained",
                "awaiting_attestation",
                "awaiting_readmission",
            ]
            .iter()
            .any(|phase| c.deployment["phase"] == *phase),
            "start_not_ready",
        )?;
        let info = self.approved_target(&c)?;
        need(
            ["stopped", "exited"].contains(&s(&info["status"])?),
            "cloud_not_stopped",
        )?;
        need(info["in_progress"] != true, "cloud_operation_in_progress")?;
        let rate = self.hosting(&c, limit)?;
        confirm(&format!(
            "Start the existing VM: compute {}/hour plus storage? No new VM; fresh admission required.",
            usd_rate(&rate["hourly_rate"])
        ))?;
        self.drain(&c)?;
        let cloud = self.cloud(&c)?;
        let mut state = c.deployment.clone();
        state.as_object_mut().unwrap().remove("startRejected");
        state.as_object_mut().unwrap().remove("startFailure");
        state["phase"] = json!("start_intent");
        state["operationAt"] = json!(now());
        self.state.write("deployment", &state)?;
        if let Err(e) = cloud.mutate(
            &format!("{}/start", Cloud::app_path(s(&state["appId"])?)?),
            "POST",
            &json!({}),
            true,
        ) {
            if definitive_rejection(e.0) {
                // The request was rejected, so a new cloud operation was not
                // accepted. Keep the reason, but do not strand a stopped VM
                // in an uncertain-intent phase after a conclusive 4xx.
                state["phase"] = json!("stopped");
                state["startRejected"] =
                    json!({"code":crate::diagnostics::safe_code(e.0),"at":now()});
                self.state.write("deployment", &state)?;
            }
            return Err(e);
        }
        state["phase"] = json!("starting");
        self.state.write("deployment", &state)?;
        Ok(
            json!({"phase":"starting","next":"Reconcile after cloud reports running; obtain fresh admission before resume."}),
        )
    }
    pub fn update(&self, envelope: &Value, confirm: &dyn Fn(&str) -> Result<()>) -> Result<Value> {
        let _lock = self.state.lock()?;
        self.update_locked(envelope, confirm)
    }
    pub(crate) fn update_locked(
        &self,
        envelope: &Value,
        confirm: &dyn Fn(&str) -> Result<()>,
    ) -> Result<Value> {
        let c = self.load(false)?;
        let inv = self.validate(envelope, false)?;
        let old = &c.invitation;
        let d = &c.deployment;
        need(
            [
                "running",
                "drained",
                "awaiting_attestation",
                "awaiting_readmission",
            ]
            .contains(&s(&d["phase"])?),
            "update_not_ready",
        )?;
        need(
            [
                "minerId",
                "hotkey",
                "tokenHash",
                "authMode",
                "keyVersion",
                "osImageHash",
            ]
            .iter()
            .all(|k| inv[k] == old[k])
                && inv["appId"] == d["appId"]
                && inv["previousComposeHash"] == old["composeHash"]
                && inv["composeHash"] != inv["previousComposeHash"]
                && inv["request"]["name"] == old["request"]["name"],
            "update_target_mismatch",
        )?;
        need(
            compose_hash(&inv["request"]["compose_file"])? == inv["composeHash"],
            "compose_hash_mismatch",
        )?;
        let info = self.approved_target(&c)?;
        need(info["status"] == "running", "worker_not_running")?;
        let cloud = self.cloud(&c)?;
        let key = cloud.deployment_encryption_key(&info, d)?;
        let mut body = encrypt(&inv, &c.credentials, &key, false)?;
        // Phala uses env_keys when committing the compose. Preserve the
        // signed allowlist order so provisioning and boot hash the same file.
        body["env_keys"] = inv["request"]["compose_file"]["allowed_envs"].clone();
        confirm(
            "Install this signed app-specific release? Drains new work; provider keys disabled until fresh admission/activation.",
        )?;
        self.drain(&c)?;
        let mut state = d.clone();
        state.as_object_mut().unwrap().remove("commitRejected");
        state["phase"] = json!("update_provision_intent");
        state["pendingInvitation"] = envelope.clone();
        state["operationAt"] = json!(now());
        self.state.write("deployment", &state)?;
        let path = Cloud::app_path(s(&d["appId"])?)?;
        // Phala otherwise retains the old allowed_envs even when the signed
        // compose changes it, yielding a different hash (e.g. adding Vivix).
        // This is a request option, NOT part of the signed compose/hash.
        let mut provision = inv["request"]["compose_file"].clone();
        provision["update_env_vars"] = json!(true);
        let result = cloud.mutate(
            &format!("{path}/compose_file/provision"),
            "POST",
            &provision,
            false,
        )?;
        // Store only bounded public diagnostics, never raw provider responses.
        state["updateProvisionResponse"] = json!({
            "expectedComposeHash":inv["composeHash"],
            "returnedComposeHash":result["compose_hash"].as_str()
                .filter(|v| v.len()==64 && v.bytes().all(|b| b.is_ascii_hexdigit())),
            "updateEnvVars":true
        });
        self.state.write("deployment", &state)?;
        need(
            result["compose_hash"] == inv["composeHash"],
            "update_compose_mismatch",
        )?;
        state["phase"] = json!("update_commit_intent");
        self.state.write("deployment", &state)?;
        body["compose_hash"] = inv["composeHash"].clone();
        body["update_env_vars"] = json!(true);
        if let Err(e) = cloud.mutate(&format!("{path}/compose_file"), "PATCH", &body, true) {
            // A definitive rejection proves nothing was applied. Record it so
            // reconcile can restore the unchanged worker instead of waiting
            // forever for an update that will never be observed.
            if definitive_rejection(e.0) {
                state["commitRejected"] =
                    json!({"code":crate::diagnostics::safe_code(e.0),"at":now()});
                self.state.write("deployment", &state)?;
            }
            return Err(e);
        }
        state["phase"] = json!("updating");
        self.state.write("deployment", &state)?;
        Ok(
            json!({"phase":"updating","next":"Reconcile completed update, request new exact-policy admission, then activate."}),
        )
    }
    fn reconcile_preparation(&self, c: &Context) -> Result<Value> {
        // A durable commit_intent is written BEFORE POST /cvms. A preparation
        // alone cannot contain a CLI-issued create. Never extend this recovery
        // to commit_intent, replacements, or unrelated interrupted operations.
        let update = self.state.read("worker-update", true)?;
        need(
            c.invitation["publicOnboarding"] == true
                && c.deployment["replacesAppId"].is_null()
                && (update.is_null() || update["stage"] == "complete"),
            "preparation_recovery_conflict",
        )?;
        let status = self.api(c, "status", json!({}))?;
        need(
            status["appId"] == "0000000000000000000000000000000000000000"
                && status["activeJobs"] == 0
                && status["online"] == false
                && status["attested"] == false
                && matches("[0-9a-f]{64}", &status["composeHash"]),
            "preparation_recovery_conflict",
        )?;
        let catalog = self.cloud(c)?.catalog("/cvms/paginated")?;
        let items = catalog["items"]
            .as_array()
            .ok_or(Error("invalid_cloud_response"))?;
        // A signed release can change while a first deployment is still in
        // preparation. With an empty workspace there is no CVM to adopt.
        // Reconnect will verify the fresh deployment before it can be used.
        if status["composeHash"] != c.invitation["composeHash"] {
            need(
                items.is_empty() && status["draining"] == true,
                "preparation_recovery_conflict",
            )?;
        }
        for item in items {
            need(
                item["name"].is_string() && item["app_id"].is_string(),
                "invalid_cloud_response",
            )?;
            need(
                item["name"] != c.invitation["request"]["name"]
                    && (c.deployment["provisionResponse"]["app_id"].is_null()
                        || item["app_id"] != c.deployment["provisionResponse"]["app_id"]),
                "preparation_recovery_conflict",
            )?;
        }
        self.archive_deployment(&c.deployment, &c.invitation["minerId"])?;
        Ok(
            json!({"phase":"not_deployed","resolved":true,"cloudChanged":false,"next":"Uncommitted preparation archived. No VM was created, retried or deleted. Saved keys and hotkey profile are unchanged. You can now save API keys, then run everycli reconnect to refresh the signed deployment before deploying."}),
        )
    }
    pub(crate) fn archive_deployment(&self, deployment: &Value, miner_id: &Value) -> Result<()> {
        let old = self.state.read("deployment-recovery", true)?;
        let mut history = if old.is_null() {
            vec![]
        } else {
            old.as_array()
                .ok_or(Error("invalid_recovery_archive"))?
                .clone()
        };
        // Idempotent if interrupted after the archive write but before clearing.
        if !history
            .iter()
            .any(|v| v["deployment"] == *deployment && v["minerId"] == *miner_id)
        {
            history.push(json!({"at":now(),"minerId":*miner_id,"deployment":*deployment}));
        }
        let archive = json!(history);
        need(archive.to_string().len() < 180_000, "recovery_archive_full")?;
        self.state.write("deployment-recovery", &archive)?;
        self.state.write("deployment", &json!({}))?;
        Ok(())
    }
    /// Evidence that an env PATCH carrying provider keys reached the worker:
    /// a ready, exact-policy session attested after the request, and the worker
    /// advertising a model backed by a key this profile released. Disabled
    /// placeholder keys never make a provider's models available.
    fn activation_observed(&self, c: &Context) -> bool {
        let Ok(status) = self.api(c, "status", json!({})) else {
            return false;
        };
        let after = c.deployment["operationAt"].as_i64().unwrap_or(i64::MAX);
        let released: Vec<String> = invitation::invited_keys(&c.invitation)
            .into_iter()
            .filter(|k| configured(&c.credentials[k]))
            .collect();
        self.ensure_ready(c, &status).is_ok()
            && status["attestation"]["at"]
                .as_i64()
                .is_some_and(|at| at > after)
            && status["modelCatalog"].as_array().is_some_and(|rows| {
                rows.iter().any(|row| {
                    row["workerAvailable"] == true
                        && PROVIDERS
                            .iter()
                            .any(|(p, k)| row["provider"] == *p && released.iter().any(|r| r == k))
                })
            })
    }
    /// The last known-good phase for a worker whose pending operation did not
    /// take effect. Coordinator draining was confirmed before every intent.
    fn rollback_phase(d: &Value, cloud_status: &str) -> &'static str {
        if ["stopped", "exited"].contains(&cloud_status) {
            "stopped"
        } else if d["providerConfigured"] == true {
            "drained"
        } else {
            "awaiting_attestation"
        }
    }
    fn phase_next(phase: &str) -> &'static str {
        match phase {
            "drained" => {
                "Provider keys remain active and work remains paused. Run everycli resume when you are ready to accept provider-billed work."
            }
            "stopped" => {
                "The VM is stopped. Run everycli start --max-hourly-usd N when you want it back; fresh attestation is required before work resumes."
            }
            _ => {
                "Provider keys are not active on this worker. Once everycli status shows accepted attestation, run everycli activate, then everycli resume."
            }
        }
    }
    /// Settle an interrupted key activation from observed state. The env PATCH
    /// is never replayed here: either the worker proves it received the keys,
    /// or the profile returns to its last known-good phase so activation can be
    /// requested again deliberately.
    fn reconcile_activation(&self, c: &Context, info: &Value) -> Result<Value> {
        let status = s(&info["status"])?;
        let mut d = c.deployment.clone();
        let enrollment = self.state.read("updater-enrollment", true)?;
        let enrolling =
            ["installing", "cloud_pending"].contains(&enrollment["stage"].as_str().unwrap_or(""));
        if status == "running"
            && info["compose_hash"] == c.invitation["composeHash"]
            && self.activation_observed(c)
            && (!enrolling || self.updater_enrollment_observed(c, &enrollment))
        {
            d["phase"] = json!("awaiting_readmission");
            d["providerConfigured"] = json!(true);
            d["activationReconciledAt"] = json!(now());
            self.state.write("deployment", &d)?;
            if enrolling {
                self.finish_updater_enrollment_record()?;
                return Ok(
                    json!({"phase":"awaiting_readmission","resolved":true,"activation":"confirmed","cloudStatus":status,
                    "next":"Updater enrollment activation is confirmed. Check everycli worker-auto-update; the in-VM updater restores the original accepting/paused state after fresh attestation. No cloud request was repeated."}),
                );
            }
            return Ok(
                json!({"phase":"awaiting_readmission","resolved":true,"activation":"confirmed","cloudStatus":status,
                "next":"Key activation confirmed: the running worker attested after the request and reports provider-backed models. Run everycli resume when you are ready to accept provider-billed work. No cloud request was repeated."}),
            );
        }
        if enrolling {
            return Ok(
                json!({"phase":"activate_intent","resolved":false,"activation":"unconfirmed","cloudStatus":status,
                "next":"Updater enrollment activation is still uncertain. Wait for fresh attestation and run everycli reconcile again. No restart or key activation was repeated."}),
            );
        }
        let refresh = d["providerConfigured"] == true;
        let phase = Self::rollback_phase(&d, status);
        d["phase"] = json!(phase);
        d["activationUnconfirmedAt"] = json!(now());
        self.state.write("deployment", &d)?;
        let again = if phase == "stopped" {
            "Start the VM first with everycli start --max-hourly-usd N."
        } else if refresh {
            "To send the saved keys again, run everycli apply-api-keys once everycli status shows accepted attestation; or run everycli resume to keep the keys already on the worker."
        } else {
            "Once everycli status shows accepted attestation, run everycli activate to release the keys to this same VM again."
        };
        Ok(
            json!({"phase":phase,"resolved":true,"activation":"rolled_back","cloudStatus":status,
            "next":format!("The interrupted key activation could not be confirmed (no fresh attestation with provider-backed models). Local state was restored to {phase}; nothing in the cloud was changed or repeated. {again}")}),
        )
    }
    /// Restore the local record of an update that did not reach the VM. The
    /// caller has verified (via target) that the cloud still runs the current
    /// signed release. A possibly-sent commit stays recognizable if it lands.
    pub(crate) fn restore_unchanged_worker(
        &self,
        c: &Context,
        cloud_status: &str,
        commit_uncertain: bool,
    ) -> Result<Value> {
        let mut d = c.deployment.clone();
        let o = d.as_object_mut().unwrap();
        let pending = o.remove("pendingInvitation");
        let rejected = o.remove("commitRejected");
        if commit_uncertain && let Some(pending) = pending {
            o.insert("abandonedInvitation".into(), pending);
        }
        if let Some(rejected) = &rejected {
            o.insert("updateRejected".into(), rejected.clone());
        }
        let phase = Self::rollback_phase(&d, cloud_status);
        d["phase"] = json!(phase);
        d["updateRolledBackAt"] = json!(now());
        self.state.write("deployment", &d)?;
        let what = if rejected.is_some() {
            "Phala rejected the worker update, so it was never applied."
        } else {
            "The worker update was cancelled; the VM still runs the previous signed release."
        };
        Ok(
            json!({"phase":phase,"resolved":true,"update":"rolled_back","cloudStatus":cloud_status,
            "rejectedCode":rejected.as_ref().map(|r| r["code"].clone()),
            "next":format!("{what} Local state was restored to {phase}; no cloud request was repeated. {}", Self::phase_next(phase))}),
        )
    }
    fn reconcile_stopped_start(&self, c: &Context, info: &Value) -> Result<Value> {
        let cloud = self.cloud(c)?;
        let path = Cloud::app_path(s(&c.deployment["appId"])?)?;
        let operation = cloud.get(&format!("{path}/operation-status"))?;
        let pending = |detail: &str| {
            json!({"phase":c.deployment["phase"],"cloudStatus":info["status"],"resolved":false,
                "cloudOperation":detail,"cloudChanged":false,
                "diagnostic":crate::diagnostics::value("start_pending_reconciliation"),
                "next":"The earlier start has not been conclusively resolved. Check the existing VM's Phala Operations. No start request was repeated. Once cloud reports running, reconcile again."})
        };
        if info["in_progress"] == true
            || operation["status"] != "idle"
            || operation.get("operation") != Some(&Value::Null)
        {
            return Ok(pending("pending_or_unknown"));
        }
        let history = cloud.get(&format!("{path}/operations?limit=50"))?;
        let Some(rows) = history["items"].as_array().filter(|r| r.len() <= 50) else {
            return Ok(pending("history_unverified"));
        };
        let Some(after) = c.deployment["operationAt"].as_i64().filter(|v| *v > 0) else {
            return Ok(pending("intent_timestamp_unavailable"));
        };
        let at = now();
        let mut latest = None;
        for row in rows {
            let Some(started) = crate::cloud::operation_time(&row["started_at"]) else {
                return Ok(pending("history_unverified"));
            };
            if started >= after && latest.is_none_or(|(last, _)| started >= last) {
                latest = Some((started, row));
            }
        }
        let Some((started, row)) = latest else {
            return Ok(pending("no_matching_terminal_operation"));
        };
        let complete = crate::cloud::operation_time(&row["completed_at"]);
        if !["power_on", "start"].contains(&row["operation_type"].as_str().unwrap_or(""))
            || row["target_state"] != "running"
            || row["status"] != "failed"
            || !complete.is_some_and(|t| t >= started && t <= at)
        {
            return Ok(pending("no_matching_failed_start"));
        }
        // Idle + stopped + the latest terminal failed start after our intent
        // is conclusive. A stopped status or elapsed time alone is not.
        let mut state = c.deployment.clone();
        state["phase"] = json!("stopped");
        state["startFailure"] =
            json!({"code":"cloud_start_failed","at":at,"startedAt":started,"completedAt":complete});
        self.state.write("deployment", &state)?;
        Ok(
            json!({"phase":"stopped","cloudStatus":info["status"],"resolved":true,
            "cloudChanged":false,"diagnostic":crate::diagnostics::value("cloud_start_failed"),
            "next":"Phala confirmed the earlier start failed. Local state now matches the stopped VM; no cloud mutation was repeated. Review its Phala Operations before starting again."}),
        )
    }

    pub fn reconcile(&self) -> Result<Value> {
        let _lock = self.state.lock()?;
        self.reconcile_locked()
    }
    pub(crate) fn reconcile_locked(&self) -> Result<Value> {
        if self.state.read("deployment", true)?["phase"] != "activate_intent"
            && let Some(recovered) = self.recover_updater_enrollment_locked()?
        {
            return Ok(recovered);
        }
        let mut c = self.load(false)?;
        if c.deployment["phase"] == "provision_intent" && c.deployment["appId"].is_null() {
            return self.reconcile_preparation(&c);
        }
        if c.deployment.as_object().is_some_and(|d| d.is_empty()) {
            return Ok(
                json!({"phase":"not_deployed","resolved":true,"next":"No pending deployment. Saved API keys and hotkey profile are unchanged."}),
            );
        }
        need(
            c.deployment["appId"].is_string(),
            "manual_reconciliation_required",
        )?;
        let info = match self.target(&c, true) {
            Err(e) if e.0 == "unapproved_running_compose" => {
                self.reconcile_environment_order(&mut c)?
            }
            other => other?,
        };
        let phase = s(&c.deployment["phase"])?;
        let status = s(&info["status"])?;
        if ["start_intent", "starting"].contains(&phase) && ["stopped", "exited"].contains(&status)
        {
            return self.reconcile_stopped_start(&c, &info);
        }
        if phase == "activate_intent" {
            return self.reconcile_activation(&c, &info);
        }
        if ["update_commit_intent", "updating"].contains(&phase)
            && c.deployment["commitRejected"].is_object()
            && info["compose_hash"] == c.invitation["composeHash"]
        {
            // Phala definitively refused the PATCH and still runs the old
            // signed release: restore it instead of waiting for the update.
            return self.restore_unchanged_worker(&c, status, false);
        }
        if !phase.ends_with("_intent")
            && phase != "updating"
            && status == "running"
            && !c.deployment["abandonedInvitation"].is_null()
            && info["compose_hash"] != c.invitation["composeHash"]
        {
            // target() already proved the running compose is this signed,
            // aborted release. Track what actually runs; keys need re-release.
            let mut d = c.deployment.clone();
            let mut config = c.config.clone();
            config["invitation"] = d["abandonedInvitation"].clone();
            self.state.write("config", &config)?;
            d.as_object_mut().unwrap().remove("abandonedInvitation");
            d["providerConfigured"] = json!(false);
            d["phase"] = json!("awaiting_attestation");
            self.state.write("deployment", &d)?;
            return Ok(
                json!({"phase":"awaiting_attestation","resolved":true,"cloudStatus":status,"lateUpdateAdopted":true,
                "next":"A previously aborted worker update was applied by Phala after all. This profile now tracks the release that is actually running. Wait for accepted attestation, then run everycli activate and everycli resume. No cloud request was repeated."}),
            );
        }
        if phase == "update_provision_intent" {
            // The provision endpoint validates/caches a candidate only. The
            // separate PATCH that restarts the VM is preceded by a durable
            // update_commit_intent write. Thus this phase cannot contain a
            // CLI-issued commit, even after a lost provision response in 0.3.7.
            // Never infer that a commit is safe from elapsed time or retry it.
            let inv = self.validate(&c.deployment["pendingInvitation"], true)?;
            need(
                inv["appId"] == c.deployment["appId"]
                    && inv["previousComposeHash"] == c.invitation["composeHash"]
                    && inv["request"]["name"] == c.invitation["request"]["name"]
                    && [
                        "minerId",
                        "hotkey",
                        "tokenHash",
                        "authMode",
                        "keyVersion",
                        "osImageHash",
                    ]
                    .iter()
                    .all(|k| inv[k] == c.invitation[k])
                    && status == "running"
                    && info["compose_hash"] == c.invitation["composeHash"],
                "update_provision_state_changed",
            )?;
            let mut d = c.deployment.clone();
            d["phase"] = json!(if d["providerConfigured"] == true {
                "drained"
            } else {
                "awaiting_attestation"
            });
            d["provisionReconciledAt"] = json!(now());
            d.as_object_mut().unwrap().remove("pendingInvitation");
            self.state.write("deployment", &d)?;
            return Ok(
                json!({"phase":d["phase"],"resolved":true,"cloudStatus":status,
                "next":"The existing worker is unchanged; preparation was not committed. Run everycli worker-update to continue, or everycli stop to shut down. No cloud mutation or resume was performed."}),
            );
        }
        if status == "running"
            && ["commit_intent", "provisioned", "awaiting_attestation"].contains(&phase)
        {
            self.bind_public_app(&c, &c.deployment)?;
        }
        let mut d = c.deployment.clone();
        let next = if [
            "stop_intent",
            "stopping",
            "stopped",
            "running",
            "drained",
            "awaiting_attestation",
            "awaiting_readmission",
        ]
        .contains(&phase)
            && ["stopped", "exited"].contains(&status)
        {
            Some("stopped")
        } else if ["commit_intent", "provisioned"].contains(&phase) && status == "running" {
            Some("awaiting_attestation")
        } else if ["start_intent", "starting"].contains(&phase) && status == "running" {
            Some(if d["providerConfigured"] == true {
                "awaiting_readmission"
            } else {
                "awaiting_attestation"
            })
        } else if ["update_commit_intent", "updating"].contains(&phase)
            && !d["pendingInvitation"].is_null()
            && status == "running"
        {
            let inv = self.validate(&d["pendingInvitation"], true)?;
            need(
                info["compose_hash"] == inv["composeHash"],
                "update_not_observed",
            )?;
            let mut config = c.config;
            config["invitation"] = d["pendingInvitation"].clone();
            self.state.write("config", &config)?;
            for key in ["pendingInvitation", "commitRejected", "abandonedInvitation"] {
                d.as_object_mut().unwrap().remove(key);
            }
            d["providerConfigured"] = json!(false);
            Some("awaiting_attestation")
        } else {
            None
        };
        if let Some(phase) = next {
            d["phase"] = json!(phase);
            self.state.write("deployment", &d)?;
            return Ok(
                json!({"phase":phase,"next":"Fresh TEE admission required before resume; stopped storage may still be billed."}),
            );
        };
        Ok(
            json!({"phase":phase,"cloudStatus":status,"resolved":false,"next":"No conclusive state change. Do not retry uncertain cloud mutations; ask the operator to reconcile."}),
        )
    }
}

/// Whether Phala still lists the signed production OS image (exact hash, no
/// dev or GPU variant). Availability is checked, never substituted.
pub(crate) fn os_listed(images: &Value, inv: &Value) -> bool {
    images["items"].as_array().is_some_and(|items| {
        items.iter().any(|v| {
            v["name"] == inv["request"]["image"]
                && v["is_dev"] == false
                && v["requires_gpu"] == false
                && v["os_image_hash"] == inv["osImageHash"]
        })
    })
}

pub(crate) fn workload_os_matches(info: &Value, invitation: &Value) -> Option<bool> {
    // Some older API responses omit the hash. Report that as unknown and
    // leave the existing TEE admission checks in charge for those responses.
    info.pointer("/os/os_image_hash")
        .filter(|value| !value.is_null())
        .or_else(|| info.get("os_image_hash"))
        .filter(|value| !value.is_null())
        .map(|value| value == &invitation["osImageHash"])
}
