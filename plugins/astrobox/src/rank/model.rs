use super::protocol::{Message, Request};
use crate::astrobox::psys_host_v4::device::DeviceInfo;

// Level 4 只有连接名，不能把用户自定义的文本或蓝牙地址当作公开型号。
// 只输出表中常量，代号与手环 SDK 的 productNames 一致。
const MODELS: &[(&str, &[&str])] = &[
    ("Xiaomi Smart Band 9", &["小米手环9", "小米手环9 陶瓷特别版", "miwear.watch.n66cn", "miwear.watch.n66gl"]),
    ("Xiaomi Smart Band 9 NFC", &["小米手环9 NFC", "小米手环9 NFC版", "miwear.watch.n66nfc"]),
    ("Xiaomi Smart Band 9 Pro", &["小米手环9 Pro", "miwear.watch.n67cn"]),
    ("Xiaomi Smart Band 10", &["小米手环10", "miwear.watch.o66cn"]),
    ("Xiaomi Smart Band 10 NFC", &["小米手环10 NFC", "miwear.watch.o66nfc"]),
    ("Xiaomi Smart Band 10 Pro", &["小米手环10 Pro", "miwear.watch.p67cn"]),
    ("Xiaomi Smart Band 11", &["小米手环11", "miwear.watch.q66cn"]),
    ("Xiaomi Smart Band 11 NFC", &["小米手环11 NFC", "miwear.watch.q66nfc"]),
    ("REDMI Watch 4", &["红米手表4", "lchz.watch.n65"]),
    ("REDMI Watch 5", &["红米手表5", "miwear.watch.o65"]),
    ("REDMI Watch 6", &["红米手表6", "miwear.watch.p65"]),
    ("Xiaomi Watch S3", &["小米手表S3", "mijia.watch.n62"]),
    ("Xiaomi Watch S4", &["小米手表S4", "mijia.watch.o62"]),
    ("Xiaomi Watch S4 41mm", &["小米手表S4 41mm", "miwear.watch.o63"]),
    ("Xiaomi Watch S5 46mm", &["小米手表S5 46mm", "miwear.watch.p62"]),
];

pub(crate) fn connected_model(name: &str) -> Option<&'static str> {
    let name = name.trim();
    // 仅允许完整机型后的四位十六进制尾码，不能用前缀匹配（如 10 / 10 Pro）。
    let name = match name.rsplit_once([' ', '_', '-']) {
        Some((base, suffix)) if suffix.len() == 4 && suffix.bytes().all(|b| b.is_ascii_hexdigit()) => base,
        _ => name,
    };
    fn key(s: &str) -> impl Iterator<Item = u8> + '_ {
        s.bytes().filter(|b| *b != b' ').map(|b| b.to_ascii_lowercase())
    }
    MODELS.iter().find_map(|&(model, aliases)| {
        (key(name).eq(key(model)) || aliases.iter().any(|a| key(name).eq(key(a)))).then_some(model)
    })
}

pub(crate) fn placeholder(name: &str) -> bool {
    let mut buf = [0u8; 32];
    let mut len = 0;
    for byte in name.bytes().filter(|b| !b" ._/-".contains(b)) {
        if len == buf.len() { return false; }
        buf[len] = byte.to_ascii_lowercase();
        len += 1;
    }
    // 激活 SDK 会把固件的品牌 Vela 和型号占位值拼在一起。
    let key = std::str::from_utf8(&buf[..len]).unwrap_or_default();
    matches!(key.strip_prefix("vela").unwrap_or(key),
        "" | "ap" | "devproduct" | "unknown" | "unknownmodel" | "unknowndevice" | "unknownwatch" | "unknownband"
        | "na" | "none" | "null" | "undefined" | "default" | "generic" | "device" | "model" | "watch" | "band"
        | "smartwatch" | "smartband" | "wearable" | "未识别" | "未识别型号" | "未识别设备" | "未知" | "未知设备"
        | "未知型号" | "未上报" | "无" | "暂无" | "手环" | "手表" | "设备" | "通用")
}

/// 空串是全榜。None 表示手环明确请求同型号，但无法安全确定范围。
pub(super) async fn resolve(message: &Message, connected: impl Future<Output = Vec<DeviceInfo>>) -> Option<&str> {
    let reported = message.device_model.as_str();
    let scoped = match &message.request {
        Request::Sync { scores, .. } if !scores.is_empty() => false,
        Request::Board { .. } if !reported.is_empty() => true,
        _ => return Some(""),
    };
    if !placeholder(reported) { return Some(reported); }
    // 互联事件没有发送方地址，多台同时连接时不能根据排列顺序猜测。
    let fallback = match connected.await.as_slice() {
        [only] => connected_model(&only.name),
        _ => None,
    };
    fallback.or_else(|| (!scoped).then_some(""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::protocol::{parse, Parsed};
    use futures_util::FutureExt;
    use serde_json::json;
    use std::future::{pending, ready};

    fn request(kind: &str, model: Option<&str>) -> Message {
        let mut raw = json!({
            "ar":1,"id":"abcdefgh12","game":"com.komoridev.watermelon","type":kind,"board":"classic",
            "scores":[{"cid":"m4x1c0z9a8s7d6f5","board":"classic","value":6153,"at":1764254400000u64}]
        });
        if let Some(model) = model { raw["deviceModel"] = json!(model); }
        let Parsed::Ok(message) = parse(&raw.to_string()) else { panic!() };
        message
    }

    fn devices(names: &[&str]) -> Vec<DeviceInfo> {
        names.iter().enumerate().map(|(i, name)| DeviceInfo {
            name: name.to_string(), addr: format!("private-{i}"),
        }).collect()
    }

    #[test]
    fn old_watch_sync_and_scoped_read_share_one_canonical_model() {
        for kind in ["sync", "board"] {
            for label in ["Dev Product", "DEV_product", "AP", "unknown device"] {
                let msg = request(kind, Some(label));
                let connected = ready(devices(&["Redmi Watch 6 A1B2"]));
                assert_eq!(resolve(&msg, connected).now_or_never(), Some(Some("REDMI Watch 6")));
            }
        }
        let sync = request("sync", None);
        assert_eq!(resolve(&sync, ready(devices(&["小米手环 10 Pro"]))).now_or_never(), Some(Some("Xiaomi Smart Band 10 Pro")));
    }

    #[test]
    fn explicit_global_and_valid_models_never_consult_the_host() {
        for kind in ["sync", "board"] {
            let msg = request(kind, Some("Band 9"));
            assert_eq!(resolve(&msg, pending()).now_or_never(), Some(Some("Band 9")));
        }
        let global = request("board", None);
        assert_eq!(resolve(&global, pending()).now_or_never(), Some(Some("")));
    }

    #[test]
    fn ambiguous_or_private_names_cannot_become_public_models_or_false_scoped_results() {
        let sync = request("sync", Some("Dev Product"));
        let board = request("board", Some("Dev Product"));
        for names in [&[][..], &["Alice 的手环"], &["REDMI Watch 6 Alice"], &["REDMI Watch 6", "Xiaomi Smart Band 10"]] {
            assert_eq!(resolve(&sync, ready(devices(names))).now_or_never(), Some(Some("")));
            assert_eq!(resolve(&board, ready(devices(names))).now_or_never(), Some(None));
        }
    }
}
