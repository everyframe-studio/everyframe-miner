use crate::{
    Error, Result, matches, n, need,
    protocol::{exact, verified},
    s,
};
use serde_json::{Value, json};
pub const DISABLED: &str = "DISABLED_PENDING_OPERATOR_ATTESTATION";
pub const PUBLIC_SCRIPT: &str =
    "#!/bin/sh\nset -eu\n# Public image: anonymous pull; no registry credentials.\n";
pub const PROVIDERS: [(&str, &str); 30] = [
    ("ltx", "LTX_API_KEY"),
    ("fal", "FAL_KEY"),
    ("minimax", "MINIMAX_API_KEY"),
    ("openrouter", "OPENROUTER_API_KEY"),
    ("bfl", "BFL_API_KEY"),
    ("replicate", "REPLICATE_API_TOKEN"),
    ("google", "GEMINI_API_KEY"),
    ("runway", "RUNWAYML_API_SECRET"),
    ("luma", "LUMA_API_KEY"),
    ("elevenlabs", "ELEVENLABS_API_KEY"),
    ("vivix", "VIVIX_API_KEY"),
    ("kling", "KLING_API_KEY"),
    ("pika", "PIKA_API_KEY"),
    ("openai", "OPENAI_API_KEY"),
    ("xai", "XAI_API_KEY"),
    ("luma-agents", "LUMA_AGENTS_API_KEY"),
    ("wavespeed", "WAVESPEED_API_KEY"),
    ("alibaba", "DASHSCOPE_API_KEY"),
    ("byteplus", "BYTEPLUS_API_KEY"),
    ("volcengine", "VOLCENGINE_API_KEY"),
    ("azure-foundry", crate::azure_foundry::CREDENTIAL_KEY),
    ("vidu", "VIDU_API_KEY"),
    ("stability", "STABILITY_API_KEY"),
    ("vidlab", "VIDLAB_API_KEY"),
    ("higgsfield", "HF_CREDENTIALS"),
    ("kie", "KIE_API_KEY"),
    ("piapi", "PIAPI_API_KEY"),
    ("aigateway", "AIGATEWAY_API_KEY"),
    ("revana", "REVANA_API_KEY"),
    ("nanoapi", "NANOAPI_API_KEY"),
];
pub const ALIBABA_WORKSPACE_KEY: &str = "DASHSCOPE_WORKSPACE_ID";
pub fn valid_workspace(v: &Value) -> bool {
    matches("[a-z0-9][a-z0-9-]{0,62}", v)
}
const REGISTRY: [&str; 3] = [
    "DSTACK_DOCKER_USERNAME",
    "DSTACK_DOCKER_PASSWORD",
    "DSTACK_DOCKER_REGISTRY",
];
pub fn trust(network: &str) -> Result<Value> {
    match network {
        "mainnet" => Ok(
            json!({"network":"mainnet","netuid":117,"coordinatorUrl":"https://subnet.everyframe.studio/mainnet/","publicKey":"MCowBQYDK2VwAyEAkgU6E2ap4bOhyjJ4r/f5pjdE4abHpEAjJq0q2S/zan4=","genesis":"0x2f0555cc76fc2840a25a6ea3b9637146806f1f44b090c175ffde2a7e5ab36c03"}),
        ),
        "testnet" => Ok(
            json!({"network":"testnet","netuid":566,"coordinatorUrl":"https://subnet.everyframe.studio","publicKey":"MCowBQYDK2VwAyEAe8///9EC+z/zha4IdGNQYDvXV12MA2Z3aWe0oLAy4fc="}),
        ),
        _ => Err(Error("unsupported_network")),
    }
}
pub fn configured(v: &Value) -> bool {
    v.as_str().is_some_and(|s| {
        (10..=8000).contains(&s.len()) && s != DISABLED && !s.contains(['\r', '\n', '\0'])
    })
}
pub fn valid_environment(v: &Value) -> bool {
    let Some(a) = v.as_array() else { return false };
    let Some(keys) = a.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else {
        return false;
    };
    let set = keys
        .iter()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    set.len() == keys.len()
        && set.contains("MINER_ID")
        && (set.contains("MINER_TOKEN") ^ set.contains("MINER_AUTH"))
        && PROVIDERS.iter().any(|(_, k)| set.contains(k))
        && (!REGISTRY.iter().any(|k| set.contains(k)) || REGISTRY.iter().all(|k| set.contains(k)))
        && keys.iter().all(|k| {
            [
                "MINER_ID",
                "MINER_TOKEN",
                "MINER_AUTH",
                "EVERYFRAME_UPDATER_SEED",
            ]
            .contains(k)
                || *k == ALIBABA_WORKSPACE_KEY
                || REGISTRY.contains(k)
                || PROVIDERS.iter().any(|(_, key)| key == k)
        })
}
pub fn registry_required(v: &Value) -> bool {
    v["request"]["compose_file"]["allowed_envs"]
        .as_array()
        .is_some_and(|a| a.iter().any(|k| k == "DSTACK_DOCKER_PASSWORD"))
}
pub fn invited_keys(v: &Value) -> Vec<String> {
    v["request"]["compose_file"]["allowed_envs"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|k| {
                    k.as_str()
                        .filter(|k| PROVIDERS.iter().any(|(_, key)| key == k))
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}
pub fn provider_summary(v: &Value, creds: &Value) -> Value {
    let allowed = invited_keys(v);
    let known = v["request"]["compose_file"]["allowed_envs"].is_array();
    json!(PROVIDERS.iter().map(|(p,k)| {
        let permits = allowed.iter().any(|a|a==k);
        let saved = configured(&creds[k]);
        let reason = if !known { "Initialize to check release policy" }
            else if !permits { "Not included in signed release" }
            else if !saved { "Save a key with set-api-keys --provider NAME" }
            else { "Saved locally; verify worker readiness" };
        json!({"provider":p,"key":k,"releaseAllows":if known { json!(permits) } else { Value::Null },"configured":saved,"usable":known&&permits&&saved,"reason":reason})
    }).collect::<Vec<_>>())
}

/// This is a local permission check, never a provider authentication probe.
pub fn provider_check_detail(allowed: bool) -> &'static str {
    if allowed {
        "Key saved locally and permitted by the signed release. This does not verify the key or confirm it is installed on the running worker."
    } else {
        "Key saved locally, but this signed deployment does not permit it. A signed worker update supporting this provider is required; updating everycli alone is not enough. Run everycli worker-update --check to look for a compatible update, then everycli worker-update to install it. This is not a rejected API key. Existing permitted providers can continue serving. Do not redeploy."
    }
}
pub fn validate(envelope: &Value, t: &Value, now: i64, allow_expired: bool) -> Result<Value> {
    let v = verified(envelope, s(&t["publicKey"])?)?;
    need(
        v.is_object()
            && [
                "everyframe-miner-invitation-v1",
                "everyframe-miner-deployment-v2",
            ]
            .iter()
            .any(|k| v["kind"] == *k)
            && ["network", "netuid", "coordinatorUrl"]
                .iter()
                .all(|k| v[k] == t[k]),
        "wrong_network_or_coordinator",
    )?;
    if t["network"] == "mainnet" {
        need(v["genesis"] == t["genesis"], "wrong_chain_genesis")?
    };
    let issued = n(&v["issuedAt"])?;
    let expiry = n(&v["expiresAt"])?;
    need(
        issued <= now + 30000 && expiry > issued && (allow_expired || expiry > now),
        "invitation_expired",
    )?;
    let hotkey_mode = v["kind"] == "everyframe-miner-deployment-v2";
    need(
        matches("[a-zA-Z0-9_-]{1,64}", &v["minerId"])
            && if hotkey_mode {
                v["authMode"] == "hotkey-v1"
                    && v["keyVersion"]
                        .as_u64()
                        .is_some_and(|n| n > 0 && n <= 9007199254740991)
                    && v.get("tokenHash").is_none()
            } else {
                matches("[0-9a-f]{64}", &v["tokenHash"])
                    && v.get("authMode").is_none()
                    && v.get("keyVersion").is_none()
            },
        "invalid_miner",
    )?;
    if hotkey_mode {
        crate::hotkey::public_address(s(&v["hotkey"])?)?;
    }
    need(
        matches("[1-9A-HJ-NP-Za-km-z]{47,49}", &v["hotkey"])
            && v["ownershipVerifiedByOperator"] == true,
        "operator_wallet_verification_required",
    )?;
    need(
        matches("[a-zA-Z0-9_.-]{1,80}", &v["release"]),
        "invalid_release",
    )?;
    for (k, len) in [("appId", 40), ("previousComposeHash", 64)] {
        need(
            v.get(k).is_some() && (v[k].is_null() || matches(&format!("[0-9a-f]{{{len}}}"), &v[k])),
            "invalid_deployment_identity",
        )?
    }
    for k in ["composeHash", "osImageHash"] {
        need(matches("[0-9a-f]{64}", &v[k]), "invalid_deployment_hash")?
    }
    let r = &v["request"];
    exact(
        r,
        &[
            "compose_file",
            "disk_size",
            "image",
            "instance_type",
            "kms",
            "listed",
            "name",
        ],
    )?;
    need(
        r["name"] == format!("everyframe-{}", s(&v["minerId"])?)
            && r["instance_type"] == "tdx.small"
            && r["disk_size"] == 20
            // The pinned coordinator approves the OS and its exact hash. Do
            // not strand miners when a production image is retired. Dev/GPU
            // variants remain disallowed, and deploy still checks the catalog.
            && matches("dstack-[0-9]+\\.[0-9]+\\.[0-9]+", &r["image"])
            && r["kms"] == "PHALA"
            && r["listed"] == false,
        "unsupported_deployment",
    )?;
    let c = &r["compose_file"];
    need(
        c.is_object()
            && c["name"] == r["name"]
            && c["kms_enabled"] == true
            && c["gateway_enabled"] == false
            && c["public_logs"] == false
            && c["public_sysinfo"] == false
            && c["public_tcbinfo"] == true
            && valid_environment(&c["allowed_envs"]),
        "unsafe_compose",
    )?;
    let mut version = s(&r["image"])?
        .trim_start_matches("dstack-")
        .split('.')
        .map(str::parse::<u32>);
    let (Some(Ok(major)), Some(Ok(minor))) = (version.next(), version.next()) else {
        return Err(Error("unsupported_deployment"));
    };
    if major > 0 || minor >= 6 {
        // Phala hashes the v3 manifest, including its init script list. The
        // coordinator must sign that exact manifest before we can provision.
        need(
            c["manifest_version"] == "3"
                && c["init_script"]
                    .as_array()
                    .is_some_and(|scripts| scripts.iter().all(Value::is_string)),
            "invalid_phala_os_manifest",
        )?;
    }
    let docker = s(&c["docker_compose_file"])?;
    if c["allowed_envs"]
        .as_array()
        .is_some_and(|a| a.iter().any(|k| k == "EVERYFRAME_UPDATER_SEED"))
    {
        crate::updater_vm::image(c)?;
    }
    let envs = c["allowed_envs"]
        .as_array()
        .ok_or(Error("unsafe_compose"))?;
    need(
        envs.iter().any(|x| {
            x == if hotkey_mode {
                "MINER_AUTH"
            } else {
                "MINER_TOKEN"
            }
        }),
        "auth_environment_mismatch",
    )?;
    let script = s(&c["pre_launch_script"])?;
    need(
        docker.len() < 20000
            && script.len() < 10000
            && regex::Regex::new(r"image:\s*ghcr\.io/[a-z0-9/_-]+@sha256:[0-9a-f]{64}\s")
                .unwrap()
                .is_match(docker),
        "digest_pinned_image_required",
    )?;
    need(
        registry_required(&v) || script == PUBLIC_SCRIPT,
        "public_image_startup_mismatch",
    )?;
    Ok(v)
}
pub fn discount(v: &str) -> Result<i64> {
    need(
        matches(r"(?:0|[1-9]\d?)(?:\.\d{1,2})?", &json!(v)),
        "invalid_discount",
    )?;
    let (a, b) = v.split_once('.').unwrap_or((v, ""));
    let bp = a.parse::<i64>().map_err(|_| Error("invalid_discount"))? * 100
        + format!("{b:0<2}")
            .parse::<i64>()
            .map_err(|_| Error("invalid_discount"))?;
    need(bp <= 9990, "invalid_discount")?;
    Ok(bp)
}
