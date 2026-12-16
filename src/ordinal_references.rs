//! Map owned media to provider slots by role. Every marker must resolve to the
//! advertised role; the common schema validator also enforces single use.
use crate::{Error, Result, need, s};
use serde_json::{Value, json};

fn field(runway: bool, role: &str) -> &'static str {
    match (runway, role) {
        (true, "image") => "references",
        (true, "video") => "referenceVideos",
        (true, _) => "referenceAudio",
        (false, "image") => "reference_images",
        (false, "video") => "reference_videos",
        (false, _) => "reference_audios",
    }
}

pub(crate) fn applies(m: &Value) -> bool {
    m["pricingRule"]["type"] == "runway-happywan"
        || (m["pixverseV7"] == "reference-to-video"
            && matches!(m["provider"].as_str(), Some("runway" | "replicate")))
}

pub(crate) fn slots(p: &mut Value, refs: &Value, m: &Value) {
    let Some(refs) = refs.as_array() else { return };
    let runway = m["provider"] == "runway";
    for role in ["image", "video", "audio"] {
        let field = field(runway, role);
        if m["nativeSchema"]["properties"].get(field).is_none() || p.get(field).is_some() {
            continue;
        }
        let mut values = Vec::new();
        for (i, r) in refs.iter().enumerate() {
            let uri = format!("@reference:{i}");
            if r["role"] != role || p["promptVideo"] == uri {
                continue;
            }
            values.push(if !runway {
                json!(uri)
            } else if role == "image" {
                json!({"uri":uri})
            } else {
                json!({"type":role,"uri":uri})
            });
        }
        if !values.is_empty() {
            p[field] = json!(values);
        }
    }
}

fn check_slot(slot: &Value, refs: &[Value], role: &str) -> Result<()> {
    let index = s(slot)?
        .strip_prefix("@reference:")
        .and_then(|n| n.parse::<usize>().ok())
        .ok_or(Error("invalid_native_reference_slot"))?;
    need(
        refs.get(index).is_some_and(|r| r["role"] == role),
        "invalid_reference_role",
    )
}

pub(crate) fn check(p: &Value, spec: &Value, m: &Value) -> Result<()> {
    let refs = spec["input"]["references"]
        .as_array()
        .ok_or(Error("invalid_native_media_references"))?;
    let pix = m["pixverseV7"] == "reference-to-video";
    let runway = m["provider"] == "runway";
    let clip = m["apiPath"] == "/v1/video_to_video";
    let (min_ms, max_ms) = if pix { (3000, 30000) } else { (2000, 45000) };
    need(
        refs.len() as u64
            <= m["nativeCapabilities"]["maxReferences"]
                .as_u64()
                .unwrap_or(0),
        "invalid_native_media_references",
    )?;
    let mut audio = 0;
    let mut video = 0;
    for r in refs {
        let cap = if r["role"] == "video" {
            50
        } else if runway {
            10
        } else {
            20
        };
        need(
            r["bytes"].as_u64().is_some_and(|b| b <= cap * 1024 * 1024),
            "invalid_reference_size",
        )?;
        if r["role"] != "audio" {
            let max = if r["role"] != "video" {
                10000
            } else if pix {
                1920
            } else {
                4096
            };
            need(
                ["width", "height"]
                    .iter()
                    .all(|k| r[*k].as_u64().is_some_and(|n| (1..=max).contains(&n))),
                "invalid_reference_dimensions",
            )?;
        }
        if r["role"] == "video" || r["role"] == "audio" {
            let ms = r["durationMs"]
                .as_u64()
                .ok_or(Error("invalid_reference_duration"))?;
            need(
                (min_ms..=max_ms).contains(&ms),
                "invalid_reference_duration",
            )?;
            let total = if r["role"] == "audio" {
                &mut audio
            } else {
                &mut video
            };
            *total += ms;
            need(*total <= max_ms, "invalid_reference_duration")?;
        } else {
            need(
                r["durationMs"].is_null() || r["durationMs"] == 0,
                "invalid_reference_duration",
            )?;
        }
    }
    if m["apiPath"] == "/v1/image_to_video" {
        let frames = p["promptImage"]
            .as_array()
            .ok_or(Error("invalid_reference_frames"))?;
        need(
            frames.len() == refs.len() && (refs.len() < 2 || refs[0]["role"] != refs[1]["role"]),
            "invalid_reference_frames",
        )?;
        for frame in frames {
            check_slot(&frame["uri"], refs, s(&frame["position"])?)?;
        }
        return Ok(());
    }
    if clip {
        check_slot(&p["promptVideo"], refs, "video")?;
        need(
            (p["mode"] == "edit") == p.get("duration").is_none(),
            "invalid_reference_duration",
        )?;
        if p["mode"] == "edit" || p["mode"] == "extend" {
            need(
                s(&p["ratio"])?.starts_with("auto_") && p.get("referenceVideos").is_none(),
                "invalid_native_video_format",
            )?;
            need(
                p["mode"] != "extend" || refs.len() == 1,
                "invalid_native_media_references",
            )?;
        }
    }
    let mut count = usize::from(clip);
    for role in ["image", "video", "audio"] {
        if let Some(list) = p.get(field(runway, role)) {
            for entry in list
                .as_array()
                .ok_or(Error("invalid_native_media_references"))?
            {
                check_slot(if runway { &entry["uri"] } else { entry }, refs, role)?;
                count += 1;
            }
        }
    }
    need(
        count == refs.len() && (!pix || count > 0),
        "unbound_native_reference",
    )?;
    need(
        audio == 0
            || refs
                .iter()
                .any(|r| r["role"] == "image" || r["role"] == "video"),
        "audio_needs_visual_reference",
    )
}
