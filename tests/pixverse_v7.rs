use everyframe_miner::{
    Error, Result, models, native_media,
    network::{Http, Request},
    protocol::sha,
    providers::{Provider, Router},
};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};

const SOURCE: &[u8] = b"\x89PNG\r\n\x1a\nsource";
const FILE: &[u8] = b"\0\0\0\x18ftypisom";
fn registry() -> Value {
    serde_json::from_str(include_str!("../config/pixverse-v7.json")).unwrap()
}
fn request(id: &str, m: &Value) -> Value {
    let mut refs = m["exampleReferences"].clone();
    for r in refs.as_array_mut().unwrap() {
        r["sha256"] = json!(sha(SOURCE));
        r["bytes"] = json!(SOURCE.len());
    }
    json!({"model":id,"prompt":"A sunrise over the lake","references":refs})
}
#[test]
fn v7_validates_durations_references_and_provider_fields() {
    let models = registry();
    for (id, m) in models.as_object().unwrap() {
        let mut raw = request(id, m);
        let p = m["provider"].as_str().unwrap();
        let q = if matches!(p, "replicate" | "kie") {
            "quality"
        } else {
            "resolution"
        };
        let a = if p == "runway" {
            "audio"
        } else {
            "generate_audio_switch"
        };
        for secs in [3, 5, 60] {
            for tier in ["480p", "720p", "1080p", "2k"] {
                raw["parameters"] = json!({q:tier,"duration":secs,a:false});
                let v = native_media::spec(&raw).unwrap_or_else(|e| panic!("{id}: {e:?}"));
                models::check(&v).unwrap();
                let urls = v["input"]["references"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r["url"].as_str().unwrap().to_string())
                    .collect::<Vec<_>>();
                let (path, body) = native_media::body(&v, &urls).unwrap();
                assert_eq!(path, m["apiPath"]);
                assert_eq!(body["duration"], secs);
                assert_eq!(body[q], tier);
                assert_eq!(body[a], false);
                if p == "runway" {
                    assert_eq!(body["model"], "pixverse_v7");
                }
                if m["pixverseV7"] == "image-to-video" {
                    let k = match p {
                        "kie" => "/image_urls/0",
                        "fal" => "/image_url",
                        "runway" => "/promptImage",
                        _ => "/image",
                    };
                    assert_eq!(body.pointer(k).unwrap(), &urls[0]);
                }
            }
        }
        for n in [2, 61] {
            raw["parameters"] = json!({"duration":n});
            assert!(native_media::spec(&raw).is_err());
        }
        raw["parameters"] = json!({"duration":5,"callback":"https://not-allowed.example/"});
        assert!(native_media::spec(&raw).is_err());
        if m["pixverseV7"] != "text-to-video" {
            raw["parameters"] = json!({});
            raw["references"] = json!([]);
            assert!(native_media::spec(&raw).is_err());
        }
    }
}
#[test]
fn named_reference_video_slots_are_bound_and_never_silently_truncated() {
    for (id, m) in registry().as_object().unwrap() {
        if m["pixverseV7"] != "reference-to-video" {
            continue;
        }
        let mut r = request(id, m);
        let mut clip = r["references"][0].clone();
        clip["role"] = json!("video");
        clip["mime"] = json!("video/mp4");
        clip["durationMs"] = json!(14001);
        r["references"]
            .as_array_mut()
            .unwrap()
            .extend([clip.clone(), clip.clone()]);
        if m["provider"] == "replicate" {
            // The documented rate covers images and audio. No reference-video
            // cost is assumed on this provider.
            assert!(native_media::spec(&r).is_err());
            r["references"].as_array_mut().unwrap().truncate(1);
            let mut good = native_media::spec(&r).unwrap();
            good["input"]["parameters"]["reference_images"][0] =
                json!("https://example.com/image.jpg");
            assert!(models::check(&good).is_err());
            continue;
        }
        let good = native_media::spec(&r).unwrap();
        if m["provider"] == "runway" {
            let mut swapped = good.clone();
            swapped["input"]["parameters"]["references"][0]["uri"] = json!("@reference:1");
            assert!(models::check(&swapped).is_err());
            let mut forged = good.clone();
            forged["input"]["parameters"]["referenceVideos"][0]["type"] = json!("image");
            assert!(models::check(&forged).is_err());
            r["references"][2]["durationMs"] = json!(16000);
            assert!(native_media::spec(&r).is_err());
            continue;
        }
        let wave = m["provider"] == "wavespeed";
        let images = if wave { "images" } else { "image_references" };
        let mut swapped = good.clone();
        swapped["input"]["parameters"][images][0][if wave { "image" } else { "image_url" }] =
            json!("@reference:1");
        assert!(models::check(&swapped).is_err());
        let mut forged = good.clone();
        forged["input"]["parameters"][images][0]["ref_name"] = json!("video1");
        assert!(models::check(&forged).is_err());
        let mut remote = good.clone();
        remote["input"]["parameters"][images][0][if wave { "image" } else { "image_url" }] =
            json!("https://example.com/image.jpg");
        assert!(models::check(&remote).is_err());
        r["references"][2]["durationMs"] = json!(16000);
        assert!(native_media::spec(&r).is_err());
    }
}
struct Mock<'a> {
    post: Cell<usize>,
    downloads: Cell<usize>,
    body: RefCell<Value>,
    m: &'a Value,
    bad_id: Cell<bool>,
}
impl Http for Mock<'_> {
    fn bytes(&self, r: Request) -> Result<Vec<u8>> {
        let p = self.m["provider"].as_str().unwrap();
        let id = if self.bad_id.get() { "other" } else { "job123" };
        let model = &self.m["apiModel"];
        let path = self.m["apiPath"].as_str().unwrap();
        let dest = match p {
            "fal" => "https://queue.fal.run",
            "kie" => "https://api.kie.ai",
            "wavespeed" => "https://api.wavespeed.ai",
            "runway" => "https://api.dev.runwayml.com",
            "replicate" => "https://api.replicate.com",
            _ => panic!(),
        };
        if r.url
            .starts_with("https://api.everyframe.studio/v1/attachment/")
        {
            assert!(r.headers.is_empty());
            return Ok(SOURCE.to_vec());
        }
        if r.url.ends_with("/output.mp4") {
            assert!(r.headers.is_empty());
            self.downloads.set(self.downloads.get() + 1);
            return Ok(FILE.to_vec());
        }
        assert!(
            r.headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case("authorization"))
        );
        let out = if r.method == "POST" {
            assert_eq!(r.url, format!("{dest}{path}"));
            self.post.set(self.post.get() + 1);
            let b: Value = serde_json::from_slice(&r.body.unwrap()).unwrap();
            assert!(!b.to_string().contains("@reference:"));
            self.body.replace(b.clone());
            match p {
                "fal" => json!({"request_id":id}),
                "kie" => {
                    assert_eq!(b["model"], *model);
                    match self.m["pricingRule"]["type"].as_str() {
                        Some("kie-happywan") => assert_eq!(b["input"]["resolution"], "720P"),
                        Some("kie-kling45") => assert_eq!(b["input"]["resolution"], "1080p"),
                        _ => assert_eq!(b["input"]["quality"], "720p"),
                    }
                    json!({"code":200,"data":{"taskId":id}})
                }
                "wavespeed" => {
                    json!({"code":200,"data":{"model":model,"id":id,"status":"created"}})
                }
                "runway" | "replicate" => json!({"id":id}),
                _ => unreachable!(),
            }
        } else {
            assert_eq!(r.method, "GET");
            let url = r
                .url
                .strip_prefix(dest)
                .ok_or(Error("unexpected_network"))?;
            match p {
                "fal" if url == "/pixverse/v7/requests/job123/status" => {
                    json!({"request_id":id,"status":"COMPLETED"})
                }
                "fal" if url == "/pixverse/v7/requests/job123" => {
                    json!({"video":{"url":"https://v3.fal.media/output.mp4"}})
                }
                "kie" if url == "/api/v1/jobs/recordInfo?taskId=job123" => {
                    json!({"code":200,"data":{"taskId":id,"model":model,"state":"success","resultJson":json!({"resultUrls":["https://tempfile.aiquickdraw.com/output.mp4"]}).to_string()}})
                }
                "wavespeed" if url == "/api/v3/predictions/job123/result" => {
                    json!({"code":200,"data":{"id":id,"model":model,"status":"completed","outputs":["https://cdn.wavespeed.ai/output.mp4"]}})
                }
                "runway" if url == "/v1/tasks/job123" => {
                    json!({"id":id,"status":"SUCCEEDED","output":["https://cdn.runwayml.com/output.mp4"]})
                }
                "replicate" if url == "/v1/predictions/job123" => {
                    json!({"id":id,"model":model,"status":"succeeded","input":self.body.borrow()["input"],"output":"https://replicate.delivery/output.mp4"})
                }
                _ => return Err(Error("unexpected_network")),
            }
        };
        Ok(serde_json::to_vec(&out).unwrap())
    }
}
#[test]
fn resumed_provider_jobs_use_only_bound_status_and_result_reads() {
    let v7 = registry();
    let additional: Value =
        serde_json::from_str(include_str!("../config/native-schema-models.json")).unwrap();
    let kie = additional
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, m)| m["adapter"] == "schema-kie-video");
    assert_eq!(kie.clone().count(), 4);
    for (id, m) in v7.as_object().unwrap().iter().chain(kie) {
        let task = native_media::spec(&request(id, m)).unwrap();
        let mock = Mock {
            m,
            post: Cell::new(0),
            downloads: Cell::new(0),
            body: RefCell::new(Value::Null),
            bad_id: Cell::new(false),
        };
        let creds = || json!({"FAL_KEY":"fal-fixture","KIE_API_KEY":"kie-fixture","WAVESPEED_API_KEY":"wavespeed-fixture","RUNWAYML_API_SECRET":"runway-fixture","REPLICATE_API_TOKEN":"replicate-fixture"});
        let receipt = Router::new(&mock, creds())
            .submit(&task)
            .unwrap_or_else(|e| panic!("submit {id}: {e:?}"));
        mock.bad_id.set(true);
        assert!(Router::new(&mock, creds()).poll(&receipt, &task).is_err());
        mock.bad_id.set(false);
        let mut reader = Router::new(&mock, creds());
        assert_eq!(
            reader
                .poll(&receipt, &task)
                .unwrap_or_else(|e| panic!("poll {id}: {e:?}")),
            "COMPLETED"
        );
        let output = reader
            .result(&receipt, &task)
            .unwrap_or_else(|e| panic!("result {id}: {e:?}"));
        let v: Value = serde_json::from_slice(&output.media).unwrap();
        assert_eq!(v["parts"][0]["mime"], "video/mp4");
        assert_eq!(mock.post.get(), 1);
        assert_eq!(mock.downloads.get(), 1);
    }
}
