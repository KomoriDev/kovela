//! Pushes are hints only: a newly opened page always requests a fresh projection.
use crate::{activation, rank};
use serde_json::{Value, json};
use std::cell::Cell;

const MAX_BYTES: usize = 256 * 1024;
thread_local! {
    static REVISION: Cell<u64> = const { Cell::new(0) };
}

pub(crate) fn changed(topic: &str) {
    let revision = REVISION.with(|counter| {
        let next = counter.get() + 1;
        counter.set(next);
        next
    });
    #[cfg(not(test))]
    {
        let event = json!({ "revision": revision, "topic": topic });
        // A page can disconnect between a request and its completion.
        let _ = crate::astrobox::psys_web_v5::host::emit("app.changed", &event.to_string());
    }
    #[cfg(test)]
    let _ = (revision, topic);
}

pub(crate) fn request(method: &str, raw: &str) -> Result<String, String> {
    if raw.len() > MAX_BYTES { return Err("请求内容过大".into()); }
    let payload: Value = serde_json::from_str(raw).map_err(|_| "请求格式不正确")?;
    if !payload.is_null() && !payload.is_object() { return Err("请求参数必须是对象".into()); }
    let value = match method.split_once('.') {
        Some(("app", "snapshot")) if payload.is_null() => json!({
            "version": env!("CARGO_PKG_VERSION"),
            "revision": REVISION.get(),
            "activation": activation::snapshot(),
            "rank": rank::snapshot(),
        }),
        Some(("rank", _)) => rank::request(method, payload)?,
        Some(("activation" | "devices" | "offline" | "service", _)) => activation::request(method, payload)?,
        _ => return Err("不支持的插件操作".into()),
    };
    let result = value.to_string();
    if result.len() > MAX_BYTES { return Err("返回内容过大，请减少一次读取的数据量".into()); }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_recovers_even_when_no_listener_received_the_push() {
        let read = || serde_json::from_str::<Value>(&request("app.snapshot", "null").unwrap()).unwrap();
        let before = read();
        request("service.toggle", "null").unwrap();
        let after = read();
        assert!(after["revision"].as_u64() > before["revision"].as_u64());
        assert_eq!(after["activation"]["locked"], false);
        assert_eq!(after["rank"]["settings"]["consent"], false);
        assert_eq!(read(), after);
    }

    #[test]
    fn rejects_host_access_and_invalid_messages_before_dispatch() {
        for method in ["account.getCurrent", "host.emit", "activation.arbitrary", "rank.arbitrary"] {
            assert!(request(method, "null").is_err());
        }
        assert!(request("app.snapshot", "[").is_err());
        assert!(request("activation.lookupAccount", "[]").is_err());
        let mut padded = "null".to_string();
        padded.extend(std::iter::repeat_n(' ', MAX_BYTES - 4));
        assert!(request("app.snapshot", &padded).is_ok());
        padded.push(' ');
        assert!(request("app.snapshot", &padded).is_err());
    }
}
