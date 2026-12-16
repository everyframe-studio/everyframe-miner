//! Kie video inputs use owned uploads. Validate their role, order and length
//! before turning any attachment marker into a provider URL.
use crate::{Error, Result, need, s};
use serde_json::{Value, json};

const FIELDS: [(&str, &str); 5] = [
    ("first", "first_frame_url"),
    ("last", "last_frame_url"),
    ("image", "reference_image_urls"),
    ("audio", "reference_audio_urls"),
    ("video", "reference_video_urls"),
];
fn frame(role: &str) -> bool {
    matches!(role, "first" | "last")
}

pub(crate) fn slots(p: &mut Value, refs: &Value, model: &Value) {
    if let Some(res) = p["resolution"].as_str() {
        p["resolution"] = json!(res.to_ascii_lowercase());
    }
    let Some(refs) = refs.as_array() else { return };
    for (role, key) in FIELDS {
        if model["nativeSchema"]["properties"].get(key).is_none() || p.get(key).is_some() {
            continue;
        }
        let slots: Vec<_> = refs
            .iter()
            .enumerate()
            .filter(|(_, r)| r["role"] == role)
            .map(|(i, _)| json!(format!("@reference:{i}")))
            .collect();
        if !slots.is_empty() {
            p[key] = if frame(role) {
                slots[0].clone()
            } else {
                Value::Array(slots)
            };
        }
    }
}

fn asset<'a>(marker: &Value, refs: &'a [Value], role: &str) -> Result<&'a Value> {
    let raw = s(marker)?;
    let index = raw
        .strip_prefix("@reference:")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|i| raw == format!("@reference:{i}"))
        .ok_or(Error("invalid_reference_role"))?;
    refs.get(index)
        .filter(|r| r["role"] == role)
        .ok_or(Error("invalid_reference_role"))
}

pub(crate) fn check(p: &Value, spec: &Value, m: &Value) -> Result<()> {
    let happy = m["pricingRule"]["type"] == "kie-happywan";
    if !happy {
        let units: usize = s(&p["prompt"])?
            .chars()
            .map(|c| if c.is_ascii() { 22 } else { 52 })
            .sum();
        need(units <= 52000 * 22, "invalid_native_media_prompt")?;
    }
    let refs = spec["input"]["references"]
        .as_array()
        .ok_or(Error("invalid_native_media_references"))?;
    let mut count = 0;
    let mut frames = 0;
    for (role, key) in FIELDS {
        let Some(field) = p.get(key) else { continue };
        let values = if frame(role) {
            std::slice::from_ref(field)
        } else {
            field
                .as_array()
                .filter(|a| !a.is_empty())
                .ok_or(Error("invalid_native_media_references"))?
                .as_slice()
        };
        let mut total = 0;
        for value in values {
            let r = asset(value, refs, role)?;
            count += 1;
            if frame(role) {
                frames += 1;
            }
            let limit = match role {
                "video" => 100,
                "audio" => 15,
                _ => 30,
            };
            need(
                r["bytes"]
                    .as_u64()
                    .is_some_and(|b| b <= limit * 1024 * 1024),
                "invalid_reference_size",
            )?;
            if matches!(role, "video" | "audio") {
                let ms = r["durationMs"]
                    .as_u64()
                    .filter(|n| (2000..=45000).contains(n))
                    .ok_or(Error("invalid_reference_duration"))?;
                total += ms;
                need(total <= 45000, "invalid_reference_duration")?;
            } else {
                let w = r["width"].as_u64().unwrap_or_default();
                let h = r["height"].as_u64().unwrap_or_default();
                let (min, max, factor) = if happy {
                    (240, 8000, 16)
                } else {
                    (300, 16384, 5)
                };
                need(
                    w.min(h) >= min && w.max(h) <= max && w.max(h) * 2 <= w.min(h) * factor,
                    "invalid_reference_dimensions",
                )?;
                need(
                    r["durationMs"].is_null() || r["durationMs"] == 0,
                    "invalid_reference_duration",
                )?;
                need(
                    happy || matches!(r["mime"].as_str(), Some("image/png" | "image/jpeg")),
                    "invalid_reference_type",
                )?;
            }
        }
    }
    need(
        count == refs.len() && (frames == 0 || frames == count),
        "invalid_native_media_references",
    )?;
    if happy {
        let task = s(&p["reference_task_type"])?;
        need(
            (frames == 0 || task == "auto") && (task != "reference" || count > 0),
            "invalid_native_media_references",
        )?;
        if matches!(task, "edit" | "extend") {
            need(
                p["aspect_ratio"] == "adaptive"
                    && p["reference_video_urls"]
                        .as_array()
                        .is_some_and(|a| a.len() == 1),
                "invalid_native_media_references",
            )?;
        }
        let duration = p["duration"]
            .as_i64()
            .ok_or(Error("invalid_native_duration"))?;
        need(
            if task == "edit" {
                duration == -1
            } else {
                (2..=45).contains(&duration)
            },
            "invalid_native_duration",
        )?;
    }
    Ok(())
}
