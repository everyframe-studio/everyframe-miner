//! Opt-in Studio contracts. Old model IDs and signed bodies stay unchanged.
mod happywan;
use crate::{
    Error, Result, n, need,
    network::{Http, Request, safe_url},
    protocol::{exact, sha},
    s,
};
use serde_json::{Value, json};
use std::sync::LazyLock;
pub static POLICIES: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../config/studio-video.json"))
        .expect("reviewed Studio contracts")
});
pub fn check(spec: &Value) -> Result<()> {
    exact(spec, &["model", "input"])?;
    let id = s(&spec["model"])?;
    let p = crate::catalog_adapters::policy(id, "studio-video")
        .or_else(|| POLICIES.get(id))
        .ok_or(Error("unsupported_model"))?;
    need(p.is_object(), "unsupported_studio_model")?;
    check_with(spec, p)
}
pub fn check_with(spec: &Value, p: &Value) -> Result<()> {
    exact(spec, &["model", "input"])?;
    let v = &spec["input"];
    let mut fields = vec![
        "prompt",
        "seed",
        "duration",
        "resolution",
        "aspect",
        "references",
        "promptExpansion",
    ];
    if p["negativePrompt"] == true {
        fields.push("negative");
    }
    exact(v, &fields)?;
    if p["negativePrompt"] == true {
        let negative = s(&v["negative"])?;
        need(
            negative.len() <= 150000
                && negative.encode_utf16().count() <= n(&p["maxNegativePrompt"])? as usize,
            "invalid_studio_negative_prompt",
        )?;
    }
    let prompt = s(&v["prompt"])?;
    need(
        !prompt.trim().is_empty()
            && prompt.len() <= 150000
            && prompt.encode_utf16().count() <= n(&p["maxPrompt"])? as usize,
        "invalid_studio_prompt",
    )?;
    need(
        (0..2147483648).contains(&n(&v["seed"])?),
        "invalid_studio_seed",
    )?;
    need(
        (n(&p["min"])?..=n(&p["max"])?).contains(&n(&v["duration"])?)
            && p["durations"]
                .as_array()
                .is_none_or(|a| a.contains(&v["duration"])),
        "invalid_studio_duration",
    )?;
    for (key, policy, code) in [
        ("resolution", "resolutions", "invalid_studio_resolution"),
        ("aspect", "aspects", "invalid_studio_aspect"),
    ] {
        need(
            p[policy].as_array().is_some_and(|a| a.contains(&v[key])),
            code,
        )?;
    }
    need(
        ["balanced", "disabled"].contains(&s(&v["promptExpansion"])?),
        "invalid_prompt_expansion",
    )?;
    let refs = v["references"]
        .as_array()
        .ok_or(Error("invalid_studio_references"))?;
    need(
        refs.len() <= p["maxReferences"].as_u64().unwrap_or(14) as usize,
        "invalid_studio_references",
    )?;
    if p["happyWan"] == true {
        happywan::check(v, p, refs)?;
    }
    if p["seedance20"] == true {
        crate::seedance20::references(refs, s(&p["provider"])?)?;
    }
    let kling45 = matches!(
        (s(&p["provider"])?, s(&p["apiModel"])?),
        ("fal", "kling/v4.5-preview/text-to-video")
            | ("pika", "kling/kling-4.5-preview/text-to-video")
            | ("higgsfield", "kling-video/v4.5-preview/text-to-video")
            | (
                "nanoapi" | "revana" | "vidlab" | "kling",
                "kling-4.5-preview"
            )
    );
    let kling = p["apiModel"] == "kling/v4/text-to-video" || kling45;
    if kling45 {
        // Fal's weighted text limit is ASCII/52000 + other/22000 <= 1.
        // Count Unicode scalar values rather than UTF-8 bytes.
        let units: usize = prompt
            .chars()
            .map(|ch| if ch.is_ascii() { 11 } else { 26 })
            .sum();
        need(units <= 572_000, "invalid_studio_prompt")?;
    }
    let pika = p["provider"] == "pika";
    let reference_duration = p["referenceDurationMs"].as_i64().unwrap_or(15000);
    let mut counts = [0i64; 5];
    let mut durations = [0i64; 5];
    let mut bytes = 0i64;
    for a in refs {
        exact(
            a,
            &[
                "url",
                "sha256",
                "bytes",
                "mime",
                "role",
                "width",
                "height",
                "durationMs",
            ],
        )?;
        let url = s(&a["url"])?;
        need(
            url.len() <= 1000
                && crate::matches(
                    r"https://(api|app)\.everyframe\.studio/(api/)?v1/attachment/att_[A-Za-z0-9_-]+\?t=[A-Za-z0-9_-]{20,100}",
                    &a["url"],
                ),
            "invalid_reference_origin",
        )?;
        need(
            crate::matches("[a-f0-9]{64}", &a["sha256"]),
            "invalid_reference_hash",
        )?;
        let role = s(&a["role"])?;
        let index = ["image", "video", "audio", "first", "last"]
            .iter()
            .position(|r| *r == role)
            .ok_or(Error("invalid_reference_role"))?;
        counts[index] += 1;
        let kind = if index >= 3 { 0 } else { index };
        let mime = s(&a["mime"])?;
        let allowed: &[&str] = match kind {
            0 => &["image/jpeg", "image/png", "image/webp"],
            1 => &["video/mp4", "video/webm", "video/quicktime"],
            _ => &[
                "audio/mpeg",
                "audio/wav",
                "audio/mp4",
                "audio/ogg",
                "audio/webm",
            ],
        };
        need(allowed.contains(&mime), "invalid_reference_mime")?;
        if kling45 && p["provider"] == "kling" {
            need(
                matches!(mime, "image/png" | "image/jpeg"),
                "invalid_reference_mime",
            )?;
            need(n(&a["bytes"])? <= 30_000_000, "invalid_reference_size")?;
        }
        let max = if kling45 && kind == 0 {
            30
        } else if p["seedance20"] == true {
            match kind {
                1 => 200,
                2 => 15,
                _ => 30,
            }
        } else if p["provider"] == "vivix" {
            10
        } else if pika {
            24
        } else {
            match kind {
                1 => 64,
                2 => 20,
                _ => 12,
            }
        } * 1024
            * 1024;
        let size = n(&a["bytes"])?;
        need(size > 0 && size <= max, "invalid_reference_size")?;
        bytes += size;
        for key in ["width", "height"] {
            need(
                (0..=16384).contains(&n(&a[key])?),
                "invalid_reference_metadata",
            )?;
        }
        let duration = n(&a["durationMs"])?;
        if p["provider"] == "nanoapi" && !kling45 && p["happyWan"] != true && role == "first" {
            let (w, h) = s(&v["aspect"])?
                .split_once(':')
                .ok_or(Error("invalid_studio_aspect"))?;
            let w: f64 = w.parse().map_err(|_| Error("invalid_studio_aspect"))?;
            let h: f64 = h.parse().map_err(|_| Error("invalid_studio_aspect"))?;
            let ratio = n(&a["width"])? as f64 * h / (n(&a["height"])? as f64 * w);
            need((ratio - 1.0).abs() <= 0.01, "invalid_reference_aspect")?;
        }
        if (p["provider"] == "nanoapi" || p["provider"] == "kie") && kind == 1 {
            need(duration >= 2000, "invalid_reference_metadata")?;
        }
        if pika {
            let pixels = n(&a["width"])? * n(&a["height"])?;
            need(
                kind == 2 || pixels <= if kind == 1 { 16_000_000 } else { 40_000_000 },
                "invalid_reference_metadata",
            )?;
            need(kind == 0 || duration >= 2000, "invalid_reference_metadata")?;
        }
        need(
            kind == 2 || n(&a["width"])? > 0 && n(&a["height"])? > 0,
            "invalid_reference_metadata",
        )?;
        need(
            if kind == 0 {
                duration == 0
            } else {
                duration > 0
            },
            "invalid_reference_metadata",
        )?;
        need(
            (0..=reference_duration).contains(&duration),
            "invalid_reference_metadata",
        )?;
        if p["requiresVisual"] == true && kind == 2 {
            need(
                mime == "audio/mpeg" && duration >= 3000,
                "invalid_vidu_audio_reference",
            )?;
        }
        if kling {
            let width = n(&a["width"])?;
            let height = n(&a["height"])?;
            let min = if kind == 1 { 700 } else { 300 };
            need(
                width >= min
                    && height >= min
                    && width * 10 >= height * 4
                    && width * 10 <= height * 25,
                "invalid_kling_reference_dimensions",
            )?;
            if kind == 1 {
                need(
                    width <= 4553 && height <= 4553 && duration >= 3000,
                    "invalid_kling_reference_video",
                )?;
            }
        }
        durations[index] += duration;
    }
    if kling {
        need(counts[0] + counts[3] <= 10, "kling_image_reference_limit")?;
        need(
            counts[4] == 0 || counts[0] + counts[1] == 0,
            "kling_end_frame_with_references",
        )?;
    }
    if let Some(max) = p["frameDurationMax"].as_i64() {
        need(
            counts[4] == 0 || n(&v["duration"])? <= max,
            "invalid_omni_frame_duration",
        )?;
    }
    if p["requiresVisual"] == true {
        need(counts[0] + counts[3] > 0, "visual_reference_required")?;
    }
    need(
        bytes <= if pika { 48 } else { 128 } * 1024 * 1024,
        "reference_set_too_large",
    )?;
    need(
        counts[3] <= 1
            && counts[4] <= 1
            && counts[3] + counts[4] <= n(&p["frames"])?
            && (counts[4] == 0 || counts[3] == 1 || (kling45 && p["allowEndOnly"] == true)),
        "invalid_reference_frames",
    )?;
    for (i, kind) in ["image", "video", "audio"].iter().enumerate() {
        need(
            counts[i] <= n(&p["refs"][kind])?,
            "reference_kind_not_supported",
        )?;
    }
    need(
        p["mixed"] == true || counts[..3].iter().sum::<i64>() == 0 || counts[3] + counts[4] == 0,
        "reference_modes_conflict",
    )?;
    if (p["provider"] == "fal" || pika) && counts[2] > 0 {
        need(counts[0] + counts[1] > 0, "audio_needs_visual_reference")?;
    }
    let total_duration = p["referenceTotalDurationMs"]
        .as_i64()
        .unwrap_or(reference_duration);
    need(
        durations[1] <= total_duration && durations[2] <= total_duration,
        "reference_duration_exceeded",
    )?;
    Ok(())
}

/// All source reads are credential-free, redirect-free, size-bounded, and
/// hash checked BEFORE a provider can accept or charge for a generation.
pub fn references(http: &dyn Http, spec: &Value) -> Result<Vec<(Value, Vec<u8>)>> {
    check(spec)?;
    let mut result = vec![];
    for a in spec["input"]["references"].as_array().unwrap() {
        let mut r = Request::get(
            s(&a["url"])?,
            &["api.everyframe.studio", "app.everyframe.studio"],
        );
        safe_url(&r.url, &r.hosts)?;
        r.limit = n(&a["bytes"])? as usize;
        r.timeout = 60;
        let bytes = http.bytes(r)?;
        need(
            bytes.len() == n(&a["bytes"])? as usize && sha(&bytes) == s(&a["sha256"])?,
            "reference_integrity_mismatch",
        )?;
        result.push((a.clone(), bytes));
    }
    Ok(result)
}

/// `urls` preserve original ordering. Vivix URLs are workspace uploads of the
/// verified bytes, other providers receive the immutable Everyframe sources.
pub fn body(spec: &Value, urls: &[String]) -> Result<(String, Value)> {
    check(spec)?;
    let id = s(&spec["model"])?;
    let p = crate::catalog_adapters::policy(id, "studio-video")
        .or_else(|| POLICIES.get(id))
        .ok_or(Error("unsupported_model"))?;
    body_with(spec, p, urls)
}
pub(crate) fn magi_endpoint(refs: &[Value]) -> &'static str {
    if refs.iter().any(|r| r["role"] == "first") {
        "sand/magi-2/image-to-video"
    } else if refs.is_empty() {
        "sand/magi-2/text-to-video"
    } else {
        "sand/magi-2/reference-to-video"
    }
}

pub fn body_with(spec: &Value, p: &Value, urls: &[String]) -> Result<(String, Value)> {
    check_with(spec, p)?;
    let v = &spec["input"];
    let refs = v["references"].as_array().unwrap();
    need(refs.len() == urls.len(), "reference_count_mismatch")?;
    if p["happyWan"] == true {
        return happywan::body(spec, p, refs, urls);
    }
    let mut first = None;
    let mut last = None;
    let mut images = vec![];
    let mut videos = vec![];
    let mut audio = vec![];
    for (a, url) in refs.iter().zip(urls) {
        match s(&a["role"])? {
            "first" => first = Some(url),
            "last" => last = Some(url),
            "image" => images.push(url),
            "video" => videos.push(url),
            "audio" => audio.push(url),
            _ => return Err(Error("invalid_reference_role")),
        }
    }
    let has_refs = !images.is_empty() || !videos.is_empty() || !audio.is_empty();
    let model = s(&p["apiModel"])?;
    let mut b = json!({"prompt":v["prompt"],"duration":v["duration"],"aspect_ratio":v["aspect"],"seed":v["seed"]});
    if matches!(
        (s(&p["provider"])?, model),
        ("pika", "kling/kling-4.5-preview/text-to-video")
            | ("higgsfield", "kling-video/v4.5-preview/text-to-video")
            | (
                "nanoapi" | "revana" | "vidlab" | "kling",
                "kling-4.5-preview"
            )
    ) {
        let guided = first.is_some() || last.is_some();
        let mode = if guided {
            "image-to-video"
        } else {
            "text-to-video"
        };
        let mut input =
            json!({"prompt":v["prompt"], "duration":v["duration"], "resolution":v["resolution"]});
        if !guided {
            input["aspect_ratio"] = v["aspect"].clone();
        }
        if p["provider"] == "kling" {
            let mut settings = json!({"duration":v["duration"],"resolution":v["resolution"]});
            let body = if let Some(frame) = first {
                let mut contents = vec![
                    json!({"type":"prompt","text":v["prompt"]}),
                    json!({"type":"first_frame","url":frame}),
                ];
                if let Some(end) = last {
                    contents.push(json!({"type":"last_frame","url":end}));
                }
                json!({"contents":contents,"settings":settings})
            } else {
                settings["aspect_ratio"] = v["aspect"].clone();
                json!({"prompt":v["prompt"],"settings":settings})
            };
            return Ok((format!("/{mode}/kling-4.5-preview"), body));
        }
        if p["provider"] == "vidlab" {
            input["generate_audio"] = json!(true);
            if let Some(url) = first {
                input["images"] = json!([url]);
            }
            if let Some(url) = last {
                input["end_image"] = json!(url);
            }
            let millis = n(&v["duration"])? * if v["resolution"] == "480p" { 49 } else { 197 };
            return Ok((
                "/v1/generations".into(),
                json!({"model":model,"input":input,"max_cost_usd":millis as f64 / 1000.0}),
            ));
        }
        if p["provider"] == "nanoapi" {
            input["model"] = json!(model);
            input["mode"] = json!(mode.replace('-', "_"));
            if guided {
                input["image_urls"] = json!(first.into_iter().chain(last).collect::<Vec<_>>());
            }
            return Ok(("/v1/tasks".into(), input));
        }
        if let Some(url) = first {
            input["image_url"] = json!(url);
        }
        if let Some(url) = last {
            let field = if p["provider"] == "pika" {
                "last_frame_url"
            } else {
                "end_image_url"
            };
            input[field] = json!(url);
        }
        if p["provider"] == "revana" {
            input["audio"] = json!(true);
            // Revana reserves whole credits, rounding the clip total up once.
            let millis = n(&v["duration"])? * if v["resolution"] == "480p" { 49 } else { 197 };
            return Ok((
                "/v1/generations".into(),
                json!({"model":model,"input":input,"max_cost_usd":((millis + 9) / 10) as f64 / 100.0}),
            ));
        }
        if p["provider"] == "pika" {
            return Ok((format!("/v1/media/kling/kling-4.5-preview/{mode}"), input));
        }
        input["draft"] = json!(v["resolution"] == "480p");
        return Ok((format!("/kling-video/v4.5-preview/{mode}"), input));
    }
    if p["provider"] == "aigateway" {
        need(
            model == "bytedance/seedance-2.5",
            "unsupported_studio_model",
        )?;
        let mut body = json!({"model":model, "prompt":v["prompt"], "duration":v["duration"],
                              "aspect_ratio":v["aspect"], "resolution":v["resolution"], "audio":true});
        if let Some(url) = first {
            body["image_url"] = json!(url);
        }
        return Ok(("/v1/videos/generations".into(), body));
    }
    if matches!(
        (s(&p["provider"])?, model),
        ("wavespeed", "sand-ai/magi-2/text-to-video")
            | ("kie", "magi-2/text-to-video")
            | ("nanoapi", "magi-2.0")
            | ("revana", "magi-2")
    ) {
        return magi_body(s(&p["provider"])?, b, first, last, [images, videos, audio]);
    }
    if p["provider"] == "higgsfield" {
        need(
            model == "sand/magi-2/text-to-video",
            "unsupported_studio_model",
        )?;
        b["resolution"] = v["resolution"].clone();
        b["generate_audio"] = json!(true);
        if let Some(url) = first {
            b["image_url"] = json!(url);
            if let Some(end) = last {
                b["end_image_url"] = json!(end);
            }
        } else if has_refs {
            for (key, urls) in [
                ("image_urls", images),
                ("video_urls", videos),
                ("audio_urls", audio),
            ] {
                if !urls.is_empty() {
                    b[key] = json!(urls);
                }
            }
        }
        return Ok((format!("/{}", magi_endpoint(refs)), b));
    }
    if p["provider"] == "vivix" {
        b.as_object_mut().unwrap().remove("seed");
        match s(&v["resolution"])? {
            "720p" => {}
            "1080p" => b["resolution"] = json!("1080p"),
            "2K" => b["resolution"] = json!("1440p"),
            _ => return Err(Error("invalid_studio_resolution")),
        }
        if let Some(url) = first {
            b["first_frame_image"] = json!(url)
        }
        if let Some(url) = last {
            b["last_frame_image"] = json!(url)
        }
        if !images.is_empty() {
            b["ref_images"] = json!(
                images
                    .iter()
                    .map(|url| json!({"url":url}))
                    .collect::<Vec<_>>()
            )
        }
        if !audio.is_empty() {
            b["ref_audios"] = json!(
                audio
                    .iter()
                    .map(|url| json!({"url":url}))
                    .collect::<Vec<_>>()
            )
        }
        return Ok((
            "/v1/videos/jobs".into(),
            json!({"model":model,"seed":v["seed"],"jobs":[b]}),
        ));
    }
    b["resolution"] = v["resolution"].clone();
    if p["provider"] == "pika" {
        b["rewrite"] = json!(v["promptExpansion"] == "balanced");
        b["output_mode"] = json!("video");
        let mode = if has_refs {
            b["references"] = json!(
                refs.iter()
                    .zip(urls)
                    .map(|(a, url)| json!({"type":a["role"],"url":url}))
                    .collect::<Vec<_>>()
            );
            "reference-to-video"
        } else if first.is_some() || last.is_some() {
            if let Some(url) = first {
                b["image"] = json!(url);
            }
            if let Some(url) = last {
                b["last_frame_image"] = json!(url);
            }
            "image-to-video"
        } else {
            "text-to-video"
        };
        return Ok((format!("/v1/media/pika/pika-h3-flex/{mode}"), b));
    }
    if p["provider"] == "openrouter" {
        b["model"] = json!(model);
        if p["negativePrompt"] == true {
            need(model == "google/veo-3.1", "unsupported_negative_prompt")?;
            b["provider"] = json!({"options":{"google-vertex":{"parameters":{"negativePrompt":v["negative"]}}}});
        }
        if p["seed"] == false {
            b.as_object_mut().unwrap().remove("seed");
        }
        if let Some(audio) = p["generateAudio"].as_bool() {
            b["generate_audio"] = json!(audio);
        }
        if model == "alibaba/wan-3.0" {
            b["generate_audio"] = json!(true);
        }
        if has_refs {
            let mut values = vec![];
            for (kind, list) in [
                ("image_url", images),
                ("video_url", videos),
                ("audio_url", audio),
            ] {
                for url in list {
                    let mut item = json!({"type":kind});
                    item[kind] = json!({"url":url});
                    values.push(item);
                }
            }
            b["input_references"] = json!(values);
        } else if let Some(url) = first {
            let mut frames = vec![
                json!({"type":"image_url","image_url":{"url":url},"frame_type":"first_frame"}),
            ];
            if let Some(url) = last {
                frames.push(
                    json!({"type":"image_url","image_url":{"url":url},"frame_type":"last_frame"}),
                );
            }
            b["frame_images"] = json!(frames);
        }
        if model == "bytedance/seedance-2.0" && v["resolution"] == "4k" {
            b["resolution"] = json!("4K");
        }
        return Ok(("/api/v1/videos".into(), b));
    }
    if p["provider"] == "fal" && p["negativePrompt"] == true {
        need(model == "fal-ai/veo3.1", "unsupported_negative_prompt")?;
        b["negative_prompt"] = v["negative"].clone();
        b["duration"] = json!(format!("{}s", n(&v["duration"])?));
        b["generate_audio"] = json!(true);
        let path = if let Some(first) = first {
            b["aspect_ratio"] = json!("auto");
            if let Some(last) = last {
                b["first_frame_url"] = json!(first);
                b["last_frame_url"] = json!(last);
                "/fal-ai/veo3.1/first-last-frame-to-video"
            } else {
                b["image_url"] = json!(first);
                "/fal-ai/veo3.1/image-to-video"
            }
        } else {
            "/fal-ai/veo3.1"
        };
        return Ok((path.into(), b));
    }
    let omni = [
        "google/gemini-omni-flash/v1.1/text-to-video",
        "google/gemini-omni-flash/v1.2/text-to-video",
    ]
    .contains(&model);
    let heygen = model == "heygen/heygen-video/text-to-video";
    let vidu = model == "fal-ai/vidu/q4/image-to-video";
    if omni || heygen || vidu {
        let app = if vidu {
            "fal-ai/vidu/q4"
        } else {
            model.strip_suffix("/text-to-video").unwrap()
        };
        if omni {
            b.as_object_mut().unwrap().remove("seed");
        }
        if heygen || vidu {
            b["enable_safety_checker"] = json!(true);
        }
        if heygen {
            b["prompt_enhancement"] = json!(if v["promptExpansion"] == "disabled" {
                "disabled"
            } else {
                "turbo"
            });
        }
        if let Some(url) = first {
            b["image_url"] = json!(url);
            if !omni {
                b.as_object_mut().unwrap().remove("aspect_ratio");
            }
        }
        if let Some(url) = last {
            b["end_image_url"] = json!(url);
        }
        if !images.is_empty() {
            b[if omni {
                "image_urls"
            } else {
                "reference_image_urls"
            }] = json!(images);
        }
        if !videos.is_empty() {
            b["reference_video_urls"] = json!(videos);
        }
        if !audio.is_empty() {
            b["reference_audio_urls"] = json!(audio);
        }
        if vidu && has_refs {
            b["audio"] = json!(true);
        }
        let endpoint = if has_refs {
            "reference-to-video"
        } else if first.is_some() {
            "image-to-video"
        } else {
            "text-to-video"
        };
        return Ok((format!("/{app}/{endpoint}"), b));
    }
    let app = model
        .strip_suffix("/text-to-video")
        .ok_or(Error("unsupported_studio_endpoint"))?;
    if app == "kling/v4.5-preview" {
        // No seed, audio switch, reference arrays or image aspect override.
        let mut body =
            json!({"prompt":v["prompt"], "duration":v["duration"], "resolution":v["resolution"]});
        if let Some(url) = first {
            body["start_image_url"] = json!(url);
        }
        if let Some(url) = last {
            body["end_image_url"] = json!(url);
        }
        let endpoint = if first.is_some() || last.is_some() {
            "image-to-video"
        } else {
            body["aspect_ratio"] = v["aspect"].clone();
            "text-to-video"
        };
        return Ok((format!("/{app}/{endpoint}"), body));
    }
    if app == "kling/v4" {
        b.as_object_mut().unwrap().remove("seed");
        if let Some(url) = first {
            b["start_image_url"] = json!(url);
        }
        if let Some(url) = last {
            b["end_image_url"] = json!(url);
        }
        if !images.is_empty() {
            b["image_urls"] = json!(images);
        }
        if !videos.is_empty() {
            b["video_urls"] = json!(videos);
        }
        // I2V follows the source frame; it has no aspect_ratio parameter.
        if first.is_some() && !has_refs {
            b.as_object_mut().unwrap().remove("aspect_ratio");
        }
        let endpoint = if has_refs {
            "reference-to-video"
        } else if first.is_some() {
            "image-to-video"
        } else {
            "text-to-video"
        };
        return Ok((format!("/{app}/{endpoint}"), b));
    }
    let h3 = app.starts_with("minimax/h3-max");
    let wan = app == "alibaba/wan-3.0";
    let seedance = app == "bytedance/seedance-2.5" || app == "bytedance/seedance-2.0";
    if app == "blackforestlabs/flux-3-max" {
        b["generate_audio"] = json!(true);
        // Studio's fast/balanced intent maps to FLUX's documented low effort.
        // FLUX has no disabled reasoning mode; never send H3-only fields.
        b["reasoning_level"] = json!("low");
    }
    if h3 {
        b["resolution"] = json!(s(&v["resolution"])?.to_uppercase());
        b["enable_safety_checker"] = json!(true);
        b["prompt_expansion_mode"] = v["promptExpansion"].clone();
    }
    if wan {
        b["audio"] = json!(true);
    }
    if seedance {
        b["duration"] = json!(n(&v["duration"])?.to_string());
        b["generate_audio"] = json!(true);
        b["bitrate_mode"] = json!("standard");
    }
    if seedance || app.starts_with("xai/") {
        b.as_object_mut().unwrap().remove("seed");
    }
    if let Some(url) = first {
        b[if wan { "start_image_url" } else { "image_url" }] = json!(url);
        if h3 {
            b.as_object_mut().unwrap().remove("aspect_ratio");
        } else {
            b["aspect_ratio"] = json!(if wan { "adaptive" } else { "auto" });
        }
    }
    if let Some(url) = last {
        b["end_image_url"] = json!(url);
    }
    for (key, list) in [
        (
            if seedance {
                "image_urls"
            } else {
                "reference_image_urls"
            },
            images,
        ),
        (
            if seedance {
                "video_urls"
            } else {
                "reference_video_urls"
            },
            videos,
        ),
        (
            if seedance {
                "audio_urls"
            } else {
                "reference_audio_urls"
            },
            audio,
        ),
    ] {
        if !list.is_empty() {
            b[key] = json!(list);
        }
    }
    Ok((
        format!(
            "/{app}/{}",
            if has_refs {
                "reference-to-video"
            } else if first.is_some() {
                "image-to-video"
            } else {
                "text-to-video"
            }
        ),
        b,
    ))
}

fn magi_body(
    provider: &str,
    mut input: Value,
    first: Option<&String>,
    last: Option<&String>,
    media: [Vec<&String>; 3],
) -> Result<(String, Value)> {
    let mode = if first.is_some() {
        "image-to-video"
    } else if media.iter().any(|items| !items.is_empty()) {
        "reference-to-video"
    } else {
        "text-to-video"
    };
    let (first_key, last_key, media_keys) = match provider {
        "wavespeed" => ("image", "last_image", ["images", "videos", "audios"]),
        "kie" => (
            "first_frame_url",
            "last_frame_url",
            [
                "reference_image_urls",
                "reference_video_urls",
                "reference_audio_urls",
            ],
        ),
        "nanoapi" => ("", "", ["image_urls", "video_urls", "audio_urls"]),
        "revana" => (
            "image_url",
            "end_image_url",
            ["image_urls", "video_urls", "audio_urls"],
        ),
        _ => return Err(Error("unsupported_provider")),
    };
    if let Some(first) = first {
        if provider == "nanoapi" {
            input["image_urls"] = json!(std::iter::once(first).chain(last).collect::<Vec<_>>());
        } else {
            input[first_key] = json!(first);
            if let Some(last) = last {
                input[last_key] = json!(last);
            }
        }
    }
    for (key, urls) in media_keys.into_iter().zip(media) {
        if !urls.is_empty() {
            input[key] = json!(urls);
        }
    }
    if provider == "revana" {
        input.as_object_mut().unwrap().remove("seed");
        input["audio"] = json!(true);
        input["resolution"] = json!("1080p");
        let cents = n(&input["duration"])? * 11;
        return Ok((
            "/v1/generations".into(),
            json!({"model":"magi-2","input":input,"max_cost_usd":cents as f64 / 100.0}),
        ));
    }
    input["generate_audio"] = json!(true);
    if provider == "wavespeed" {
        return Ok((format!("/api/v3/sand-ai/magi-2/{mode}"), input));
    }
    input["resolution"] = json!("1080p");
    if provider == "kie" {
        return Ok((
            "/api/v1/jobs/createTask".into(),
            json!({"model":format!("magi-2/{mode}"),"input":input}),
        ));
    }
    input["model"] = json!("magi-2.0");
    input["mode"] = json!(mode.replace('-', "_"));
    Ok(("/v1/tasks".into(), input))
}

pub fn model_registry() -> Value {
    let mut result = serde_json::Map::new();
    for (id, p) in POLICIES.as_object().unwrap() {
        let model = p["apiModel"].as_str().unwrap();
        let app = model.split('/').take(2).collect::<Vec<_>>().join("/");
        result.insert(id.clone(),json!({"provider":p["provider"],"apiModel":model,"app":app,"name":p["name"],"family":"Studio","kind":"video","mime":"video/mp4","params":{},"seed":p["seed"].as_bool().unwrap_or(true),"duration":p["defaultDuration"].as_i64().unwrap_or(5),"resolution":p["resolutions"][0],"aspect":"16:9","dimensions":[],"codecs":["h264","hevc"],"deadlineMs":p["deadlineMs"].as_i64().unwrap_or(480000),"maxPrompt":p["maxPrompt"]}));
    }
    Value::Object(result)
}
