//! Devices that want to be told by Web Push (`/api/push/*`).

use serde::Deserialize;
use serde_json::{Value, json};
use tiny_http::Request;

use super::Http;
use super::http_util::{Resp, err, json_resp, with_mutation};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnsubReq {
    endpoint: String,
}

impl Http {
    pub(super) fn api_push_subscribe(&self, req: &mut Request) -> Resp {
        with_mutation(
            req,
            8 * 1024,
            |sub: crate::push::Subscription| match crate::push::subscribe(sub) {
                Ok(()) => json_resp(200, &json!({ "ok": true })),
                Err(e) => err(400, &e),
            },
        )
    }

    pub(super) fn api_push_unsubscribe(&self, req: &mut Request) -> Resp {
        with_mutation(req, 4 * 1024, |body: UnsubReq| {
            crate::push::unsubscribe(&body.endpoint);
            json_resp(200, &json!({ "ok": true }))
        })
    }

    pub(super) fn api_push_test(&self, req: &mut Request) -> Resp {
        with_mutation(req, 1024, |_: Value| {
            let sent = crate::push::send_all(
                "Overlord",
                &format!("Push notifications active on {}", self.cfg.name),
                "/",
                "overlord:test",
            );
            json_resp(200, &json!({ "ok": true, "sent": sent }))
        })
    }
}
