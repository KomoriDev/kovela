//! Only the host envelope identifies the sender. Never route on a game or device
//! identifier supplied in the application payload, even for error responses.
use crate::astrobox::{psys_host_v4::interconnect, psys_web_v5::register};
use crate::{activation, rank};
use serde::Deserialize;

pub(crate) async fn register(addr: &str, package: &str) -> Result<(), String> {
    if addr.trim().is_empty() { return Err("设备地址为空".into()); }
    register::register_interconnect_recv(addr.to_owned(), package.to_owned()).await
}

pub(crate) async fn send(addr: &str, package: &str, text: &str) -> Result<(), String> {
    interconnect::send_qaic_message(addr.to_owned(), package.to_owned(), text.to_owned()).await
}

// Match AstroBox's address comparison without rewriting the address used for send.
pub(crate) fn same_address(a: &str, b: &str) -> bool {
    let normalize = |c: u8| if c == b'-' { b':' } else { c.to_ascii_uppercase() };
    a.trim().bytes().map(normalize).eq(b.trim().bytes().map(normalize))
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action { Connected, Disconnected }

#[derive(Deserialize)]
struct DeviceAction {
    addr: String,
    action: Action,
}

pub(crate) fn changed(raw: &str) {
    let Ok(event) = serde_json::from_str::<DeviceAction>(raw) else { return };
    if event.addr.trim().is_empty() { return; }
    activation::device_changed(&event.addr, matches!(event.action, Action::Connected));
    rank::device_changed();
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    addr: String,
    pkg_name: String,
    payload_text: String,
}

fn decode(raw: &str) -> Option<Envelope> {
    // Host includes both escaped UTF-8 and a hex copy. Skip payloadHex during decoding.
    if raw.len() > 72 * 1024 { return None; }
    let mut frame: Envelope = serde_json::from_str(raw).ok()?;
    if frame.addr.trim().is_empty() || frame.pkg_name.is_empty() || frame.pkg_name.len() > 128 {
        return None;
    }
    if frame.payload_text.trim_start().starts_with('"') {
        frame.payload_text = serde_json::from_str(&frame.payload_text).ok()?;
    }
    (frame.payload_text.len() <= 8192).then_some(frame)
}

pub(crate) async fn receive(raw: &str) {
    let Some(frame) = decode(raw) else { return };
    let Envelope { addr, pkg_name, payload_text } = frame;
    if !rank::on_watch_message(&addr, &pkg_name, &payload_text).await {
        activation::on_device_message(&addr, &pkg_name, &payload_text).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn business_limit_applies_to_text_not_host_hex_copy() {
        let envelope = |text: &str| json!({
            "addr": "watch-2", "pkgName": "org.example.game",
            "payloadText": text, "payloadHex": "ab".repeat(text.len()),
        }).to_string();
        let body = json!({"data": "你".repeat(2500)}).to_string();
        let frame = decode(&envelope(&body)).unwrap();
        assert_eq!(frame.addr, "watch-2");
        assert_eq!(frame.payload_text, body);
        assert_eq!(decode(&envelope(&json!(body).to_string())).unwrap().payload_text, body);
        assert!(decode(&envelope(&"a".repeat(8193))).is_none());
        assert!(decode(r#"{"payloadText":"{}"}"#).is_none());
        assert!(decode(r#"{"addr":"","pkgName":"org.example.game","payloadText":"{}"}"#).is_none());
    }

    #[test]
    fn address_formatting_does_not_change_the_target() {
        assert!(same_address("aa-bb-cc", " AA:BB:CC"));
        assert!(!same_address("aa-bb-cc", "aa:bb:cd"));
    }
}
