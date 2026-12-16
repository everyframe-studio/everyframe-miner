use everyframe_miner::{models, native_media, protocol::digest, studio_video};
use serde_json::{Value, json};

fn examples() -> Vec<Value> {
    serde_json::from_str(include_str!("fixtures/provider-video-contracts.json")).unwrap()
}

#[test]
fn signed_requests_and_normalized_provider_bodies_match_the_coordinator() {
    for row in examples() {
        let id = row["model"].as_str().unwrap();
        let value = models::spec(&row["request"]).unwrap_or_else(|e| panic!("{id}: {e:?}"));
        assert_eq!(value, row["spec"], "{id}");
        assert_eq!(digest(&value).unwrap(), row["hash"], "{id}");
        models::check(&value).unwrap_or_else(|e| panic!("{id}: {e:?}"));
        let urls: Vec<String> = value["input"]["references"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["url"].as_str().unwrap().to_owned())
            .collect();
        if id == "studio/kling/kling-4.5-preview" {
            let (path, body) = studio_video::body(&value, &urls).unwrap();
            assert_eq!(body["settings"]["duration"], value["input"]["duration"]);
            assert_eq!(body["settings"]["resolution"], value["input"]["resolution"]);
            if urls.is_empty() {
                assert_eq!(path, "/text-to-video/kling-4.5-preview");
                assert_eq!(body["settings"]["aspect_ratio"], "16:9");
                assert_eq!(body["prompt"], value["input"]["prompt"]);
            } else {
                assert_eq!(path, "/image-to-video/kling-4.5-preview");
                assert_eq!(
                    body["contents"][0],
                    json!({"type":"prompt","text":value["input"]["prompt"]})
                );
                assert_eq!(
                    body["contents"][1],
                    json!({"type":"first_frame","url":urls[1]})
                );
                assert_eq!(
                    body["contents"][2],
                    json!({"type":"last_frame","url":urls[0]})
                );
                assert!(body["settings"].get("aspect_ratio").is_none());
                let mut bad = value.clone();
                bad["input"]["references"][1]["mime"] = json!("image/webp");
                assert!(models::check(&bad).is_err());
            }
        } else if id == "studio/vidlab/kling-4.5-preview" {
            let (path, body) = studio_video::body(&value, &urls).unwrap();
            assert_eq!(path, "/v1/generations");
            assert_eq!(body["model"], "kling-4.5-preview");
            assert_eq!(body["input"]["generate_audio"], true);
            assert_eq!(body["max_cost_usd"], json!(0.985));
            if urls.is_empty() {
                assert_eq!(body["input"]["aspect_ratio"], "16:9");
            } else {
                assert_eq!(body["input"]["images"], json!([urls[1]]));
                assert_eq!(body["input"]["end_image"], urls[0]);
                assert!(body["input"].get("aspect_ratio").is_none());
            }
        } else {
            let (path, body) =
                native_media::body(&value, &urls).unwrap_or_else(|e| panic!("{id}: {e:?}"));
            assert_eq!(path, row["apiPath"], "{id}");
            assert_eq!(body, row["body"], "{id}");
            assert!(!body.to_string().contains("@reference:"), "{id}");
            let mut invalid = value.clone();
            invalid["input"]["parameters"]["callback"] = json!("https://example.org/invalid");
            assert!(models::check(&invalid).is_err(), "{id}");
        }
        if !urls.is_empty() {
            let mut invalid = value.clone();
            invalid["input"]["references"][0]["url"] = json!("https://example.org/invalid");
            assert!(models::check(&invalid).is_err(), "{id}");
        }
    }
}

#[test]
fn reject_unsupported_kling_frames_and_unpriced_transform_modes() {
    let mut cases = 0;
    for row in examples() {
        let mut v = row["spec"].clone();
        match row["model"].as_str().unwrap() {
            "direct/replicate/kling-4.5-preview" if v["input"]["references"][0].is_object() => {
                let mut missing = v.clone();
                missing["input"]["parameters"]
                    .as_object_mut()
                    .unwrap()
                    .remove("start_image");
                assert!(models::check(&missing).is_err());
                v["input"]["references"][0]["width"] = json!(299);
            }
            "studio/native/runway/kling_4_5-image-to-video" => {
                v["input"]["parameters"]["draft"] =
                    json!(v["input"]["parameters"]["draft"] != true);
            }
            "direct/replicate/happywan-prime"
                if v["input"]["parameters"]["task_type"] == "reference" =>
            {
                v["input"]["parameters"]["task_type"] = json!("auto");
            }
            "studio/wavespeed/alibaba/happywan-prime/video-extend" => {
                v["input"]["parameters"]["direction"] = json!("both");
                v["input"]["parameters"]["duration"] = json!(45);
            }
            _ => continue,
        }
        assert!(models::check(&v).is_err(), "{}", row["model"]);
        cases += 1;
    }
    assert!(cases >= 4);
}

#[test]
fn kie_owned_references_and_billable_duration_are_locked() {
    let mut cases = 0;
    for row in examples() {
        let v = &row["spec"];
        let id = row["model"].as_str().unwrap();
        if !id.starts_with("studio/native/kie/") {
            continue;
        }
        let mut bad = v.clone();
        bad["input"]["parameters"]["duration"] = json!(0);
        assert!(models::check(&bad).is_err());
        let refs = v["input"]["references"].as_array().unwrap();
        let mut injected = v.clone();
        injected["input"]["parameters"]["first_frame_url"] = json!("https://example.org/input.png");
        assert!(models::check(&injected).is_err());
        if let Some(i) = refs.iter().position(|r| r["role"] == "video") {
            let mut short = v.clone();
            short["input"]["references"][i]["durationMs"] = json!(1999);
            assert!(models::check(&short).is_err());
            let mut detached = v.clone();
            detached["input"]["references"][i]["role"] = json!("image");
            assert!(models::check(&detached).is_err());
        }
        if v["input"]["parameters"]["reference_task_type"] == "edit" {
            let mut wrong = v.clone();
            wrong["input"]["parameters"]["duration"] = json!(5);
            assert!(models::check(&wrong).is_err());
        }
        if id.ends_with("image-to-video") {
            let mut bad_role = v.clone();
            bad_role["input"]["parameters"]["first_frame_url"] = json!("@reference:0");
            bad_role["input"]["references"][0]["role"] = json!("last");
            assert!(models::check(&bad_role).is_err());
        }
        cases += 1;
    }
    assert_eq!(cases, 13);
}
