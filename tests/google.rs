use everyframe_miner::{
    Error, Result, google, models,
    network::{Http, Request},
    protocol,
    providers::{Provider, Router},
};
use serde_json::{Value, json};
use std::cell::RefCell;

fn fixtures() -> Vec<Value> {
    serde_json::from_str(include_str!("fixtures/google-wire.json")).unwrap()
}

#[test]
fn google_contracts_match_coordinator_wire_fixtures_and_reject_extra_options() {
    let rows = fixtures();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let spec = &row["spec"];
        let m = models::info(spec["model"].as_str().unwrap()).unwrap();
        models::check(spec).unwrap();
        assert_eq!(protocol::digest(spec).unwrap(), row["hash"]);
        assert_eq!(google::body(spec, m).unwrap(), row["body"]);
        assert_eq!(
            row["body"]["background"],
            everyframe_miner::google_settings::CAPS[spec["model"].as_str().unwrap()]["speech"]
                != true
        );
        assert_eq!(row["body"]["store"], true);
        assert!(row["body"].get("tools").is_none());
        for key in ["tools", "endpoint", "previous_interaction_id"] {
            let mut changed = spec.clone();
            changed["input"][key] = json!("untrusted");
            assert!(models::check(&changed).is_err());
        }
        let mut changed = spec.clone();
        changed["input"]["generation_config"]["max_output_tokens"] = json!(
            everyframe_miner::google_settings::CAPS[spec["model"].as_str().unwrap()]["outputTokens"]
                .as_i64()
                .unwrap() + 1
        );
        assert!(models::check(&changed).is_err());
    }
}

struct Api {
    spec: Value,
    calls: RefCell<Vec<Request>>,
    fail: bool,
}
impl Http for Api {
    fn bytes(&self, r: Request) -> Result<Vec<u8>> {
        assert!(r.url.starts_with(google::ORIGIN));
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| k == "x-goog-api-key" && v == "synthetic-key")
        );
        let m = models::info(self.spec["model"].as_str().unwrap())?;
        let d = if r.method == "POST" {
            assert_eq!(r.url, format!("{}/v1beta/interactions", google::ORIGIN));
            let body: Value = serde_json::from_slice(r.body.as_ref().unwrap()).unwrap();
            if m["kind"] == "image" {
                // The live Gemini endpoint rejects explicit image delivery.
                assert!(body["response_format"].get("delivery").is_none());
            }
            self.calls.borrow_mut().push(r);
            if self.fail {
                return Err(Error("request_timeout"));
            }
            return Ok(
                json!({"id":"v1_test","status":"in_progress","model":m["apiModel"]})
                    .to_string()
                    .into_bytes(),
            );
        } else {
            json!({"id":"v1_test","status":"completed","model":m["apiModel"],"steps":[{"type":"model_output","content":[{"type":m["kind"],"mime_type":m["mime"],"data":"dGVzdA=="}]}]})
        };
        assert!(r.url.ends_with("/v1beta/interactions/v1_test"));
        self.calls.borrow_mut().push(r);
        Ok(d.to_string().into_bytes())
    }
}

#[test]
fn google_image_delivery_is_normalized_only_on_the_wire() {
    for id in [
        "direct/google/nano-banana-2.1",
        "direct/google/nano-banana-2-lite",
        "direct/google/nano-banana-2",
        "direct/google/nano-banana-pro",
    ] {
        let spec = models::spec(&json!({
            "model":id,"prompt":"A blue paper butterfly", "aspect":"16:9",
            "resolution":"1k","seed":42
        }))
        .unwrap();
        let original = spec.clone();
        let hash = protocol::digest(&spec).unwrap();
        let reference = google::reference(&spec, "existing_interaction").unwrap();
        let model = models::info(id).unwrap();
        let body = google::body(&spec, model).unwrap();
        assert_eq!(
            body["response_format"],
            json!({
                "type":"image","image_size":"1K","aspect_ratio":"16:9",
                "mime_type":"image/jpeg"
            })
        );
        assert_eq!(body["background"], true);
        assert_eq!(body["store"], true);
        assert_eq!(body["generation_config"]["seed"], 42);
        assert_eq!(spec, original);
        assert_eq!(protocol::digest(&spec).unwrap(), hash);
        assert_eq!(
            google::reference_id(&spec, &reference).unwrap(),
            "existing_interaction"
        );

        let mut absent = spec.clone();
        absent["input"]["response_format"]
            .as_object_mut()
            .unwrap()
            .remove("delivery");
        assert_eq!(google::body(&absent, model).unwrap(), body);

        // URI has different semantics; never silently convert it to inline.
        let mut uri = spec.clone();
        uri["input"]["response_format"]["delivery"] = json!("uri");
        assert_eq!(
            google::body(&uri, model).unwrap()["response_format"]["delivery"],
            "uri"
        );

        let mut combined = spec.clone();
        let image = combined["input"]["response_format"].clone();
        combined["input"]["response_format"] = json!([
            {"type":"text","mime_type":"text/plain"}, image
        ]);
        let body = google::body(&combined, model).unwrap();
        assert_eq!(
            body["response_format"][0],
            combined["input"]["response_format"][0]
        );
        assert!(body["response_format"][1].get("delivery").is_none());
        assert_eq!(
            combined["input"]["response_format"][1]["delivery"],
            "inline"
        );
    }
}
#[test]
fn google_restarts_resume_reads_and_bind_the_same_model_and_input() {
    for row in fixtures() {
        let spec = &row["spec"];
        let api = Api {
            spec: spec.clone(),
            calls: RefCell::new(vec![]),
            fail: false,
        };
        let mut router = Router::new(&api, json!({"GEMINI_API_KEY":"synthetic-key"}));
        let id = router
            .submit_before(spec, everyframe_miner::now() + 60000)
            .unwrap();
        assert!(id.len() <= 150);
        let mut restarted = Router::new(&api, json!({"GEMINI_API_KEY":"synthetic-key"}));
        assert_eq!(restarted.poll(&id, spec).unwrap(), "COMPLETED");
        let out = restarted.result(&id, spec).unwrap();
        assert_eq!(out.media, b"test");
        assert_eq!(out.response_hash.len(), 64);
        let mut changed = spec.clone();
        changed["input"]["prompt"] = json!("another input");
        let count = api.calls.borrow().len();
        assert!(restarted.poll(&id, &changed).is_err());
        assert!(restarted.poll("google_ix_../secret", spec).is_err());
        assert_eq!(count, api.calls.borrow().len());
        assert_eq!(
            api.calls
                .borrow()
                .iter()
                .filter(|r| r.method == "POST")
                .count(),
            1
        );
    }
}
#[test]
fn ambiguous_google_submission_is_never_replayed() {
    let spec = &fixtures()[0]["spec"];
    let api = Api {
        spec: spec.clone(),
        calls: RefCell::new(vec![]),
        fail: true,
    };
    let mut router = Router::new(&api, json!({"GEMINI_API_KEY":"synthetic-key"}));
    assert_eq!(
        router.submit_before(spec, 0).unwrap_err().0,
        "submission_deadline_elapsed"
    );
    assert!(api.calls.borrow().is_empty());
    let e = router
        .submit_before(spec, everyframe_miner::now() + 60000)
        .unwrap_err();
    assert_eq!(e.0, "request_timeout");
    assert_eq!(everyframe_miner::submission::rejected(e.0), None);
    assert_eq!(api.calls.borrow().len(), 1);
}
#[test]
fn google_outputs_and_downloads_fail_closed() {
    let row = &fixtures()[1];
    let m = models::info(row["spec"]["model"].as_str().unwrap()).unwrap();
    let block = json!({"type":"image","mime_type":"image/jpeg","data":"dGVzdA=="});
    let mut d = json!({"id":"v1_test","model":m["apiModel"],"status":"completed","steps":[{"type":"user_input","content":[block.clone()]},{"type":"model_output","content":[block.clone()]}]});
    assert_eq!(
        google::inline(google::media(&d, m).unwrap()).unwrap(),
        b"test"
    );
    d["steps"][1]["content"]
        .as_array_mut()
        .unwrap()
        .push(block.clone());
    assert!(google::media(&d, m).is_err());
    for uri in [
        "https://evil.invalid/out",
        "https://generativelanguage.googleapis.com/admin",
        "https://generativelanguage.googleapis.com/v1beta/files/x:download?alt=media&key=leak",
    ] {
        assert!(google::download_url(&json!({"uri":uri})).is_err());
    }
    assert!(google::download_url(&json!({"uri":"https://generativelanguage.googleapis.com/v1beta/files/x:download?alt=media"})).is_ok());
    assert!(google::inline(&json!({"data":"not base64!!!"})).is_err());
    for state in [
        "failed",
        "cancelled",
        "incomplete",
        "requires_action",
        "requires_continuation",
    ] {
        assert_eq!(google::state(&json!({"status":state})).unwrap(), "FAILED");
    }
    assert!(google::state(&json!({"status":"invented"})).is_err());
    assert!(google::interaction_id(&d, m, Some("other")).is_err());
}

#[test]
fn google_catalog_is_read_only_paginated_and_account_scoped() {
    struct Catalog(RefCell<usize>);
    impl Http for Catalog {
        fn bytes(&self, r: Request) -> Result<Vec<u8>> {
            assert_eq!(r.method, "GET");
            assert!(r.body.is_none());
            assert!(r.url.starts_with(google::ORIGIN));
            *self.0.borrow_mut() += 1;
            Ok(if r.url.contains("pageToken=page2") {
                json!({"models":[{"name":"models/lyria-3.5"}]})
            } else {
                json!({"models":[{"name":"models/gemini-nano-banana-2.1"}],"nextPageToken":"page2"})
            }
            .to_string()
            .into_bytes())
        }
    }
    let api = Catalog(RefCell::new(0));
    let mut router = Router::new(&api, json!({"GEMINI_API_KEY":"synthetic-key"}));
    let rows = router.refresh_availability(1000).unwrap();
    assert_eq!(*api.0.borrow(), 2);
    assert!(
        router
            .models()
            .contains(&"direct/google/nano-banana-2.1".to_string())
    );
    assert!(
        router
            .models()
            .contains(&"direct/google/lyria-3.5".to_string())
    );
    assert!(
        !router
            .models()
            .contains(&"direct/google/gemini-omni-flash".to_string())
    );
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .any(|r| r["model"] == "direct/google/gemini-omni-flash"
                && r["status"] == "access_denied")
    );
}

#[test]
fn flexible_google_options_match_coordinator_and_provider_wire() {
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/google-flexible.json")).unwrap();
    assert_eq!(rows.len(), 11);
    for row in rows {
        let spec = models::spec(&row["request"]).unwrap();
        assert_eq!(spec, row["spec"]);
        assert_eq!(protocol::digest(&spec).unwrap(), row["hash"]);
        let model = models::info(spec["model"].as_str().unwrap()).unwrap();
        assert_eq!(
            google::body_with_references(&spec, model, row["uploaded"].as_array().unwrap())
                .unwrap(),
            row["body"]
        );
    }
}

#[test]
fn google_native_formats_and_provider_limits_are_not_preset_limits() {
    use everyframe_miner::google_settings::CAPS;
    for (id, caps) in CAPS.as_object().unwrap() {
        if let Some(sizes) = caps["resolutions"].as_array() {
            for size in sizes {
                for aspect in caps["aspects"].as_array().unwrap() {
                    // 8K exists only where Google's 16,384 px side limit allows it.
                    if caps["strictDimensions"] == true
                        && !caps["dimensions"][aspect.as_str().unwrap()][size.as_str().unwrap()]
                            .is_array()
                    {
                        assert!(models::spec(&json!({"model":id,"prompt":"scene","resolution":size,"aspect":aspect})).is_err());
                        continue;
                    }
                    models::spec(
                        &json!({"model":id,"prompt":"scene","resolution":size,"aspect":aspect}),
                    )
                    .unwrap();
                }
            }
        }
        if let Some(formats) = caps["formats"].as_array() {
            for mime in formats {
                models::spec(&json!({"model":id,"prompt":"scene","options":{"response_format":{"mime_type":mime}}})).unwrap();
            }
        }
        let spec = models::spec(&json!({"model":id,"prompt":"scene"})).unwrap();
        let budget = spec["input"]["generation_config"].get("max_output_tokens");
        if id == "direct/google/gemini-omni-1.2-flash" {
            assert_eq!(budget, Some(&json!(5 * 5792 + 1024)));
        } else {
            assert!(budget.is_none(), "{id}");
        }
        let mut invalid = spec;
        invalid["input"]["response_format"]["delivery"] = json!("external");
        assert!(models::check(&invalid).is_err());
    }
    let s = models::spec(&json!({"model":"direct/google/gemini-3.8-flash-tts","prompt":"hello","options":{"generation_config":{"structured_speech_config":[{"voice":"Puck"}]}}})).unwrap();
    assert!(
        s["input"]["generation_config"]
            .get("speech_config")
            .is_none()
    );
}

#[test]
fn google_reference_uploads_verify_bytes_before_generation() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use sha2::{Digest, Sha256};
    struct References {
        calls: RefCell<Vec<Request>>,
        tampered: bool,
        metadata: Value,
    }
    impl Http for References {
        fn bytes(&self, req: Request) -> Result<Vec<u8>> {
            let result = if req.url.starts_with("https://api.everyframe.studio/") {
                assert!(req.headers.is_empty());
                if self.tampered {
                    b"tampered".to_vec()
                } else {
                    b"reference".to_vec()
                }
            } else if req.url.contains("/upload/") {
                assert!(
                    req.body
                        .as_ref()
                        .unwrap()
                        .windows(9)
                        .any(|v| v == b"reference")
                );
                assert!(
                    req.headers
                        .iter()
                        .any(|(k, v)| k == "x-goog-api-key" && v == "synthetic-key")
                );
                let mut file = json!({"state":"ACTIVE","name":"files/ref1","uri":"https://generativelanguage.googleapis.com/v1beta/files/ref1","mimeType":"image/jpeg","sizeBytes":"9"});
                file.as_object_mut()
                    .unwrap()
                    .extend(self.metadata.as_object().unwrap().clone());
                json!({"file":file}).to_string().into_bytes()
            } else {
                let body: Value = serde_json::from_slice(req.body.as_ref().unwrap()).unwrap();
                assert_eq!(body["input"][0]["content"][0]["type"], "image");
                assert_eq!(body["input"][0]["content"][1]["type"], "image");
                json!({"id":"v1_ref","status":"in_progress","model":"gemini-omni-1.1-flash"})
                    .to_string()
                    .into_bytes()
            };
            self.calls.borrow_mut().push(req);
            Ok(result)
        }
    }
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/google-flexible.json")).unwrap();
    let digest = Sha256::digest(b"reference");
    for (tampered, metadata, error) in [
        (false, json!({"sha256Hash":STANDARD.encode(digest)}), None),
        (
            false,
            json!({"sha256Hash":STANDARD.encode(hex::encode(digest))}),
            None,
        ),
        (
            false,
            json!({"mimeType":"image/png"}),
            Some("google_file_mime_mismatch"),
        ),
        (
            false,
            json!({"sizeBytes":"8"}),
            Some("google_file_size_mismatch"),
        ),
        (
            false,
            json!({"sha256Hash":STANDARD.encode(Sha256::digest(b"incorrect"))}),
            Some("google_file_sha256_mismatch"),
        ),
        (
            false,
            json!({"sha256Hash":STANDARD.encode("0".repeat(64))}),
            Some("google_file_sha256_mismatch"),
        ),
        (
            false,
            json!({"sha256Hash":"malformed"}),
            Some("google_file_sha256_mismatch"),
        ),
        (true, json!({}), Some("reference_integrity_mismatch")),
    ] {
        let http = References {
            calls: RefCell::new(vec![]),
            tampered,
            metadata,
        };
        let mut router = Router::new(&http, json!({"GEMINI_API_KEY":"synthetic-key"}));
        let result = router.submit_before(&rows[0]["spec"], everyframe_miner::now() + 60000);
        if let Some(error) = error {
            assert_eq!(result.unwrap_err().0, error);
            assert_eq!(
                everyframe_miner::submission::rejected(error),
                Some("provider_invalid_request")
            );
            assert!(
                !http
                    .calls
                    .borrow()
                    .iter()
                    .any(|r| r.url.ends_with("/interactions"))
            );
            assert_eq!(
                http.calls
                    .borrow()
                    .iter()
                    .filter(|r| r.method == "POST")
                    .count(),
                usize::from(!tampered)
            );
        } else {
            assert!(result.unwrap().starts_with("google_ix_"));
        }
    }
}

const EXTENDED: &str = "direct/google/nano-banana-3-extended";
fn picture() -> Value {
    json!({"url":"https://app.everyframe.studio/api/v1/attachment/att_abc?t=aaaaaaaaaaaaaaaaaaaaaaaa","sha256":"a".repeat(64),
        "bytes":1000,"mime":"image/png","role":"image","width":1024,"height":1024,"durationMs":0,"frameCount":0})
}

#[test]
fn nano_banana_3_extended_takes_png_transparency_and_8k_and_the_plain_contract_does_not() {
    let png = json!({"response_format":{"mime_type":"image/png","background":"transparent"}});
    let spec = models::spec(&json!({"model":EXTENDED,"prompt":"a glass bottle","resolution":"2K","aspect":"1:1","options":png})).unwrap();
    assert_eq!(
        spec["input"]["response_format"],
        json!({"type":"image","image_size":"2K","aspect_ratio":"1:1","mime_type":"image/png","delivery":"inline","background":"transparent"})
    );
    let model = models::info(EXTENDED).unwrap();
    let body = google::body(&spec, model).unwrap();
    assert_eq!(body["model"], "gemini-nano-banana-3");
    assert_eq!(body["response_format"]["background"], "transparent");
    assert_eq!(body["response_format"]["mime_type"], "image/png");
    assert!(body["response_format"].get("delivery").is_none());
    // The output is checked against the format the job asked for.
    assert_eq!(
        google::output_model(&spec, model).unwrap()["mime"],
        "image/png"
    );
    let plain = models::spec(&json!({"model":EXTENDED,"prompt":"a glass bottle"})).unwrap();
    assert_eq!(
        google::output_model(&plain, model).unwrap()["mime"],
        "image/jpeg"
    );
    models::spec(&json!({"model":EXTENDED,"prompt":"a harbour","resolution":"8K","aspect":"16:9"}))
        .unwrap();
    // Google refuses a transparent JPEG, so the worker never sends one.
    for options in [
        json!({"response_format":{"background":"transparent"}}),
        json!({"response_format":{"background":"transparent","mime_type":"image/jpeg"}}),
        json!({"response_format":{"background":"checkerboard","mime_type":"image/png"}}),
        json!({"response_format":{"mime_type":"image/webp"}}),
        json!({"generation_config":{"image_config":{"task":"svg_layering"}}}),
        json!({"generation_config":{"image_config":{"task":"upscale","scale":2}}}),
    ] {
        assert!(
            models::spec(&json!({"model":EXTENDED,"prompt":"a glass bottle","options":options}))
                .is_err(),
            "{options}"
        );
    }
    // The contract already in service keeps its exact limits.
    for request in [
        json!({"model":"direct/google/nano-banana-3","prompt":"x","options":png}),
        json!({"model":"direct/google/nano-banana-3","prompt":"x","options":{"response_format":{"mime_type":"image/png"}}}),
        json!({"model":"direct/google/nano-banana-3","prompt":"x","resolution":"8K"}),
        json!({"model":"direct/google/nano-banana-3","prompt":"x","references":[picture()],"options":{"generation_config":{"image_config":{"task":"upscale"}}}}),
    ] {
        assert!(models::spec(&request).is_err(), "{request}");
    }
}

#[test]
fn nano_banana_3_upscale_sends_the_picture_alone() {
    let request = |options: Value, references: Value| json!({"model":EXTENDED,"prompt":"Upscale.","aspect":"auto","resolution":"8K","references":references,"options":options});
    let task = json!({"generation_config":{"image_config":{"task":"upscale"}},"response_format":{"mime_type":"image/png"}});
    let spec = models::spec(&request(task.clone(), json!([picture()]))).unwrap();
    assert_eq!(
        spec["input"]["response_format"],
        json!({"type":"image","image_size":"8K","mime_type":"image/png","delivery":"inline"})
    );
    let uploaded = json!({"type":"image","mime_type":"image/png","data":"AAAA"});
    let body = google::body_with_references(
        &spec,
        models::info(EXTENDED).unwrap(),
        std::slice::from_ref(&uploaded),
    )
    .unwrap();
    assert_eq!(
        body["input"],
        json!([{"type":"user_input","content":[uploaded]}]),
        "no text part"
    );
    assert_eq!(
        body["generation_config"],
        json!({"image_config":{"task":"upscale"}})
    );
    assert!(body["response_format"].get("aspect_ratio").is_none());
    // One picture, no aspect ratio, no other settings.
    assert!(models::spec(&request(task.clone(), json!([]))).is_err());
    assert!(models::spec(&request(task.clone(), json!([picture(), picture()]))).is_err());
    let mut fixed = request(task.clone(), json!([picture()]));
    fixed["aspect"] = json!("16:9");
    assert!(models::spec(&fixed).is_err());
    for extra in [
        json!({"generation_config":{"image_config":{"task":"upscale"},"thinking_level":"high"}}),
        json!({"generation_config":{"image_config":{"task":"upscale"}},"tools":[{"type":"google_search"}]}),
        json!({"generation_config":{"image_config":{"task":"upscale"}},"response_format":{"background":"opaque"}}),
    ] {
        assert!(
            models::spec(&request(extra.clone(), json!([picture()]))).is_err(),
            "{extra}"
        );
    }
}

#[test]
fn nano_banana_3_layers_come_back_as_one_bundle_of_pngs() {
    let options = json!({"response_format":{"mime_type":"image/png"},"generation_config":{"thinking_level":"high"}});
    let spec = models::spec(&json!({"model":EXTENDED,"prompt":"Decompose this image into 3 separate full-canvas registered layers.","resolution":"2K","aspect":"1:1","references":[picture()],"options":options})).unwrap();
    let model = google::output_model(&spec, models::info(EXTENDED).unwrap()).unwrap();
    let layer = |data: &str| json!({"type":"image","mime_type":"image/png","data":data});
    let done = |content: Vec<Value>| {
        json!({"id":"v1_abc","model":"gemini-nano-banana-3","status":"completed","steps":[
        {"type":"thought","summary":[]},{"type":"model_output","content":content}]})
    };
    let three = done(vec![
        layer("AAAA"),
        json!({"type":"text","text":"Three layers."}),
        layer("BBBB"),
        layer("CCCC"),
    ]);
    let blocks = google::media_blocks(&three, &model).unwrap();
    assert_eq!(
        blocks
            .iter()
            .map(|b| b["data"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["AAAA", "BBBB", "CCCC"],
        "z-order kept"
    );
    // A JPEG where PNG was asked for is not accepted as a layer.
    let mixed = done(vec![
        layer("AAAA"),
        json!({"type":"image","mime_type":"image/jpeg","data":"BBBB"}),
    ]);
    assert!(google::media_blocks(&mixed, &model).is_err());
}

#[test]
fn nano_banana_3_extended_specs_and_bodies_match_the_coordinator() {
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/google-nano-banana-3-extended.json")).unwrap();
    assert_eq!(rows.len(), 4);
    for row in rows {
        let spec = models::spec(&row["request"]).unwrap();
        assert_eq!(spec, row["spec"]);
        assert_eq!(protocol::digest(&spec).unwrap(), row["hash"]);
        let model = models::info(EXTENDED).unwrap();
        // The coordinator's vector has no uploaded pictures; the worker adds them first.
        let uploaded: Vec<Value> = spec["input"]["references"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|_| json!({"type":"image","mime_type":"image/png","data":"AAAA"}))
                    .collect()
            })
            .unwrap_or_default();
        let mut expected = row["body"].clone();
        let content = expected["input"][0]["content"].as_array_mut().unwrap();
        for (i, part) in uploaded.iter().enumerate() {
            content.insert(i, part.clone());
        }
        assert_eq!(
            google::body_with_references(&spec, model, &uploaded).unwrap(),
            expected
        );
    }
}

#[test]
fn layer_count_matches_the_signed_request() {
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/google-nano-banana-3-extended.json")).unwrap();
    let mut input = rows
        .iter()
        .find(|row| {
            row["request"]["prompt"]
                .as_str()
                .unwrap()
                .starts_with("Decompose")
        })
        .unwrap()["spec"]["input"]
        .clone();
    for count in 2..=6 {
        input["prompt"] = json!(format!(
            "Decompose this image into {count} separate full-canvas registered layers."
        ));
        assert_eq!(google::expected_image_count(&input, 6).unwrap(), count);
    }
    input["response_format"]["mime_type"] = json!("image/jpeg");
    assert_eq!(google::expected_image_count(&input, 6).unwrap(), 1);
}
