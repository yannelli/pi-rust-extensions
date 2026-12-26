//! Requests of the daemon to the pi of its session.

use std::sync::Arc;

use pi_ext_sdk::DeliverAs;
use serde_json::{Value, json};

use super::Bridge;
use crate::peer::{Handler, RpcError};
use crate::proto::{Attention, methods as m};

pub fn handler(bridge: Arc<Bridge>) -> Handler {
    Arc::new(move |method: String, params: Value| {
        let bridge = bridge.clone();
        Box::pin(async move { answer(&bridge, &method, params).await })
    })
}

fn sdk(err: pi_ext_sdk::Error) -> RpcError {
    RpcError::internal(err)
}

async fn answer(bridge: &Bridge, method: &str, params: Value) -> Result<Value, RpcError> {
    let host = bridge
        .host
        .get()
        .ok_or_else(|| RpcError::internal("pi is not ready"))?;
    match method {
        m::BRIDGE_PROMPT => {
            let text = params["text"].as_str().unwrap_or_default().to_owned();
            if text.trim().is_empty() {
                return Err(RpcError::invalid_params("the text is empty"));
            }
            let deliver = match params["mode"].as_str().unwrap_or("auto") {
                "steer" => Some(DeliverAs::Steer),
                "followUp" => Some(DeliverAs::FollowUp),
                _ if host.is_idle().await.unwrap_or(true) => None,
                _ => Some(DeliverAs::Steer),
            };
            let delivered = match deliver {
                None => "prompt",
                Some(DeliverAs::Steer) => "steer",
                Some(_) => "followUp",
            };
            host.send_user_message(text, deliver).await.map_err(sdk)?;
            Ok(json!({ "delivered": delivered }))
        }
        m::BRIDGE_ABORT => {
            host.abort().await.map_err(sdk)?;
            Ok(json!({}))
        }
        m::BRIDGE_NOTIFY => {
            if !host.has_ui() {
                return Ok(json!({ "shown": false }));
            }
            let name = params["name"].as_str().unwrap_or("a session");
            let text = params["text"].as_str().unwrap_or_default();
            let kind = serde_json::from_value::<Attention>(params["kind"].clone()).ok();
            let line = match kind {
                Some(Attention::Input) => format!("⧉ {name} needs input"),
                Some(Attention::Error) => format!("⧉ {name} failed"),
                _ => format!("⧉ {name} finished"),
            };
            let line = if text.is_empty() {
                line
            } else {
                format!("{line}: {}", crate::util::first_line(text, 100))
            };
            let shown = match kind {
                Some(Attention::Error) => host.notify_warning(line).await,
                _ => host.notify_info(line).await,
            };
            shown.map_err(sdk)?;
            Ok(json!({ "shown": true }))
        }
        m::BRIDGE_TRANSCRIPT => {
            let limit = params["limit"].as_u64().unwrap_or(40).clamp(1, 500) as usize;
            let entries = host.entries().await.map_err(sdk)?;
            let items = crate::transcript::from_entries(entries.iter(), limit);
            serde_json::to_value(items).map_err(RpcError::internal)
        }
        other => Err(RpcError::new(-32601, format!("unknown method {other}"))),
    }
}
