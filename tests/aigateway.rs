use everyframe_miner::{
    Result, balances, key_check,
    network::{Http, Request},
    providers::{Provider, Router},
};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};

#[derive(Default)]
struct Api {
    posts: Cell<u32>,
    polls: Cell<u32>,
    delivery: RefCell<String>,
}
impl Http for Api {
    fn bytes(&self, req: Request) -> Result<Vec<u8>> {
        if req.url == "https://media.aigateway.sh/g.mp4" {
            assert!(req.headers.is_empty());
            return Ok(b"\0\0\0\x18ftypisomfixture".to_vec());
        }
        assert!(
            req.headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("authorization") && v == "Bearer fixture-key")
        );
        let response = match (req.method.as_str(), req.url.as_str()) {
            ("GET", "https://api.aigateway.sh/v1/balance") => json!({"cents":425,"usd":4.25}),
            ("POST", "https://api.aigateway.sh/v1/videos/generations") => {
                self.posts.set(self.posts.get() + 1);
                let body: Value = serde_json::from_slice(req.body.as_ref().unwrap()).unwrap();
                assert_eq!(
                    body,
                    json!({"model":"bytedance/seedance-2.5","prompt":"Lake","duration":5,"resolution":"480p","aspect_ratio":"16:9","audio":true})
                );
                json!({"id":"job_1","status":"queued"})
            }
            ("GET", "https://api.aigateway.sh/v1/jobs/job_1") => {
                self.polls.set(self.polls.get() + 1);
                json!({"id":"job_1","model":"bytedance/seedance-2.5","status":if self.polls.get()==1{"processing"}else{"completed"},"result":{"url":*self.delivery.borrow()}})
            }
            _ => panic!("unexpected request"),
        };
        Ok(response.to_string().into_bytes())
    }
}
#[test]
fn restores_paid_job_and_downloads_without_credentials() {
    let api = Api::default();
    let keys = json!({"AIGATEWAY_API_KEY":"fixture-key"});
    assert_eq!(
        key_check::check(&api, "aigateway", "fixture-key").1,
        "key_accepted"
    );
    assert_eq!(balances::collect(&api, &keys)[0]["remainingUsd"], 4.25);
    let s = json!({"model":"studio/aigateway/bytedance/seedance-2.5","input":{"prompt":"Lake","duration":5,"aspect":"16:9","resolution":"480p","references":[],"promptExpansion":"balanced","seed":0}});
    let id = Router::new(&api, keys.clone()).submit(&s).unwrap();
    let mut resumed = Router::new(&api, keys);
    assert_eq!(resumed.poll(&id, &s).unwrap(), "IN_PROGRESS");
    *api.delivery.borrow_mut() = "https://untrusted.example/g.mp4".into();
    assert!(resumed.result(&id, &s).is_err());
    *api.delivery.borrow_mut() = "https://media.aigateway.sh/g.mp4".into();
    assert!(resumed.result(&id, &s).unwrap().media.ends_with(b"fixture"));
    assert_eq!(api.posts.get(), 1);
}
