//! PixVerse V7 uses owned media slots. A reference is billed as video only
//! when the referenced attachment and the submitted field both say video.
use super::Router;
use crate::{
    Error, Result, native_media, native_provider, need,
    protocol::{digest, sha},
    providers::Output,
    s,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn field(wave: bool, role: &str) -> String {
    if wave {
        format!("{role}s")
    } else {
        format!("{role}_references")
    }
}
pub(crate) fn slots(params: &mut Value, refs: &Value, model: &Value) {
    if model["pixverseV7"] != "reference-to-video" {
        return;
    }
    let Some(refs) = refs.as_array() else { return };
    let wave = model["provider"] == "wavespeed";
    for role in ["image", "video"] {
        let key = field(wave, role);
        if params.get(&key).is_some() {
            continue;
        }
        let values: Vec<_> = refs
            .iter()
            .enumerate()
            .filter(|(_, r)| r["role"] == role)
            .enumerate()
            .map(|(n, (i, _))| {
                let marker = format!("@reference:{i}");
                if wave && role == "video" {
                    return json!(marker);
                }
                let name = if wave {
                    role.to_owned()
                } else {
                    format!("{role}_url")
                };
                json!({name:marker,"ref_name":format!("{role}{}",n+1)})
            })
            .collect();
        if !values.is_empty() {
            params[key] = Value::Array(values);
        }
    }
}

pub(crate) fn check(raw: &Value, spec: &Value, m: &Value) -> Result<()> {
    let refs = spec["input"]["references"]
        .as_array()
        .ok_or(Error("invalid_native_media_references"))?;
    let wave = m["provider"] == "wavespeed";
    let mut names = BTreeSet::new();
    let mut ms = 0;
    for r in refs {
        let video = r["role"] == "video";
        let side = if video { 1920 } else { 10000 };
        let bound = if video {
            50
        } else if m["provider"] == "runway" {
            10
        } else {
            20
        };
        need(
            r["bytes"]
                .as_u64()
                .is_some_and(|b| b > 0 && b <= bound * 1024 * 1024),
            "invalid_reference_size",
        )?;
        need(
            ["width", "height"]
                .iter()
                .all(|k| r[*k].as_u64().is_some_and(|n| (1..=side).contains(&n))),
            "invalid_reference_dimensions",
        )?;
        if video {
            let v = r["durationMs"]
                .as_u64()
                .ok_or(Error("invalid_reference_duration"))?;
            need((3000..=30000).contains(&v), "invalid_reference_duration")?;
            ms += v;
            need(ms <= 30000, "invalid_reference_duration")?;
        } else {
            need(
                r["durationMs"].is_null() || r["durationMs"] == 0,
                "invalid_reference_duration",
            )?;
        }
    }
    match s(&m["pixverseV7"])? {
        "text-to-video" => need(refs.is_empty(), "invalid_native_media_references"),
        "image-to-video" => need(
            refs.len() == 1 && refs[0]["role"] == "first",
            "invalid_native_media_references",
        ),
        "reference-to-video" => {
            need(
                !refs.is_empty() && refs.len() <= 35,
                "invalid_native_media_references",
            )?;
            let mut count = 0;
            for role in ["image", "video"] {
                let key = field(wave, role);
                let Some(items) = raw.get(&key) else { continue };
                let items = items
                    .as_array()
                    .ok_or(Error("invalid_native_media_references"))?;
                for (n, item) in items.iter().enumerate() {
                    let marker = if wave && role == "video" {
                        item
                    } else if wave {
                        &item[role]
                    } else {
                        &item[format!("{role}_url")]
                    };
                    let index = s(marker)?
                        .strip_prefix("@reference:")
                        .and_then(|v| v.parse::<usize>().ok())
                        .ok_or(Error("invalid_native_reference_slot"))?;
                    need(
                        refs.get(index).is_some_and(|r| r["role"] == role),
                        "invalid_reference_role",
                    )?;
                    let name = match item.get("ref_name") {
                        Some(v) => s(v)?.to_owned(),
                        None => format!("{role}{}", n + 1),
                    };
                    need(
                        !name.is_empty()
                            && name.len() <= 32
                            && name.bytes().all(|c| c.is_ascii_alphanumeric())
                            && names.insert(name.to_ascii_lowercase()),
                        "invalid_reference_name",
                    )?;
                    count += 1;
                }
            }
            need(count == refs.len(), "unbound_native_reference")
        }
        _ => Err(Error("unsupported_model")),
    }
}

pub(crate) fn queued(m: &Value) -> bool {
    (m["pixverseV7"].is_string() && matches!(m["provider"].as_str(), Some("fal" | "kie")))
        || (m["provider"] == "kie" && m["adapter"] == "schema-kie-video")
}

impl Router<'_> {
    pub(crate) fn pixverse_submit(&self, spec: &Value, m: &Value, body: &Value) -> Result<String> {
        let p = s(&m["provider"])?;
        let api = s(&m["apiModel"])?;
        let response = match p {
            "fal" => self.api(p, &format!("/{api}"), Some(body))?,
            "kie" => self.api(
                p,
                "/api/v1/jobs/createTask",
                Some(&json!({"model":api,"input":body})),
            )?,
            _ => return Err(Error("unsupported_provider")),
        };
        if !response["error"].is_null() {
            return Err(self.provider_failure(Error("provider_rejected"), p, &response));
        }
        native_media::reference(
            spec,
            s(&response[if p == "fal" { "request_id" } else { "taskId" }])?,
        )
    }
    // fal queues belong to the owner/alias, even when the generation endpoint
    // includes a mode suffix. Do not follow provider-supplied polling URLs.
    fn pixverse_read(&self, reference: &str, spec: &Value, m: &Value) -> Result<Value> {
        let id = native_media::reference_id(spec, reference)?;
        let p = s(&m["provider"])?;
        let value = match p {
            "fal" => self.api(p, &format!("/pixverse/v7/requests/{id}/status"), None)?,
            "kie" => self.api(p, &format!("/api/v1/jobs/recordInfo?taskId={id}"), None)?,
            _ => return Err(Error("unsupported_provider")),
        };
        need(
            value[if p == "fal" { "request_id" } else { "taskId" }] == id,
            "provider_id_mismatch",
        )?;
        if p == "kie" {
            need(
                value["model"].is_null() || value["model"] == m["apiModel"],
                "provider_model_mismatch",
            )?;
        }
        Ok(value)
    }
    pub(crate) fn pixverse_poll(&self, reference: &str, spec: &Value, m: &Value) -> Result<String> {
        let data = self.pixverse_read(reference, spec, m)?;
        let p = s(&m["provider"])?;
        let status = Self::state(p, &data)?;
        if status == "FAILED" {
            return Err(self.provider_failure(Error("provider_generation_failed"), p, &data));
        }
        Ok(status.into())
    }
    pub(crate) fn pixverse_result(
        &self,
        reference: &str,
        spec: &Value,
        m: &Value,
    ) -> Result<Output> {
        let id = native_media::reference_id(spec, reference)?;
        let data = self.pixverse_read(reference, spec, m)?;
        let p = s(&m["provider"])?;
        need(
            Self::state(p, &data)? == "COMPLETED",
            "provider_not_complete",
        )?;
        let bytes = if p == "fal" {
            let output = self.api(p, &format!("/pixverse/v7/requests/{id}"), None)?;
            need(
                output["request_id"].is_null() || output["request_id"] == id,
                "provider_id_mismatch",
            )?;
            self.download_bounded(
                p,
                s(&output["video"]["url"])?,
                &["fal.media", "*.fal.media"],
                None,
                &[],
                95 * 1024 * 1024,
            )?
        } else {
            let parsed: Value = serde_json::from_str(s(&data["resultJson"])?)
                .map_err(|_| Error("provider_no_media"))?;
            let urls = parsed["resultUrls"]
                .as_array()
                .ok_or(Error("provider_no_media"))?;
            need(urls.len() == 1, "provider_no_media")?;
            self.download_bounded(
                p,
                s(&urls[0])?,
                &["tempfile.aiquickdraw.com", "*.kie.ai"],
                None,
                &[],
                95 * 1024 * 1024,
            )?
        };
        let media = native_provider::bundle(
            vec![native_provider::part("video", "video/mp4", &bytes)?],
            vec![],
            Value::Null,
        )?;
        let response_hash = digest(
            &json!({"inputHash":digest(spec)?,"outputHash":sha(&media),"reference":reference}),
        )?;
        Ok(Output {
            media,
            response_hash,
        })
    }
}

// Only contracts measured into this worker may request a longer lease.
pub(crate) fn supports_extended(id: &str) -> bool {
    native_media::MODELS
        .get(id)
        .is_some_and(|m| m["pixverseV7"].is_string())
}
