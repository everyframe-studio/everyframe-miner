//! HappyWan hosts differ in task names, first-frame semantics and billing.
//! Only signed settings are accepted. Input URLs are checked before submission.
use crate::{Error, Result, n, need, s};
use serde_json::{Value, json};

pub(super) fn check(v: &Value, policy: &Value, refs: &[Value]) -> Result<()> {
    need(v["seed"] == 0, "unsupported_happywan_seed")?;
    if policy["provider"] == "nanoapi" {
        let find = |role: &str| refs.iter().find(|r| r["role"] == role);
        if let (Some(first), Some(last)) = (find("first"), find("last")) {
            let landscape = |r: &Value| -> Result<bool> { Ok(n(&r["width"])? >= n(&r["height"])?) };
            need(
                landscape(first)? == landscape(last)?,
                "invalid_reference_aspect",
            )?;
        }
    }
    for r in refs {
        let allowed = match s(&r["role"])? {
            "video" => ["video/mp4", "video/quicktime"],
            "audio" => {
                need(n(&r["bytes"])? <= 15_000_000, "invalid_reference_size")?;
                ["audio/mpeg", "audio/wav"]
            }
            _ => continue,
        };
        need(n(&r["durationMs"])? >= 2_000, "invalid_reference_duration")?;
        need(allowed.contains(&s(&r["mime"])?), "invalid_reference_mime")?;
    }
    Ok(())
}

pub(super) fn body(
    spec: &Value,
    p: &Value,
    refs: &[Value],
    urls: &[String],
) -> Result<(String, Value)> {
    let v = &spec["input"];
    let role = |r: &str| -> Vec<&String> {
        refs.iter()
            .zip(urls)
            .filter(|(a, _)| a["role"] == r)
            .map(|(_, u)| u)
            .collect()
    };
    let (first, last, images, videos, audio) = (
        role("first"),
        role("last"),
        role("image"),
        role("video"),
        role("audio"),
    );
    let source_ms = refs
        .iter()
        .filter(|r| r["role"] == "video")
        .try_fold(0i64, |acc, r| Ok::<_, Error>(acc + n(&r["durationMs"])?))?;
    let video_seconds = (source_ms + 999) / 1000;
    let model = s(&p["apiModel"])?;
    let resolution = s(&v["resolution"])?;
    let mut input = json!({"prompt":v["prompt"], "duration":v["duration"], "resolution":resolution, "aspect_ratio":v["aspect"]});
    let mode = if !first.is_empty() {
        "image_to_video"
    } else if refs.is_empty() {
        "text_to_video"
    } else {
        "reference_to_video"
    };
    match s(&p["provider"])? {
        "aigateway" => {
            need(
                model == "alibaba/happywan-prime" && refs.is_empty(),
                "unsupported_studio_model",
            )?;
            input["model"] = json!(model);
            input["audio"] = json!(true);
            Ok(("/v1/videos/generations".into(), input))
        }
        "nanoapi" => {
            // The product catalog has no confirmed separate source video rate.
            need(
                model == "happy-wan" && videos.is_empty(),
                "unsupported_studio_model",
            )?;
            input["model"] = json!(model);
            input["mode"] = json!(mode);
            input["variant"] = json!(if p["prime"] == true {
                "prime"
            } else {
                "standard"
            });
            input["generate_audio"] = json!(true);
            if !first.is_empty() {
                input["image_urls"] = json!(first.into_iter().chain(last).collect::<Vec<_>>());
            } else if !images.is_empty() {
                input["image_urls"] = json!(images);
            }
            if !audio.is_empty() {
                input["audio_urls"] = json!(audio);
            }
            Ok(("/v1/tasks".into(), input))
        }
        provider @ ("vidlab" | "revana") => {
            let rate = if videos.is_empty() {
                "seconds"
            } else {
                "withVideoSeconds"
            };
            let micros = (n(&v["duration"])? + video_seconds)
                .checked_mul(n(&p["workRates"][rate][resolution])?)
                .ok_or(Error("invalid_work_price"))?;
            need(micros > 0, "invalid_work_price")?;
            let cap = if provider == "vidlab" {
                need(
                    matches!(model, "wan-4-preview" | "wan-4-prime"),
                    "unsupported_studio_model",
                )?;
                input["generate_audio"] = json!(true);
                if !first.is_empty() {
                    input["images"] = json!(first);
                    input["image_mode"] = json!("first_frame");
                    if let Some(end) = last.first() {
                        input["end_image"] = json!(end);
                    }
                } else if !refs.is_empty() {
                    input["image_mode"] = json!("reference");
                    if !images.is_empty() {
                        input["images"] = json!(images);
                    }
                    if !videos.is_empty() {
                        input["videos"] = json!(videos);
                        input["extra"] = json!({"video_seconds":video_seconds});
                    }
                    if !audio.is_empty() {
                        input["audios"] = json!(audio);
                    }
                }
                micros as f64 / 1_000_000.0
            } else {
                need(
                    matches!(model, "happywan" | "happywan-prime") && audio.is_empty(),
                    "unsupported_studio_model",
                )?;
                input["audio"] = json!(true);
                if let Some(start) = first.first() {
                    input["image_url"] = json!(start);
                }
                if let Some(end) = last.first() {
                    input["end_image_url"] = json!(end);
                }
                if !images.is_empty() {
                    input["image_urls"] = json!(images);
                }
                if !videos.is_empty() {
                    input["video_urls"] = json!(videos);
                }
                // Revana rounds the full reservation to whole cents once.
                ((micros + 9_999) / 10_000) as f64 / 100.0
            };
            Ok((
                "/v1/generations".into(),
                json!({"model":model,"input":input,"max_cost_usd":cap}),
            ))
        }
        _ => Err(Error("unsupported_studio_model")),
    }
}
