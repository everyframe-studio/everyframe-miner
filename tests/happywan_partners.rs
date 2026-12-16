use everyframe_miner::{
    Result, models, native_media,
    network::{Http, Request},
    providers::{Provider, Router},
    studio_video,
};
use serde_json::{Value, json};
use std::cell::RefCell;

const VIDEO: &[u8] = b"\0\0\0\x18ftypisomfixture-video";
const FRAME: &str =
    "https://api.everyframe.studio/v1/attachment/att_demo?t=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn media(role: &str, ms: i64) -> Value {
    json!({"role":role,"url":FRAME,"sha256":"a".repeat(64),"bytes":64,"mime":if role=="video"{"video/mp4"}else{"image/png"},
        "width":1280,"height":720,"durationMs":ms})
}
fn studio(model: &str, refs: Vec<Value>) -> Value {
    models::spec(&json!({"model":model,"prompt":"A lighthouse emerges from the fog.","duration":5,"resolution":"720p","seed":0,
        "aspect":"16:9","promptExpansion":"disabled","references":refs})).unwrap()
}
struct Mock {
    provider: &'static str,
    api: &'static str,
    bodies: RefCell<Vec<Value>>,
}
impl Http for Mock {
    fn bytes(&self, req: Request) -> Result<Vec<u8>> {
        if req.url.ends_with("/content") || req.url.ends_with("/clip.mp4") {
            if self.provider == "aigateway" || self.provider == "nanoapi" {
                assert!(req.headers.is_empty());
            }
            return Ok(VIDEO.to_vec());
        }
        let result = if req.method == "POST" {
            let body: Value = serde_json::from_slice(req.body.as_deref().unwrap()).unwrap();
            assert_eq!(body["model"], self.api);
            self.bodies.borrow_mut().push(body);
            if self.provider == "nanoapi" {
                json!({"code":200,"data":{"id":"fixture_job"}})
            } else {
                json!({"id":"fixture_job"})
            }
        } else {
            match self.provider {
                "aigateway" => {
                    json!({"id":"fixture_job","model":self.api,"status":"completed","result":{"url":"https://media.aigateway.sh/clip.mp4"}})
                }
                "nanoapi" => {
                    json!({"code":200,"data":{"id":"fixture_job","model":self.api,"status":"succeeded","outputs":[{"url":"https://cdn.nanoapi.ai/clip.mp4"}]}})
                }
                _ => json!({"id":"fixture_job","model":self.api,"status":"succeeded"}),
            }
        };
        let result = if self.provider == "vidlab" {
            json!({"data":result})
        } else {
            result
        };
        Ok(result.to_string().into_bytes())
    }
}
#[test]
fn submit_poll_and_fetch_one_video_with_the_reviewed_variant() {
    for (model, provider, api, key, expected) in [
        (
            "studio/vidlab/wan-4-preview",
            "vidlab",
            "wan-4-preview",
            "VIDLAB_API_KEY",
            0.25,
        ),
        (
            "studio/vidlab/wan-4-prime",
            "vidlab",
            "wan-4-prime",
            "VIDLAB_API_KEY",
            0.58,
        ),
        (
            "studio/revana/happywan",
            "revana",
            "happywan",
            "REVANA_API_KEY",
            0.37,
        ),
        (
            "studio/revana/happywan-prime",
            "revana",
            "happywan-prime",
            "REVANA_API_KEY",
            0.78,
        ),
        (
            "studio/nanoapi/happy-wan",
            "nanoapi",
            "happy-wan",
            "NANOAPI_API_KEY",
            0.0,
        ),
        (
            "studio/nanoapi/happy-wan-prime",
            "nanoapi",
            "happy-wan",
            "NANOAPI_API_KEY",
            0.0,
        ),
        (
            "studio/aigateway/alibaba/happywan-prime",
            "aigateway",
            "alibaba/happywan-prime",
            "AIGATEWAY_API_KEY",
            0.0,
        ),
    ] {
        let mock = Mock {
            provider,
            api,
            bodies: RefCell::default(),
        };
        let mut router = Router::new(&mock, json!({(key):"fixture-key"}));
        let input = studio(model, vec![]);
        let reference = router.submit(&input).unwrap();
        assert_eq!(reference, format!("{provider}_fixture_job"));
        assert_eq!(router.poll(&reference, &input).unwrap(), "COMPLETED");
        assert_eq!(router.result(&reference, &input).unwrap().media, VIDEO);
        let bodies = mock.bodies.borrow();
        assert_eq!(bodies.len(), 1);
        let b = &bodies[0];
        let payload = if expected > 0.0 {
            assert_eq!(b["max_cost_usd"], expected);
            &b["input"]
        } else {
            b
        };
        assert_eq!(payload["duration"], 5);
        assert_eq!(payload["resolution"], "720p");
        assert_eq!(payload["aspect_ratio"], "16:9");
        assert_eq!(payload["prompt"], input["input"]["prompt"]);
        assert!(payload.get("seed").is_none());
        if provider == "nanoapi" {
            assert_eq!(payload["mode"], "text_to_video");
            assert_eq!(
                payload["variant"],
                if model.ends_with("-prime") {
                    "prime"
                } else {
                    "standard"
                }
            );
        }
    }
}
#[test]
fn first_last_and_reference_images_cannot_silently_change_meaning() {
    for model in [
        "studio/vidlab/wan-4-preview",
        "studio/revana/happywan",
        "studio/nanoapi/happy-wan-prime",
    ] {
        let r = studio(model, vec![media("last", 0), media("first", 0)]);
        let (_, body) = studio_video::body(&r, &["close".into(), "start".into()]).unwrap();
        let image = studio(model, vec![media("image", 0)]);
        let (_, refs) = studio_video::body(&image, &["ref".into()]).unwrap();
        if model.contains("vidlab") {
            assert_eq!(body["input"]["image_mode"], "first_frame");
            assert_eq!(body["input"]["images"], json!(["start"]));
            assert_eq!(body["input"]["end_image"], "close");
            assert_eq!(refs["input"]["image_mode"], "reference");
        } else if model.contains("nanoapi") {
            assert_eq!(body["image_urls"], json!(["start", "close"]));
            assert_eq!(body["mode"], "image_to_video");
            assert_eq!(refs["mode"], "reference_to_video");
        } else {
            assert_eq!(body["input"]["image_url"], "start");
            assert_eq!(body["input"]["end_image_url"], "close");
            assert_eq!(refs["input"]["image_urls"], json!(["ref"]));
        }
    }
}
#[test]
fn reference_price_caps_match_signed_whole_second_reservations() {
    for (model, usd) in [
        ("studio/vidlab/wan-4-prime", 1.023),
        ("studio/vidlab/wan-4-preview", 0.55),
        ("studio/revana/happywan-prime", 1.37),
        ("studio/revana/happywan", 0.81),
    ] {
        let r = studio(model, vec![media("video", 2001), media("video", 3000)]);
        let (_, body) = studio_video::body(&r, &["one".into(), "two".into()]).unwrap();
        assert_eq!(body["max_cost_usd"], usd);
        if model.contains("vidlab") {
            assert_eq!(body["input"]["extra"]["video_seconds"], 6);
            assert_eq!(body["input"]["videos"], json!(["one", "two"]));
        } else {
            assert_eq!(body["input"]["video_urls"], json!(["one", "two"]));
        }
    }
    let mut r = studio("studio/nanoapi/happy-wan-prime", vec![]);
    r["input"]["references"] = json!([media("video", 3000)]);
    assert!(studio_video::check(&r).is_err());
    r["input"]["references"] = json!([]);
    r["input"]["seed"] = json!(57);
    assert!(studio_video::check(&r).is_err());
}
#[test]
fn alibaba_maps_only_requested_reference_roles_and_supported_parameters() {
    for api in ["happywan", "happywan-prime"] {
        let req = json!({"model":format!("direct/alibaba/{api}"),"prompt":"Slow rack focus",
            "parameters":{"duration":45,"aspect_ratio":"16:9","resolution":"1080p","generate_audio":false},
            "references":[media("video",5001)]});
        let signed = models::spec(&req).unwrap();
        let (path, body) = native_media::body(&signed, &[FRAME.into()]).unwrap();
        assert_eq!(
            path,
            "/api/v1/services/aigc/video-generation/video-synthesis"
        );
        assert_eq!(body["model"], api);
        assert_eq!(body["input"]["media"][0]["type"], "reference_video");
        assert_eq!(
            body["parameters"],
            json!({"duration":45,"ratio":"16:9","resolution":"1080P","audio":false,"reference_task_type":"reference"})
        );
    }
}
