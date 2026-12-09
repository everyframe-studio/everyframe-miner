use crate::{Error, Result, need, protocol::exact, s};
use serde_json::{Value, json};

pub(crate) const ADAPTER: &str = "pika-happywan";

pub(crate) fn check(input: &Value, model: &Value, references: &[Value]) -> Result<()> {
    let mode = s(&model["apiModel"])?
        .rsplit('/')
        .next()
        .ok_or(Error("unsupported_model"))?;
    let parameters = &input["parameters"];
    let keys: Vec<_> = model["params"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    exact(parameters, &keys)?;
    let capabilities = &model["nativeCapabilities"];
    need(
        capabilities["resolutions"]
            .as_array()
            .unwrap()
            .contains(&parameters["resolution"])
            && parameters["audio"].is_boolean()
            && (mode == "video-to-video"
                || parameters["duration"]
                    .as_u64()
                    .is_some_and(|d| (2..=45).contains(&d)))
            && (!keys.contains(&"aspect_ratio")
                || capabilities["aspects"]
                    .as_array()
                    .unwrap()
                    .contains(&parameters["aspect_ratio"])),
        "invalid_native_video_format",
    )?;
    let mut counts = [0; 5];
    let mut video_ms = 0;
    let mut audio_ms = 0;
    for reference in references {
        let role = s(&reference["role"])?;
        let index = match role {
            "first" => 0,
            "last" => 1,
            "image" => 2,
            "video" => 3,
            "audio" => 4,
            _ => return Err(Error("invalid_reference_role")),
        };
        counts[index] += 1;
        if index < 3 {
            need(
                reference["bytes"]
                    .as_u64()
                    .is_some_and(|bytes| bytes <= 30_000_000),
                "invalid_reference_size",
            )?;
        }
        if index >= 3 {
            let duration = reference["durationMs"]
                .as_u64()
                .filter(|ms| (2000..=45000).contains(ms))
                .ok_or(Error("invalid_reference_duration"))?;
            let limit = if role == "video" {
                100_000_000
            } else {
                15_000_000
            };
            need(
                reference["bytes"]
                    .as_u64()
                    .is_some_and(|bytes| bytes <= limit),
                "invalid_reference_size",
            )?;
            if role == "video" {
                video_ms += duration;
            } else {
                audio_ms += duration;
            }
        }
        if role != "audio" {
            need(
                ["width", "height"].iter().all(|key| {
                    reference[*key]
                        .as_u64()
                        .is_some_and(|n| (1..=8192).contains(&n))
                }),
                "invalid_reference_dimensions",
            )?;
        }
    }
    let source = matches!(mode, "video-to-video" | "video-extension");
    let omni = mode == "reference-to-video" || source;
    let frames = mode == "image-to-video";
    let [first, last, images, videos, audio] = counts;
    need(
        first <= usize::from(frames)
            && last <= usize::from(frames)
            && (!frames || first + last > 0)
            && images <= if omni { 50 } else { 0 }
            && videos <= if omni { 10 } else { 0 }
            && audio <= if omni { 10 } else { 0 }
            && (!omni || !references.is_empty())
            && (!source || videos > 0),
        "invalid_native_media_references",
    )?;
    need(
        video_ms <= 45000 && audio_ms <= 45000,
        "reference_duration_exceeded",
    )
}

pub(crate) fn body(spec: &Value, model: &Value, urls: &[String]) -> Result<(String, Value)> {
    let input = &spec["input"];
    let references = input["references"].as_array().unwrap();
    need(references.len() == urls.len(), "reference_count_mismatch")?;
    let mode = s(&model["apiModel"])?.rsplit('/').next().unwrap();
    let mut body = input["parameters"].clone();
    body["prompt"] = input["prompt"].clone();
    if let Some(ratio) = body.as_object_mut().unwrap().remove("aspect_ratio") {
        body["ratio"] = ratio;
    }
    let groups = |role| {
        references
            .iter()
            .zip(urls)
            .filter_map(move |(reference, url)| (reference["role"] == role).then_some(url))
            .collect::<Vec<_>>()
    };
    for (role, key) in [("first", "first_frame_url"), ("last", "last_frame_url")] {
        if let Some(url) = groups(role).first() {
            body[key] = json!(url);
        }
    }
    let mut videos = groups("video");
    if matches!(mode, "video-to-video" | "video-extension") {
        body["video_url"] = json!(videos.remove(0));
    }
    for (key, values) in [
        ("reference_image_urls", groups("image")),
        ("reference_video_urls", videos),
        ("reference_audio_urls", groups("audio")),
    ] {
        if !values.is_empty() {
            body[key] = json!(values);
        }
    }
    Ok((s(&model["apiPath"])?.to_owned(), body))
}
