use everyframe_miner::native_media::{body, check, info};
use serde_json::{Value, json};

fn reference(role: &str, mime: &str, duration: u32) -> Value {
    json!({"role":role,"mime":mime,"durationMs":duration,"width":1280,"height":720,
        "url":format!("https://api.everyframe.studio/v1/attachment/att_example?t={}","a".repeat(24)),
        "sha256":"a".repeat(64),"bytes":1000})
}

fn job(mode: &str, references: Vec<Value>) -> Value {
    let model = format!("studio/native/fal/alibaba/happy-wan/{mode}");
    json!({"model":model,"input":{"prompt":"A slow reveal","parameters":info(&model).unwrap()["params"],
        "references":references}})
}

#[test]
fn uses_each_fal_endpoint_and_binds_the_roles_to_owned_references() {
    let image = reference("image", "image/png", 0);
    let first = reference("first", "image/png", 0);
    let last = reference("last", "image/png", 0);
    let video = reference("video", "video/mp4", 10000);
    let cases = [
        ("text-to-video", vec![], None),
        ("image-to-video", vec![last, first], Some("end_image_url")),
        (
            "reference-to-video",
            vec![image.clone(), video.clone()],
            Some("reference_image_urls"),
        ),
        ("edit-video", vec![video.clone(), image], Some("video_url")),
        (
            "extend-video",
            vec![video.clone(), video],
            Some("video_url"),
        ),
    ];
    for family in ["", "prime/"] {
        for (mode, refs, field) in cases.clone() {
            let urls: Vec<_> = (0..refs.len()).map(|n| format!("verified-{n}")).collect();
            let spec = job(&format!("{family}{mode}"), refs);
            let (path, body) = body(&spec, &urls).unwrap();
            assert_eq!(path, format!("/alibaba/happy-wan/{family}{mode}"));
            assert_eq!(body["enable_safety_checker"], true);
            if let Some(key) = field {
                assert!(body[key] == "verified-0" || body[key][0] == "verified-0");
            }
            if mode == "extend-video" {
                assert_eq!(body["reference_video_urls"][0], "verified-1");
            }
            if mode == "edit-video" {
                assert!(body.get("duration").is_none());
            }
        }
    }
}

#[test]
fn rejects_missing_source_and_raw_provider_fields() {
    assert!(check(&job("edit-video", vec![])).is_err());
    let mut spec = job("text-to-video", vec![]);
    spec["input"]["parameters"]["enable_safety_checker"] = json!(false);
    assert!(check(&spec).is_err());
}

#[test]
fn routes_fal_through_authenticated_queue_and_credential_free_delivery() {
    use everyframe_miner::{
        Result,
        network::{Http, Request},
        providers::{Provider, Router},
    };
    use std::cell::RefCell;

    struct Mock(RefCell<Vec<String>>);
    impl Http for Mock {
        fn bytes(&self, request: Request) -> Result<Vec<u8>> {
            self.0.borrow_mut().push(request.url.clone());
            let url = url::Url::parse(&request.url).unwrap();
            if url.host_str() == Some("media.fal.media") {
                assert!(request.headers.is_empty());
                return Ok(b"fake MP4 data for transport test".to_vec());
            }
            assert_eq!(url.host_str(), Some("queue.fal.run"));
            assert!(
                request
                    .headers
                    .iter()
                    .any(|(key, value)| key == "authorization" && value.starts_with("Key "))
            );
            let response = match url.path() {
                "/alibaba/happy-wan/text-to-video" => {
                    assert_eq!(request.method, "POST");
                    let body: Value =
                        serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
                    assert_eq!(body["audio"], true);
                    assert_eq!(body["resolution"], "720p");
                    assert_eq!(body["prompt"], "A slow reveal");
                    json!({"request_id":"request-123"})
                }
                "/alibaba/happy-wan/requests/request-123/status" => {
                    assert_eq!(request.method, "GET");
                    json!({"request_id":"request-123","status":"COMPLETED"})
                }
                "/alibaba/happy-wan/requests/request-123" => {
                    assert_eq!(request.method, "GET");
                    json!({"video":{"url":"https://media.fal.media/output.mp4"}})
                }
                _ => panic!("unexpected provider path"),
            };
            Ok(response.to_string().into_bytes())
        }
    }

    let http = Mock(RefCell::new(Vec::new()));
    let mut router = Router::new(&http, json!({"FAL_KEY":"fixture-key-0123456789"}));
    let spec = job("text-to-video", vec![]);
    let provider_id = router
        .submit_before(&spec, everyframe_miner::now() + 10_000)
        .unwrap();
    assert_eq!(router.poll(&provider_id, &spec).unwrap(), "COMPLETED");
    assert_eq!(
        router.result(&provider_id, &spec).unwrap().media,
        b"fake MP4 data for transport test"
    );
    assert_eq!(http.0.borrow().len(), 4);
}
