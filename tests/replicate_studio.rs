use everyframe_miner::{
    Error, Result, native_media,
    network::{Http, Request},
    protocol::digest,
    providers::{Provider, Router},
};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};

fn fixtures() -> Vec<Value> {
    serde_json::from_str(include_str!("fixtures/replicate-studio.json")).unwrap()
}

#[test]
fn signed_image_and_video_settings_match_the_upstream_contract() {
    for v in fixtures() {
        let input = native_media::spec(&v["request"]).unwrap();
        assert_eq!(input, v["spec"], "{}", v["model"]);
        assert_eq!(digest(&input).unwrap(), v["hash"]);
        let urls = input["input"]["references"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["url"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        let (path, body) = native_media::body(&input, &urls).unwrap();
        assert_eq!(path, v["apiPath"]);
        assert_eq!(body, v["body"]);
    }
}

#[test]
fn reject_settings_with_ambiguous_prices_or_incompatible_inputs() {
    let v = fixtures();
    let bad = |i: usize, change: Value| {
        let mut r = v[i]["request"].clone();
        for (k, item) in change.as_object().unwrap() {
            r["parameters"][k] = item.clone();
        }
        assert!(native_media::spec(&r).is_err(), "unexpectedly accepted {r}");
    };
    bad(0, json!({"result_type":"series"}));
    bad(0, json!({"result_type":"series","series_amount":0}));
    bad(0, json!({"series_amount":2}));
    bad(0, json!({"resolution":"8k","num_images":2}));
    bad(1, json!({"resolution":"16K"}));
    bad(3, json!({"resolution":"auto"}));
    bad(3, json!({"aspect_ratio":"match_first_image"}));
    bad(4, json!({"duration":"auto"}));
    bad(4, json!({"draft":true,"resolution":"1080p"}));
    bad(5, json!({"duration":16}));
    let mut r = v[10]["request"].clone();
    r["references"][0]["height"] = json!(400);
    assert!(native_media::spec(&r).is_err());
    let mut r = v[9]["request"].clone();
    r["references"][0]["width"] = json!(4096);
    r["references"][0]["height"] = json!(4096);
    assert!(native_media::spec(&r).is_err());
    let mut r = v[12]["request"].clone();
    r["references"]
        .as_array_mut()
        .unwrap()
        .push(v[9]["request"]["references"][0].clone());
    r["parameters"]["images"] = json!(["@reference:1"]);
    assert!(native_media::spec(&r).is_err());
    let mut r = v[6]["request"].clone();
    r["references"][0]["width"] = json!(250);
    assert!(native_media::spec(&r).is_err());
}

#[derive(Default)]
struct Series {
    posted: Cell<usize>,
    input: RefCell<Value>,
    count: Cell<usize>,
    downloaded: Cell<usize>,
}

impl Http for Series {
    fn bytes(&self, request: Request) -> Result<Vec<u8>> {
        match request.url.as_str() {
            "https://api.replicate.com/v1/models/kwaivgi/kling-v4-image/predictions" => {
                assert_eq!(request.method, "POST");
                let body: Value = serde_json::from_slice(&request.body.unwrap()).unwrap();
                assert_eq!(body["input"]["series_amount"], 3);
                assert_eq!(body["input"]["result_type"], "series");
                self.input.replace(body["input"].clone());
                self.posted.set(self.posted.get() + 1);
                Ok(br#"{"id":"prediction_3"}"#.to_vec())
            }
            "https://api.replicate.com/v1/predictions/prediction_3" => {
                let output = (0..self.count.get())
                    .map(|i| format!("https://replicate.delivery/{i}.png"))
                    .collect::<Vec<_>>();
                Ok(serde_json::to_vec(&json!({"id":"prediction_3","model":"kwaivgi/kling-v4-image","input":self.input.borrow().clone(),"status":"succeeded","output":output})).unwrap())
            }
            url if url.starts_with("https://replicate.delivery/") => {
                assert!(request.headers.is_empty());
                self.downloaded.set(self.downloaded.get() + 1);
                Ok(b"\x89PNG\r\n\x1a\nfixture".to_vec())
            }
            _ => Err(Error("unexpected_network")),
        }
    }
}

#[test]
fn retrieve_exact_series_after_restart_and_reject_partial_results() {
    let request = json!({"model":"direct/replicate/kling-image-4.0","parameters":{"result_type":"series","series_amount":3},"prompt":"Three swallows"});
    let input = native_media::spec(&request).unwrap();
    let api = Series::default();
    let config = || json!({"REPLICATE_API_TOKEN":"replicate-fixture-token"});
    let id = Router::new(&api, config()).submit(&input).unwrap();
    let mut worker = Router::new(&api, config());
    for actual in [1, 2, 4] {
        api.count.set(actual);
        assert_eq!(
            worker.result(&id, &input).err().unwrap().0,
            "provider_no_media"
        );
        assert_eq!(api.downloaded.get(), 0);
    }
    api.count.set(3);
    let output = worker.result(&id, &input).unwrap();
    let bundle: Value = serde_json::from_slice(&output.media).unwrap();
    assert_eq!(bundle["parts"].as_array().unwrap().len(), 3);
    assert_eq!(api.posted.get(), 1);
    assert_eq!(api.downloaded.get(), 3);
}
