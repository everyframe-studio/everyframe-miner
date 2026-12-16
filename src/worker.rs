use crate::{
    Error, Result, models, n, need,
    network::{Http, Request},
    protocol::{self, Keys},
    providers::Provider,
    s,
};
use serde_json::{Value, json};
use std::{
    io::Read,
    os::unix::fs::FileTypeExt,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
mod worker_pool;

pub trait Runtime {
    fn post(&self, path: &str, body: &Value) -> Result<Value>;
    fn quote(&self, data: &[u8]) -> Result<Value>;
    fn balances_enabled(&self) -> bool {
        false
    }
    fn balance_session(&self, _session: &Value, _keys: &Keys) {}
    fn keepalive(
        &self,
        _session: &Value,
        _keys: &Keys,
        _coordinator_key: &str,
        _deadline: i64,
    ) -> Result<crate::worker_heartbeat::Guard> {
        Ok(crate::worker_heartbeat::Guard::default())
    }
    fn now(&self) -> i64 {
        crate::now()
    }
    fn sleep(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms))
    }
}
pub struct Worker<R, P> {
    pub miner_id: String,
    pub coordinator_key: String,
    pub chain: Value,
    pub keys: Keys,
    pub session: Value,
    pub runtime: R,
    pub provider: P,
    /// Providers whose account refused a job for billing or credentials, and
    /// until when (ms) this worker stops offering their models. Without it a
    /// worker with an empty balance takes, and loses, one job after another.
    pub provider_pause: std::collections::HashMap<String, i64>,
}
/// Upload time for the finished output: three minutes, plus a second per
/// 250 KB above that (assumes at least 2 Mbit/s up), capped at ten minutes (fifteen for larger Pika uploads).
/// A fixed 180 s timed out on long 1080p clips after the provider was paid.
pub fn complete_timeout_secs(encoded_bytes: usize) -> u64 {
    let cap = if encoded_bytes > 64 * 1024 * 1024 * 4 / 3 + 20000 {
        900
    } else {
        600
    };
    (120 + encoded_bytes as u64 / 250_000).clamp(180, cap)
}
/// How long a billing or credential refusal keeps a provider's models off the claim.
pub const PROVIDER_PAUSE_MS: i64 = 15 * 60 * 1000;
/// Refusals that mean the account itself can't pay or authenticate right now.
pub fn pauses_provider(category: &str) -> bool {
    matches!(
        category,
        "provider_billing_required"
            | "provider_auth_rejected"
            | "provider_key_required"
            | crate::bfl::POLLING_REJECTED
            | crate::bfl::DELIVERY_REJECTED
    )
}
/// The coordinator refused the uploaded output itself (validation). The same
/// bytes will be refused again, so retrying only burns the job's deadline.
pub fn output_refused(code: &str) -> bool {
    matches!(code, "http_400" | "http_413" | "http_422")
}
fn extended_generation(model: &str) -> bool {
    crate::providers::pixverse_v7::supports_extended(model)
        || matches!(
            model,
            "direct/replicate/happywan" | "direct/replicate/happywan-prime"
        )
        || model.starts_with("studio/wavespeed/alibaba/happywan/")
        || model.starts_with("studio/wavespeed/alibaba/happywan-prime/")
        || matches!(
            model,
            "studio/native/kie/happywan/video" | "studio/native/kie/happywan/video-prime"
        )
        || model.starts_with("studio/native/runway/happywan-")
        || model.starts_with("studio/native/runway/happywan_prime-")
        || model.starts_with("studio/native/fal/alibaba/happy-wan/")
        || model.starts_with("studio/native/pika/alibaba/happywan/")
        || model == "studio/openrouter/alibaba/happywan"
}

fn delivery_retry_ms(error: &Error, remaining_ms: i64) -> u64 {
    let ms = match error.1 {
        Some(crate::ErrorContext::RetryAfter(sec)) => sec.saturating_mul(1000),
        _ if error.0 == "http_429" => 5000,
        _ => 1000,
    };
    ms.max(1000).min(remaining_ms.max(0) as u64)
}

impl<R: Runtime, P: Provider> Worker<R, P> {
    pub fn enroll(&mut self) -> Result<()> {
        let challenge = protocol::verified(
            &self.runtime.post("/v1/challenge", &json!({}))?,
            &self.coordinator_key,
        )?;
        if self.chain["network"] == "finney" || challenge.get("chain").is_some() {
            need(challenge["chain"] == self.chain, "challenge_chain_mismatch")?
        };
        need(
            challenge["minerId"] == self.miner_id && n(&challenge["expires"])? > self.runtime.now(),
            "invalid_coordinator_challenge",
        )?;
        let mut binding = json!({"protocol":1,"minerId":self.miner_id,"challengeId":challenge["id"],"nonce":challenge["nonce"],"signingKey":self.keys.signing_key(),"encryptionKey":self.keys.encryption_key()});
        if self.chain["network"] == "finney" {
            binding["chain"] = self.chain.clone()
        };
        let long_jobs = challenge["happyWanLongJobs"] == 1
            && self
                .provider
                .models()
                .iter()
                .any(|id| extended_generation(id));
        if long_jobs {
            binding["happyWanLongJobs"] = json!(1);
        }
        let evidence = self.runtime.quote(&protocol::report_data(&binding)?)?;
        let mut request = json!({"challengeId":challenge["id"],"signingKey":binding["signingKey"],"encryptionKey":binding["encryptionKey"],"evidence":evidence});
        if long_jobs {
            request["happyWanLongJobs"] = json!(1);
        }
        let session = protocol::verified(
            &self.runtime.post("/v1/attest", &request)?,
            &self.coordinator_key,
        )?;
        need(
            session["challengeId"] == challenge["id"]
                && session["signingKey"] == self.keys.signing_key()
                && n(&session["expires"])? > self.runtime.now(),
            "invalid_session",
        )?;
        self.session = session;
        Ok(())
    }
    pub fn call(&self, action: &str, payload: Value) -> Result<(Value, String)> {
        self.call_with_nonce(action, payload, protocol::id())
    }
    fn call_with_nonce(
        &self,
        action: &str,
        payload: Value,
        nonce: String,
    ) -> Result<(Value, String)> {
        let envelope = protocol::signed(
            &json!({"sessionId":self.session["sessionId"],"nonce":nonce,"time":self.runtime.now(),"action":action,"payload":payload}),
            &self.keys.signing,
        )?;
        let response = protocol::verified(
            &self.runtime.post("/v1/action", &envelope)?,
            &self.coordinator_key,
        )?;
        need(
            response["sessionId"] == self.session["sessionId"] && response["requestNonce"] == nonce,
            "response_replayed",
        )?;
        Ok((response["result"].clone(), nonce))
    }
    pub fn claim(&mut self) -> Result<Value> {
        self.claim_slots(None)
    }
    fn needs_enrollment(&self) -> Result<bool> {
        let budget = self.session["maxJobMs"]
            .as_i64()
            .unwrap_or(1_200_000)
            .clamp(
                models::COORDINATOR_MAX_JOB_MS,
                crate::worker_heartbeat::MAX_GENERATION.as_millis() as i64,
            );
        Ok(self.session.is_null()
            || n(&self.session["expires"])? < self.runtime.now() + budget + 20000)
    }
    fn claim_slots(&mut self, slots: Option<&[usize]>) -> Result<Value> {
        // The dispatcher refreshes the advertised capabilities before claiming.
        let mut availability = self.provider.refresh_availability(self.runtime.now());
        // A renewed session would revoke receipts from occupied slots. While
        // they finish, keep collecting offers whose deadlines fit this session.
        if self.needs_enrollment()? && slots.is_none_or(|free| free.len() == worker_pool::LIMIT) {
            self.enroll()?
        };
        if self.session["modelCatalogPolicy"] == 1
            && slots.is_none_or(|free| free.len() == worker_pool::LIMIT)
        {
            match crate::worker_catalog::refresh(self) {
                Ok(true) => {
                    self.provider.catalog_updated();
                    availability = self.provider.refresh_availability(self.runtime.now());
                }
                Err(error) => eprintln!(
                    "{}",
                    json!({"event":"worker_catalog_refresh_failed","reason":error.0})
                ),
                _ => {}
            }
        }
        let catalog_negotiated = self.session["modelCatalogPolicy"] == 1;
        // A coordinator rollback cannot understand cached extension IDs. Keep
        // their definitions for recovery, but advertise only the baseline there.
        if !catalog_negotiated
            && let Some(rows) = availability.as_mut().and_then(Value::as_array_mut)
        {
            rows.retain(|row| {
                row["model"].as_str().is_some_and(|id| {
                    models::MODELS.get(id).is_some() || models::STUDIO_MODELS.get(id).is_some()
                })
            });
        }
        let now = self.runtime.now();
        self.provider_pause.retain(|_, until| *until > now);
        let models: Vec<String> = self
            .provider
            .models()
            .into_iter()
            .filter(|id| {
                if !catalog_negotiated
                    && models::MODELS.get(id).is_none()
                    && models::STUDIO_MODELS.get(id).is_none()
                {
                    return false;
                }
                let provider = models::info(id)
                    .ok()
                    .and_then(|m| m["provider"].as_str())
                    .unwrap_or("");
                !self.provider_pause.contains_key(provider)
            })
            .collect();
        let mut capabilities = json!({"models":models,"durationPolicy":1});
        let limit = worker_pool::session_slots(&self.session);
        if let Some(slots) = slots
            && limit > 1
        {
            let free: Vec<_> = slots
                .iter()
                .copied()
                .filter(|slot| *slot <= limit)
                .collect();
            if free.is_empty() {
                return Ok(Value::Null);
            }
            capabilities["freeSlots"] = json!(free);
            if limit == worker_pool::LIMIT {
                capabilities["workerSlots"] = json!(limit);
            }
        }
        if let Some(rows) = availability {
            capabilities["modelAvailability"] = rows;
        }
        if self.session["providerBudgetPolicy"] == 1
            && let Some(proof) = self.provider.provider_budget()
        {
            capabilities["providerBudget"] = proof;
        }
        if self.runtime.balances_enabled() {
            capabilities["balancePolicy"] = json!(1);
        }
        if self.session["diagnosticRequests"] == 1 {
            capabilities["diagnosticPolicy"] = json!(1);
        }
        let (result, nonce) = self.call("claim", capabilities)?;
        if let Some(policy) = result.get("mediaPolicy") {
            self.provider
                .set_media_policy(policy, &self.chain, self.runtime.now())?;
        }
        if self.session["diagnosticRequests"] == 1
            && result["work"].is_null()
            && let Some(requests) = result["diagnosticRequests"].as_array()
            && requests.len() <= 2
            && requests
                .iter()
                .all(|r| crate::worker_trace::validate_request(r, self.runtime.now()).is_ok())
        {
            for request in requests {
                if let Ok(report) = crate::worker_trace::answer(request, self.runtime.now()) {
                    // Failure only retries this signed report on a later claim.
                    // It never replays the original provider submission.
                    let _ = self.call("diagnostic_report", report);
                }
            }
        }
        // Signed with the reply; it can only stop this worker offering models.
        if let Some(retired) = result.get("retiredModels") {
            self.provider.set_retirements(retired);
        }
        if self.runtime.balances_enabled() {
            self.runtime.balance_session(&self.session, &self.keys);
        }
        if result["work"].is_null() {
            return Ok(Value::Null);
        };
        let work = protocol::unseal(
            &result["work"],
            &self.keys.encryption,
            &format!("{}:{nonce}", s(&self.session["sessionId"])?),
        )?;
        models::check(&work["spec"])?;
        need(
            work["minerId"] == self.miner_id
                && protocol::digest(&work["spec"])? == work["inputHash"]
                && n(&work["deadline"])? > self.runtime.now(),
            "invalid_work",
        )?;
        Ok(work)
    }
    pub fn step(&mut self) -> Result<Value> {
        let work = self.claim()?;
        self.execute_work(work, None)
    }
    fn execute_work(
        &mut self,
        work: Value,
        delivery: Option<&std::sync::Mutex<()>>,
    ) -> Result<Value> {
        if work.is_null() {
            return Ok(json!({"state":"idle"}));
        };
        crate::destination_diagnostics::clear();
        let _diagnostic_job = crate::execution_diagnostics::begin(
            &work["spec"],
            self.session["executionDiagnostics"] == 1,
        );
        let attempt = &work["attemptId"];
        if work["state"] == "starting" {
            self.call("unknown", json!({"attemptId":attempt}))?;
            return Ok(json!({"state":"unknown"}));
        };
        if work["state"] == "unknown" {
            return Ok(json!({"state":"unknown"}));
        };
        let mut reference = work["providerRef"].clone();
        let mut grant = work["grantNonce"].clone();
        let mut deadline = n(&work["deadline"])?;
        let delivery_policy = self.session["outputDeliveryPolicy"] == 1;
        let poll_completion = self.session["completionStatusPolicy"] == 1;
        let heartbeat_until = if delivery_policy {
            deadline.saturating_add(18 * 60_000).min(
                self.runtime
                    .now()
                    .saturating_add(crate::worker_heartbeat::MAX_LIFETIME.as_millis() as i64),
            )
        } else {
            deadline
        };
        let mut delivery_started = false;
        if deadline.saturating_sub(self.runtime.now()) > 1_800_000 {
            need(
                work["spec"]["model"]
                    .as_str()
                    .is_some_and(extended_generation)
                    && self.session["maxJobMs"]
                        == crate::worker_heartbeat::MAX_GENERATION.as_millis() as i64
                    && deadline.saturating_sub(self.runtime.now())
                        <= crate::worker_heartbeat::MAX_GENERATION.as_millis() as i64
                    && deadline <= n(&self.session["expires"])?,
                "invalid_long_job",
            )?;
        }

        // The real runtime heartbeats on a separate bounded thread through
        // submit, result download and completion, not only between provider polls.
        let keepalive = self.runtime.keepalive(
            &self.session,
            &self.keys,
            &self.coordinator_key,
            heartbeat_until,
        )?;
        let mut progress = crate::worker_progress::Reporter::new(&work, &keepalive);
        let mut retries = 0_u64;
        let mut refreshed_after_rejection = false;
        if work["state"] == "offered" {
            let (start, _) = self.call("start", json!({"attemptId":attempt}))?;
            if start["permitted"] != true {
                return Ok(json!({"state":"reconcile"}));
            };
            need(
                start["attemptId"] == *attempt && start["inputHash"] == work["inputHash"],
                "invalid_start_grant",
            )?;
            grant = start["grantNonce"].clone();
            progress.emit("submitting", json!({}), self.runtime.now());
            crate::execution_diagnostics::phase("submission");
            let submission = if self.runtime.now() >= deadline {
                Err(Error("submission_deadline_elapsed"))
            } else {
                self.provider.submit_before(&work["spec"], deadline)
            };
            reference = match submission {
                Ok(r) => json!(r),
                Err(error) => {
                    let rejected = crate::submission::rejected(error.0);
                    let reason = rejected.unwrap_or_else(|| crate::submission::uncertain(error.0));
                    let reason =
                        budget_wire_reason(reason, self.session["providerBudgetPolicy"] == 1);
                    let action = if rejected.is_some() {
                        "submission_rejected"
                    } else {
                        "submission_uncertain"
                    };
                    // A refusal code only describes a confirmed rejection.
                    let refusal = rejected.and(error.refusal());
                    let mut provider_error = error.provider_error().cloned();
                    let diagnostic = (self.session["workerDiagnostics"] == 1).then(|| {
                        crate::worker_diagnostic::report_with_destination(
                            "submission",
                            error.0,
                            &work["spec"],
                            None,
                            self.session["destinationDiagnostics"] == 1,
                        )
                    });
                    crate::worker_trace::record(
                        &work,
                        &json!({"phase":action,"code":error.0,
                        "diagnostic":crate::worker_diagnostic::report_with_destination("submission",error.0,&work["spec"],None,self.session["destinationDiagnostics"] == 1)}),
                        self.runtime.now(),
                    );
                    // Only fixed codes and public job/attempt identifiers; no keys,
                    // prompts, upstream bodies or credential-bearing URLs.
                    eprintln!(
                        "{}",
                        json!({"event":action,"jobId":work["jobId"],"attemptId":attempt,"reason":reason,"refusal":refusal})
                    );
                    if error.0 != crate::provider_budget::EXHAUSTED {
                        self.pause_provider_for(&work["spec"], reason);
                    }
                    let mut with_refusal = refusal.is_some();
                    let mut with_provider_error = provider_error.is_some();
                    let mut with_diagnostic = diagnostic.is_some();
                    while self.runtime.now() < deadline {
                        let mut payload = json!({"attemptId":attempt,"reason":reason});
                        if with_refusal {
                            payload["refusal"] = json!(refusal);
                        }
                        if with_provider_error {
                            payload["providerError"] = provider_error.as_ref().unwrap().value();
                        }
                        if with_diagnostic {
                            payload["workerDiagnostic"] = diagnostic.as_ref().unwrap().clone();
                        }
                        let result = self.call(action, payload);
                        if result.is_ok() {
                            return Ok(
                                json!({"state":if rejected.is_some(){"rejected"}else{"unknown"},"reason":reason}),
                            );
                        }
                        // A coordinator without refusal support refuses the extra
                        // field: the category alone is still the right report.
                        if result.is_err_and(|e| e.0 == "http_400") {
                            if with_diagnostic {
                                with_diagnostic = false;
                            } else if with_provider_error {
                                with_provider_error = provider_error.as_mut().is_some_and(
                                    crate::provider_error::ProviderError::omit_http_status,
                                );
                            } else {
                                with_refusal = false;
                            }
                        }
                        self.runtime.sleep(1000);
                    }
                    return Ok(json!({"state":"reconcile","reason":reason}));
                }
            };
            let mut recorded = false;
            while self.runtime.now() < deadline {
                if self
                    .call(
                        "submitted",
                        json!({"attemptId":attempt,"grantNonce":grant,"providerRef":reference}),
                    )
                    .is_ok()
                {
                    recorded = true;
                    break;
                };
                self.runtime.sleep(1000)
            }
            if !recorded {
                return Ok(json!({"state":"reconcile"}));
            }
        }
        let mut heartbeat = self.runtime.now();
        let nanoapi = reference
            .as_str()
            .is_some_and(|r| r.starts_with("nanoapi_"));
        while self.runtime.now() < deadline {
            if !keepalive.active()
                && self.runtime.now() - heartbeat > 15000
                && self.call("heartbeat", json!({})).is_ok()
            {
                heartbeat = self.runtime.now()
            };
            crate::execution_diagnostics::phase("provider_poll");
            let status = match self.provider.poll(s(&reference)?, &work["spec"]) {
                Ok(v) => v,
                Err(e) => {
                    if crate::submission::transient_poll(e.0) {
                        retries += 1;
                        progress.emit(
                            "provider_poll_retry",
                            json!({"code":e.0,"retries":retries}),
                            self.runtime.now(),
                        );
                        self.runtime.sleep(if nanoapi { 15000 } else { 3000 });
                        continue;
                    }
                    return self.fail_generation(
                        &work,
                        e.0,
                        e.refusal(),
                        e.provider_error().cloned(),
                        "provider_poll",
                        reference.as_str(),
                    );
                }
            };
            let phase = match status.as_str() {
                "IN_QUEUE" => "provider_queued",
                "IN_PROGRESS" => "provider_processing",
                "COMPLETED" => "provider_completed",
                _ => "provider_waiting",
            };
            progress.emit(phase, json!({"status":status}), self.runtime.now());
            if status == "FAILED" {
                return self.fail_generation(
                    &work,
                    "provider_generation_failed",
                    None,
                    None,
                    "provider_poll",
                    reference.as_str(),
                );
            };
            if status != "COMPLETED" {
                self.runtime.sleep(if nanoapi { 15000 } else { 1000 });
                continue;
            };
            if delivery_policy && !delivery_started {
                // A nonce-bound reply pins one delivery window to the submitted
                // attempt, including the wait for this VM's media memory lock.
                for _ in 0..3 {
                    if self.runtime.now() >= deadline {
                        break;
                    }
                    match self.call(
                        "output_ready",
                        json!({"attemptId":attempt,"grantNonce":grant,"providerRef":reference}),
                    ) {
                        Ok((v, _)) => {
                            deadline = n(&v["deadline"])?;
                            delivery_started = true;
                            break;
                        }
                        Err(e) if matches!(e.0, "http_401" | "http_409") => {
                            return Ok(json!({"state":"reconcile"}));
                        }
                        Err(e) => self
                            .runtime
                            .sleep(delivery_retry_ms(&e, deadline - self.runtime.now())),
                    }
                }
            }
            // Metadata only: never repeat a billable submission. The nonce-bound signed
            // response lets jobs already running adopt a newly reviewed CDN.
            self.refresh_media_policy();
            // A single large delivery already holds raw media, base64, signed
            // JSON and transport buffers. Bound that peak per VM while other
            // slots continue submitting, polling and heartbeating.
            let _delivery = if let Some(lock) = delivery {
                loop {
                    if self.runtime.now() >= deadline {
                        return Ok(json!({"state":"deadline_exceeded"}));
                    }
                    match lock.try_lock() {
                        Ok(guard) => break Some(guard),
                        Err(std::sync::TryLockError::Poisoned(error)) => {
                            break Some(error.into_inner());
                        }
                        Err(std::sync::TryLockError::WouldBlock) => self.runtime.sleep(100),
                    }
                }
            } else {
                None
            };
            progress.emit("retrieving_output", json!({}), self.runtime.now());
            crate::execution_diagnostics::phase("output_retrieval");
            let mut output = self.provider.result(s(&reference)?, &work["spec"]);
            if !refreshed_after_rejection
                && matches!(&output, Err(e) if e.0 == "unapproved_destination")
                && let Some(destination) = crate::destination_diagnostics::current()
                && destination["rule"] == "host_not_allowed"
                && let Some(host) = destination["host"].as_str()
                && let Ok(model) = models::info(s(&work["spec"]["model"])?)
                && let Some(provider) = model["provider"].as_str()
                && self.runtime.now() < deadline
            {
                refreshed_after_rejection = true;
                if self.refresh_media_policy().is_some_and(|policy| {
                    policy["providers"][provider]
                        .as_array()
                        .is_some_and(|rules| {
                            rules
                                .iter()
                                .filter_map(Value::as_str)
                                .any(|rule| crate::network::matches_host_rule(host, rule))
                        })
                }) && self.runtime.now() < deadline
                {
                    retries += 1;
                    progress.emit(
                        "output_fetch_retry",
                        json!({"code":"media_policy_refreshed","retries":retries}),
                        self.runtime.now(),
                    );
                    output = self.provider.result(s(&reference)?, &work["spec"]);
                }
            }
            let output = match output {
                Ok(v) => v,
                Err(e) => {
                    if crate::submission::transient_poll(e.0) {
                        retries += 1;
                        progress.emit(
                            "output_fetch_retry",
                            json!({"code":e.0,"retries":retries}),
                            self.runtime.now(),
                        );
                        self.runtime.sleep(if nanoapi { 15000 } else { 3000 });
                        continue;
                    }
                    return self.fail_generation(
                        &work,
                        e.0,
                        e.refusal(),
                        e.provider_error().cloned(),
                        "output_retrieval",
                        reference.as_str(),
                    );
                }
            };
            crate::execution_diagnostics::phase("output_upload");
            let value = json!({"protocol":1,"sessionId":self.session["sessionId"],"minerId":self.miner_id,"jobId":work["jobId"],"attemptId":attempt,"inputHash":work["inputHash"],"grantNonce":grant,"providerRef":reference,"outputHash":protocol::sha(&output.media),"bytes":output.media.len(),"providerResponseHash":output.response_hash});
            crate::execution_diagnostics::output(&output.media, s(&value["outputHash"])?);
            let receipt = protocol::signed(&value, &self.keys.signing)?;
            let mut payload = json!({"receipt":receipt,"video":protocol::b64(&output.media)});
            if poll_completion {
                payload["statusPolling"] = json!(true);
            }
            let mut check_receipt = false;
            let mut upload_nonce = String::new();
            progress.emit(
                "uploading_output",
                json!({"bytes":output.media.len()}),
                self.runtime.now(),
            );
            let mut refused = 0;
            while self.runtime.now() < deadline {
                let completion = if check_receipt {
                    let mut status = json!({"attemptId":attempt,"outputHash":value["outputHash"]});
                    if self.session["cancelUploadPolicy"] == 1 {
                        status["uploadNonce"] = json!(upload_nonce);
                    }
                    self.call("completion_status", status)
                } else {
                    upload_nonce = protocol::id();
                    self.call_with_nonce("complete", payload.clone(), upload_nonce.clone())
                };
                let mut delay = 1000;
                if poll_completion {
                    match &completion {
                        Ok((out, _)) if out["ok"] == false && out["state"] == "received" => {
                            deadline = n(&out["deadline"])?;
                            check_receipt = true;
                            self.runtime.sleep(2000);
                            continue;
                        }
                        Ok((out, _)) if check_receipt && out["state"] == "upload_required" => {
                            check_receipt = false;
                            continue;
                        }
                        Err(e) if !output_refused(e.0) => {
                            check_receipt = true;
                            delay = delivery_retry_ms(e, deadline - self.runtime.now());
                        }
                        _ => {}
                    }
                } else if let Err(e) = &completion {
                    delay = delivery_retry_ms(e, deadline - self.runtime.now());
                }
                if let Err(e) = &completion {
                    retries += 1;
                    progress.emit(
                        "upload_retry",
                        json!({"code":e.0,"retries":retries,"bytes":output.media.len()}),
                        self.runtime.now(),
                    );
                }
                match completion {
                    Ok((out, _))
                        if out["outputHash"] == value["outputHash"]
                            && out["jobId"] == value["jobId"] =>
                    {
                        crate::worker_trace::record(
                            &work,
                            &json!({"phase":"output_accepted","bytes":output.media.len(),"diagnostic":crate::worker_diagnostic::report_with_destination("output_upload","output_accepted",&work["spec"],reference.as_str(),false)}),
                            self.runtime.now(),
                        );
                        return Ok(
                            json!({"state":"accepted","jobId":work["jobId"],"outputHash":value["outputHash"]}),
                        );
                    }
                    // Refused twice in a row: the output itself failed validation.
                    // Report it now so the job can move on, instead of resending
                    // the same bytes until the deadline.
                    Err(e) if output_refused(e.0) => {
                        refused += 1;
                        if refused >= 2 {
                            eprintln!(
                                "{}",
                                json!({"event":"output_refused","jobId":work["jobId"],"attemptId":attempt,"reason":e.0})
                            );
                            return self.fail_generation(
                                &work,
                                "output_refused_by_coordinator",
                                None,
                                None,
                                "output_upload",
                                reference.as_str(),
                            );
                        }
                    }
                    // The attempt is no longer ours to complete (already accepted
                    // after a lost reply, reassigned, or the session ended).
                    Err(e) if matches!(e.0, "http_401" | "http_409") => {
                        return Ok(json!({"state":"reconcile","reason":e.0}));
                    }
                    _ => refused = 0,
                }
                self.runtime.sleep(delay)
            }
            return Ok(json!({"state":"reconcile"}));
        }
        Ok(json!({"state":"deadline_exceeded"}))
    }
    fn refresh_media_policy(&mut self) -> Option<Value> {
        if self.session["mediaPolicy"] != 1 {
            return None;
        }
        let (mut result, _) = self.call("media_policy", json!({})).ok()?;
        let policy = result.as_object_mut()?.remove("mediaPolicy")?;
        self.provider
            .set_media_policy(&policy, &self.chain, self.runtime.now())
            .ok()?;
        Some(policy)
    }
    fn pause_provider_for(&mut self, spec: &Value, category: &str) {
        if !pauses_provider(category) {
            return;
        }
        if let Some(provider) = spec["model"]
            .as_str()
            .and_then(|id| models::info(id).ok())
            .and_then(|m| m["provider"].as_str())
        {
            let operator_required = crate::bfl::needs_operator(category);
            eprintln!(
                "{}",
                json!({"event":"provider_paused","provider":provider,"reason":category,
                    "minutes":if operator_required { None } else { Some(PROVIDER_PAUSE_MS/60000) },
                    "operatorRequired":operator_required})
            );
            self.provider_pause.insert(
                provider.into(),
                if operator_required {
                    i64::MAX
                } else {
                    self.runtime.now() + PROVIDER_PAUSE_MS
                },
            );
        }
    }
    fn fail_generation(
        &mut self,
        work: &Value,
        reason: &str,
        refusal: Option<&'static str>,
        detail: Option<crate::provider_error::ProviderError>,
        phase: &str,
        reference: Option<&str>,
    ) -> Result<Value> {
        let deadline = n(&work["deadline"])?;
        eprintln!(
            "{}",
            json!({"event":"generation_failed","jobId":work["jobId"],"attemptId":work["attemptId"],"reason":reason,"refusal":refusal})
        );
        if crate::bfl::needs_operator(reason) {
            self.pause_provider_for(&work["spec"], reason);
        }
        // Never downgrade to a reasonless report: transport errors (or a generic
        // HTTP 400) do not prove legacy compatibility, and losing a moderation
        // category can trigger an inappropriate paid fallback. An incompatible
        // coordinator must reconcile rather than accept a different outcome.
        // Preserve account-level refusal evidence before reducing it to the
        // failure vocabulary accepted by older coordinators.
        if let Some(account) = crate::submission::rejected(reason) {
            self.pause_provider_for(&work["spec"], account);
        }
        let destination_rejected = phase == "output_retrieval"
            && reason == "unapproved_destination"
            && self.session["outputRetrievalPolicy"] == 1;
        let category = if destination_rejected {
            "output_retrieval_failed"
        } else {
            budget_wire_reason(
                report_category(reason),
                self.session["providerBudgetPolicy"] == 1,
            )
        };
        if reason != crate::provider_budget::EXHAUSTED {
            self.pause_provider_for(&work["spec"], category);
        }
        // A refusal code is only meaningful with a provider failure category.
        let mut refusal = refusal.filter(|_| category.starts_with("provider_"));
        let mut detail =
            detail.filter(|_| category.starts_with("provider_") || category == "output_invalid");
        let mut diagnostic =
            (destination_rejected || self.session["workerDiagnostics"] == 1).then(|| {
                crate::worker_diagnostic::report_with_destination(
                    phase,
                    reason,
                    &work["spec"],
                    reference,
                    self.session["destinationDiagnostics"] == 1,
                )
            });
        crate::worker_trace::record(
            work,
            &json!({"phase":"worker_failed","code":reason,
            "diagnostic":crate::worker_diagnostic::report_with_destination(phase,reason,&work["spec"],reference,self.session["destinationDiagnostics"] == 1)}),
            self.runtime.now(),
        );
        // Never repeat the provider POST or keep fetching a terminal result.
        while self.runtime.now() < deadline {
            let mut payload = json!({"attemptId":work["attemptId"],"reason":category});
            if let Some(r) = refusal {
                payload["refusal"] = json!(r);
            }
            if let Some(detail) = &detail {
                payload["providerError"] = detail.value();
            }
            if let Some(diagnostic) = &diagnostic {
                payload["workerDiagnostic"] = diagnostic.clone();
            }
            let result = self.call("failed", payload);
            if result.is_ok() {
                return Ok(json!({"state":"failed","reason":reason}));
            }
            // A coordinator without refusal support refuses the extra field;
            // the category alone is still the right report.
            if result.is_err_and(|e| e.0 == "http_400") {
                if diagnostic.is_some() && !destination_rejected {
                    diagnostic = None;
                } else if let Some(error) = &mut detail {
                    if !error.omit_http_status() {
                        detail = None;
                    }
                } else {
                    refusal = None;
                }
            }
            self.runtime.sleep(3000);
        }
        Ok(json!({"state":"reconcile","reason":reason}))
    }
}
#[derive(Clone)]
pub struct LiveRuntime {
    pub base: String,
    pub token: String,
    pub auth: Option<Value>,
    pub http: crate::network::PublicHttp,
    pub balance_session: Option<crate::worker_balances::SharedSession>,
}
impl Runtime for LiveRuntime {
    fn keepalive(
        &self,
        session: &Value,
        keys: &Keys,
        coordinator_key: &str,
        deadline: i64,
    ) -> Result<crate::worker_heartbeat::Guard> {
        let remaining = deadline.min(n(&session["expires"])?) - self.now();
        need(remaining > 0, "heartbeat_deadline_elapsed")?;
        let runtime = LiveRuntime {
            base: self.base.clone(),
            token: self.token.clone(),
            auth: self.auth.clone(),
            http: crate::network::PublicHttp,
            balance_session: None,
        };
        let session = session.clone();
        let signing = keys.signing.clone();
        let coordinator_key = coordinator_key.to_string();
        let enabled = session["progressPolicy"] == 1;
        crate::worker_heartbeat::Guard::spawn_reporting(
            Duration::from_secs(15),
            Duration::from_millis(remaining as u64),
            enabled,
            move |progress| {
                // Liveness failures never replay a provider call or expose secrets.
                match crate::worker_heartbeat::send_progress(
                    &runtime,
                    &session,
                    &signing,
                    &coordinator_key,
                    progress,
                ) {
                    Ok(()) => true,
                    Err(e) if e.0 == "http_400" && progress.is_some() => {
                        let _ = crate::worker_heartbeat::send(
                            &runtime,
                            &session,
                            &signing,
                            &coordinator_key,
                        );
                        true
                    }
                    Err(_) => false,
                }
            },
        )
    }
    fn balances_enabled(&self) -> bool {
        self.balance_session.is_some()
    }
    fn balance_session(&self, session: &Value, keys: &Keys) {
        if let Some(shared) = &self.balance_session
            && let Ok(mut state) = shared.try_lock()
            && let (Some(id), Some(expires)) =
                (session["sessionId"].as_str(), session["expires"].as_i64())
        {
            *state = Some(crate::worker_balances::BalanceSession {
                id: id.into(),
                expires,
                signing: keys.signing.clone(),
                automatic_offers: session["pricePolicy"] == 1,
            });
        }
    }
    fn post(&self, path: &str, body: &Value) -> Result<Value> {
        need(
            ["/v1/challenge", "/v1/attest", "/v1/action", "/v1/heartbeat"].contains(&path),
            "invalid_worker_path",
        )?;
        let url = format!("{}{path}", self.base.trim_end_matches('/'));
        let host = url::Url::parse(&self.base)
            .map_err(|_| Error("invalid_release_url"))?
            .host_str()
            .ok_or(Error("invalid_release_url"))?
            .to_string();
        let mut r = Request::get(url, &[&host]).json("POST", body);
        r.limit = if body["value"]["action"] == "catalog_sync" {
            crate::worker_catalog::MAX_CATALOG_BYTES + 4096
        } else if body["value"]["action"] == "claim"
            && body["value"]["payload"]["models"]
                .as_array()
                .is_some_and(|a| {
                    a.iter().any(|id| {
                        crate::google_settings::CAPS
                            .get(id.as_str().unwrap_or(""))
                            .is_some()
                    })
                })
        {
            32 * 1024 * 1024
        } else {
            300000
        };
        r.timeout = if ["balances", "heartbeat", "price_plan", "prices"]
            .iter()
            .any(|action| body["value"]["action"] == *action)
        {
            5
        } else if body["value"]["action"] == "complete" {
            complete_timeout_secs(
                body["value"]["payload"]["video"]
                    .as_str()
                    .map_or(0, str::len),
            )
        } else {
            30
        };
        if let Some(auth) = &self.auth {
            crate::hotkey::authorize(&mut r, auth, body)?;
        } else {
            r.headers
                .push(("authorization".into(), format!("Bearer {}", self.token)));
        }
        if let Some(session) = body["value"]["sessionId"].as_str() {
            r.headers.push(("x-session-id".into(), session.into()))
        };
        if body["value"]["action"] == "complete" {
            let envelope = &body["value"];
            let attempt = &envelope["payload"]["receipt"]["value"]["attemptId"];
            if let (Some(nonce), Some(attempt)) = (envelope["nonce"].as_str(), attempt.as_str()) {
                r.headers.push(("x-upload-nonce".into(), nonce.into()));
                r.headers.push(("x-upload-attempt".into(), attempt.into()));
            }
        }
        self.http.json(r)
    }
    fn quote(&self, data: &[u8]) -> Result<Value> {
        need(data.len() == 64, "invalid_report_data")?;
        let socket = "/var/run/dstack.sock";
        need(
            std::fs::metadata(socket).is_ok_and(|m| m.file_type().is_socket()),
            "real_dstack_socket_required",
        )?;
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .unix_socket(socket)
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| Error("attestation_transport_failed"))?;
        let r = client
            .post("http://localhost/GetQuote")
            .json(&json!({"report_data":hex::encode(data)}))
            .send()
            .map_err(|_| Error("attestation_failed"))?;
        need(r.status().is_success(), "attestation_failed")?;
        let mut b = vec![];
        r.take(2_000_001)
            .read_to_end(&mut b)
            .map_err(|_| Error("attestation_failed"))?;
        need(b.len() <= 2_000_000, "attestation_response_too_large")?;
        let v: Value = serde_json::from_slice(&b).map_err(|_| Error("invalid_quote"))?;
        need(
            v["quote"].is_string() && v.get("event_log").is_some(),
            "invalid_quote",
        )?;
        Ok(json!({"quote":v["quote"],"event_log":v["event_log"]}))
    }
}
pub fn validate_release(release: &Value) -> Result<(url::Url, Value)> {
    need(
        release["release"] != "UNCONFIGURED",
        "release_not_configured",
    )?;
    protocol::public(s(&release["coordinatorSigningKey"])?, true)?;
    let base = url::Url::parse(s(&release["coordinatorUrl"])?)
        .map_err(|_| Error("invalid_release_url"))?;
    need(
        base.scheme() == "https"
            && ["/", "/mainnet/"].contains(&base.path())
            && base.query().is_none()
            && base.fragment().is_none()
            && base.username().is_empty()
            && base.password().is_none()
            && base.port_or_known_default() == Some(443),
        "invalid_release_url",
    )?;
    let chain = release["chain"].clone();
    if !chain.is_null() {
        let config: Value = serde_json::from_str(if chain["network"] == "finney" {
            include_str!("../config/mainnet.json")
        } else {
            include_str!("../config/testnet.json")
        })
        .map_err(|_| Error("invalid_release_chain"))?;
        need(
            chain["network"] == config["network"]
                && chain["netuid"] == config["netuid"]
                && chain["genesis"] == config["genesisHash"],
            "invalid_release_chain",
        )?
    };
    need(
        (chain["network"] == "finney") == (base.path() == "/mainnet/"),
        "release_endpoint_chain_mismatch",
    )?;
    Ok((base, chain))
}

pub fn run_live() -> Result<()> {
    let release: Value = serde_json::from_str(include_str!("../config/release.json"))
        .map_err(|_| Error("invalid_release"))?;
    let (base, chain) = validate_release(&release)?;
    for k in [
        "NODE_OPTIONS",
        "NODE_EXTRA_CA_CERTS",
        "NODE_TLS_REJECT_UNAUTHORIZED",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "SSLKEYLOGFILE",
        "DSTACK_SIMULATOR_ENDPOINT",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
    ] {
        need(
            std::env::var(k).unwrap_or_default().is_empty(),
            "unsafe_runtime_environment",
        )?
    }
    need(std::env::args().len() == 1, "unsafe_worker_arguments")?;
    need(
        std::fs::metadata("/var/run/dstack.sock").is_ok_and(|m| m.file_type().is_socket()),
        "real_dstack_socket_required",
    )?;
    let miner = std::env::var("MINER_ID").map_err(|_| Error("miner_id_required"))?;
    need(
        crate::matches("[a-zA-Z0-9_-]{1,64}", &json!(miner)),
        "miner_id_required",
    )?;
    let auth = std::env::var("MINER_AUTH")
        .ok()
        .map(|raw| serde_json::from_str::<Value>(&raw).map_err(|_| Error("invalid_worker_auth")))
        .transpose()?;
    let token = if auth.is_none() {
        let t = std::env::var("MINER_TOKEN").map_err(|_| Error("hotkey_worker_auth_required"))?;
        need(t.len() >= 32, "hotkey_worker_auth_required")?;
        t
    } else {
        String::new()
    };
    if let Some(a) = &auth {
        let c = &a["certificate"]["value"];
        need(
            c["minerId"] == miner
                && c["scope"] == "worker"
                && c["chain"] == chain
                && c["audience"] == base.to_string(),
            "wrong_worker_auth_identity",
        )?;
    }
    let mut credentials = json!({});
    for (_, key) in crate::invitation::PROVIDERS {
        if let Ok(v) = std::env::var(key) {
            credentials[key] = json!(v)
        }
    }
    if let Ok(workspace) = std::env::var(crate::invitation::ALIBABA_WORKSPACE_KEY) {
        credentials[crate::invitation::ALIBABA_WORKSPACE_KEY] = json!(workspace);
    }
    if let Err(error) = crate::worker_catalog::restore_default(
        s(&release["coordinatorSigningKey"])?,
        &chain,
        &miner,
    ) {
        eprintln!(
            "{}",
            json!({"event":"worker_catalog_cache_rejected","reason":error.0})
        );
    }
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        signal_hook::flag::register(signal, stop.clone())
            .map_err(|_| Error("signal_handler_failed"))?;
    }
    let http = crate::network::PublicHttp;
    let balance_session = Arc::new(std::sync::Mutex::new(None));
    let balance_runtime = LiveRuntime {
        base: base.to_string(),
        token: token.clone(),
        auth: auth.clone(),
        http: crate::network::PublicHttp,
        balance_session: None,
    };
    // A separately bounded thread: no new credentials, provider access, or
    // publishing authority beyond the exact admitted workload/session.
    let reporting = crate::worker_balances::start(
        credentials.clone(),
        balance_runtime,
        balance_session.clone(),
        s(&release["coordinatorSigningKey"])?.into(),
        stop.clone(),
    )
    .is_ok();
    if !reporting {
        eprintln!("balance_reporter_unavailable");
    }
    let price_reporting = crate::worker_pricing::start(
        credentials.clone(),
        LiveRuntime {
            base: base.to_string(),
            token: token.clone(),
            auth: auth.clone(),
            http: crate::network::PublicHttp,
            balance_session: None,
        },
        balance_session.clone(),
        s(&release["coordinatorSigningKey"])?.into(),
        stop.clone(),
    )
    .is_ok();
    if !price_reporting {
        eprintln!("price_reporter_unavailable");
    }
    let mut w = Worker {
        miner_id: miner,
        coordinator_key: s(&release["coordinatorSigningKey"])?.into(),
        chain,
        keys: Keys::default(),
        session: Value::Null,
        provider_pause: Default::default(),
        runtime: LiveRuntime {
            base: base.to_string(),
            token,
            auth,
            http: crate::network::PublicHttp,
            balance_session: (reporting || price_reporting).then_some(balance_session),
        },
        provider: crate::providers::Router::new(&http, credentials),
    };
    worker_pool::run(&mut w, &http, &stop)
}

/// Maps an internal failure code to a category the coordinator accepts.
pub fn report_category(reason: &str) -> &'static str {
    match reason {
        "provider_budget_exhausted" => "provider_budget_exhausted",
        "provider_content_rejected" | "vivix_content_rejected" | "kling_content_rejected" => {
            "provider_content_rejected"
        }
        "provider_invalid_request"
        | "vivix_invalid_parameters"
        | "kling_invalid_parameters"
        | "http_400"
        | "http_403"
        | "http_422" => "provider_invalid_request",
        "provider_billing_required"
        | "vivix_billing_required"
        | "kling_billing_required"
        | "fal_billing_required"
        | "http_402" => "provider_billing_required",
        "provider_auth_rejected" | "vivix_auth_rejected" | "kling_auth_rejected" | "http_401" => {
            "provider_auth_rejected"
        }
        "provider_key_required" => "provider_key_required",
        "provider_timeout" => "provider_timeout",
        "provider_unavailable"
        | crate::bfl::POLLING_REJECTED
        | crate::bfl::DELIVERY_REJECTED
        | "vivix_unavailable"
        | "kling_unavailable"
        | "provider_model_unavailable" => "provider_unavailable",
        r if r.starts_with("provider_no_media")
            || r.starts_with("output_")
            || matches!(r, "invalid_media" | "invalid_media_size") =>
        {
            "output_invalid"
        }
        _ => "provider_generation_failed",
    }
}

/// Older coordinators understand billing failures, but not the budget extension.
fn budget_wire_reason(reason: &str, supported: bool) -> &str {
    if reason == crate::provider_budget::EXHAUSTED && !supported {
        "provider_billing_required"
    } else {
        reason
    }
}
