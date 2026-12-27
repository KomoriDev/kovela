//! 手环 ↔ 插件消息协议（rank-docs/protocol.md）的解析与构造。纯函数，不碰宿主接口。

use base64::Engine;
use serde_json::{Map, Number, Value, json};
use sha2::{Digest, Sha256};

pub const PROTOCOL: u64 = 1;
/// 插件拒收超过这个长度的上行消息。
pub const MAX_INCOMING: usize = 8 * 1024;
const MAX_SCORES: usize = 8;
const MAX_META_BYTES: usize = 128;
const MAX_PROGRESS_BYTES: usize = 2 * 1024;
const MAX_HAVE: usize = 64;
/// 一片头像 base64 的最大长度。
pub const AVATAR_CHUNK: usize = 2400;

#[derive(Debug, Clone, PartialEq)]
pub struct WatchScore {
    pub cid: String,
    pub board: String,
    pub value: Number,
    pub at: u64,
    pub dur: Option<u64>,
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatchProgress {
    pub base: u64,
    /// 手环有未上传的修改时才有：(数据, 修改时间)。
    pub data: Option<(Value, u64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Hello,
    Sync { scores: Vec<WatchScore>, progress: Option<WatchProgress> },
    Board { board: String, period: String, limit: u32, around: bool, avatars: bool, have: Vec<String> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub id: String,
    pub game: String,
    pub device_model: String,
    pub request: Request,
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    /// 不是 KovelaRank 的消息。
    NotOurs,
    /// 是 KovelaRank 的消息但不合法；带上 id 与 game 时可以回一条错误。
    Bad { id: String, game: String, message: String },
    Ok(Message),
}

pub fn is_request_id(id: &str) -> bool {
    (8..=40).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub fn is_client_id(id: &str) -> bool {
    (16..=40).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub fn is_board_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
}

/// 快应用包名：字母开头，至少两段，段内是字母、数字、下划线。
pub fn is_package(name: &str) -> bool {
    if name.is_empty() || name.len() > 128 || !name.as_bytes()[0].is_ascii_alphabetic() {
        return false;
    }
    let parts: Vec<&str> = name.split('.').collect();
    parts.len() >= 2
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
}

pub fn is_avatar_hash(hash: &str) -> bool {
    hash.len() == 8 && hash.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// 头像指纹：PNG 字节 SHA-256 的前 8 个十六进制字符。
pub fn avatar_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

fn as_u64(value: Option<&Value>) -> Option<u64> {
    let value = value?;
    value.as_u64().or_else(|| {
        value
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 9.0e15)
            .map(|n| n as u64)
    })
}

/// 固件有时把对象序列化后再包一层 `{"payloadText": "..."}`。
fn unwrap(raw: &str) -> Option<Map<String, Value>> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let value = match value.get("payloadText").and_then(Value::as_str) {
        Some(inner) if value.get("ar").is_none() => serde_json::from_str(inner).ok()?,
        _ => value,
    };
    match value {
        Value::Object(map) => Some(map),
        // 有的路径会再多套一层字符串。
        Value::String(inner) => match serde_json::from_str(&inner).ok()? {
            Value::Object(map) => Some(map),
            _ => None,
        },
        _ => None,
    }
}

pub fn parse(raw: &str) -> Parsed {
    if raw.len() > MAX_INCOMING {
        return Parsed::NotOurs;
    }
    let Some(map) = unwrap(raw) else { return Parsed::NotOurs };
    let Some(version) = map.get("ar") else { return Parsed::NotOurs };
    let id = map.get("id").and_then(Value::as_str).unwrap_or("");
    let game = map.get("game").and_then(Value::as_str).unwrap_or("");
    if !is_request_id(id) || !is_package(game) {
        return Parsed::NotOurs;
    }
    let bad = |message: &str| Parsed::Bad { id: id.into(), game: game.into(), message: message.into() };
    match version.as_u64() {
        Some(PROTOCOL) => {}
        Some(v) if v > PROTOCOL => return bad("手环应用使用了更新的协议，请在 AstroBox 中更新 Kovela 插件"),
        _ => return bad("协议版本不正确"),
    }
    let request = match map.get("type").and_then(Value::as_str) {
        Some("hello") => Request::Hello,
        Some("sync") => match parse_sync(&map) {
            Ok(request) => request,
            Err(message) => return bad(message),
        },
        Some("board") => match parse_board(&map) {
            Ok(request) => request,
            Err(message) => return bad(message),
        },
        // 下行类型（welcome、avatar……）或者未知类型：不是发给插件的请求。
        _ => return Parsed::NotOurs,
    };
    let device_model = match map.get("deviceModel") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) if s.chars().count() <= 64 && !s.chars().any(char::is_control) =>
            s.split_whitespace().collect::<Vec<_>>().join(" "),
        _ => return bad("设备型号不合法"),
    };
    Parsed::Ok(Message { id: id.into(), game: game.into(), device_model, request })
}

fn parse_sync(map: &Map<String, Value>) -> Result<Request, &'static str> {
    let list = match map.get("scores") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) => list.clone(),
        Some(_) => return Err("scores 必须是数组"),
    };
    if list.len() > MAX_SCORES {
        return Err("一次最多上传 8 条成绩");
    }
    let mut scores = Vec::with_capacity(list.len());
    for item in list {
        let cid = item.get("cid").and_then(Value::as_str).filter(|v| is_client_id(v)).ok_or("成绩 id 不合法")?;
        let board = item.get("board").and_then(Value::as_str).filter(|v| is_board_id(v)).ok_or("榜单 id 不合法")?;
        let value = match item.get("value") {
            Some(Value::Number(number)) if number.as_f64().is_some_and(f64::is_finite) => number.clone(),
            _ => return Err("成绩必须是有限数值"),
        };
        let at = as_u64(item.get("at")).ok_or("成绩缺少时间")?;
        let dur = as_u64(item.get("dur"));
        let meta = match item.get("meta") {
            None | Some(Value::Null) => None,
            Some(meta @ Value::Object(_)) if meta.to_string().len() <= MAX_META_BYTES => Some(meta.clone()),
            Some(_) => return Err("meta 必须是对象且不超过 128 字节"),
        };
        scores.push(WatchScore { cid: cid.into(), board: board.into(), value, at, dur, meta });
    }
    let progress = match map.get("progress") {
        None | Some(Value::Null) => None,
        Some(Value::Object(section)) => {
            let base = as_u64(section.get("base")).unwrap_or(0);
            let data = match section.get("data") {
                None | Some(Value::Null) => None,
                Some(data @ Value::Object(_)) if data.to_string().len() <= MAX_PROGRESS_BYTES => {
                    Some((data.clone(), as_u64(section.get("at")).unwrap_or(0)))
                }
                Some(_) => return Err("进度必须是对象且不超过 2 KiB"),
            };
            Some(WatchProgress { base, data })
        }
        Some(_) => return Err("progress 必须是对象"),
    };
    Ok(Request::Sync { scores, progress })
}

fn parse_board(map: &Map<String, Value>) -> Result<Request, &'static str> {
    let board = map.get("board").and_then(Value::as_str).filter(|v| is_board_id(v)).ok_or("榜单 id 不合法")?;
    let period = map.get("period").and_then(Value::as_str).unwrap_or("all");
    if !matches!(period, "all" | "week" | "day") {
        return Err("period 只能是 all、week 或 day");
    }
    let limit = as_u64(map.get("limit")).unwrap_or(10).clamp(1, 20) as u32;
    let around = map.get("around").and_then(Value::as_bool).unwrap_or(false);
    let avatars = map.get("avatars").and_then(Value::as_bool).unwrap_or(true);
    let have = map
        .get("have")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .filter(|hash| is_avatar_hash(hash))
                .take(MAX_HAVE)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok(Request::Board { board: board.into(), period: period.into(), limit, around, avatars, have })
}

// ───────────────────────────── 下行消息 ─────────────────────────────

fn envelope(id: &str, kind: &str) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("ar".into(), json!(PROTOCOL));
    map.insert("id".into(), json!(id));
    map.insert("type".into(), json!(kind));
    map
}

fn finish(map: Map<String, Value>) -> String {
    Value::Object(map).to_string()
}

/// 手环上显示的昵称最多 16 个字符。
pub fn short_name(name: &str) -> String {
    let trimmed = name.trim();
    let short: String = trimmed.chars().take(16).collect();
    if short.is_empty() { "玩家".into() } else { short }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerInfo {
    pub name: String,
    pub avatar: String,
    pub badge: Option<u8>,
}

impl PlayerInfo {
    fn to_json(&self) -> Value {
        let mut info = json!({ "name": short_name(&self.name), "avatar": self.avatar });
        if let Some(badge) = self.badge { info["badge"] = json!(badge); }
        info
    }
}

pub fn error(id: &str, code: &str, message: &str) -> String {
    let mut map = envelope(id, "error");
    map.insert("code".into(), json!(code));
    map.insert("message".into(), json!(message));
    finish(map)
}

pub fn wait(id: &str, reason: &str) -> String {
    let mut map = envelope(id, "wait");
    map.insert("reason".into(), json!(reason));
    finish(map)
}

pub struct BoardInfo<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub order: &'a str,
    pub format: &'a str,
}

pub fn welcome(
    id: &str,
    ready: Result<(), (&str, &str)>,
    player: Option<&PlayerInfo>,
    boards: Option<&[BoardInfo]>,
) -> String {
    let mut map = envelope(id, "welcome");
    map.insert("ready".into(), json!(ready.is_ok()));
    if let Err((code, message)) = ready {
        map.insert("code".into(), json!(code));
        map.insert("message".into(), json!(message));
    }
    if let Some(player) = player {
        map.insert("player".into(), player.to_json());
    }
    if let Some(boards) = boards {
        let list: Vec<Value> = boards
            .iter()
            .map(|b| json!({ "id": b.id, "name": b.name, "order": b.order, "format": b.format }))
            .collect();
        map.insert("boards".into(), Value::Array(list));
    }
    finish(map)
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScoreStatus {
    Accepted { best: Option<Number>, rank: Option<u64> },
    Duplicate { best: Option<Number>, rank: Option<u64> },
    Rejected(String),
    Retry,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProgressReply {
    Saved(u64),
    Unchanged,
    Updated { rev: u64, data: Value, at: u64 },
    Conflict { rev: u64, data: Value, at: u64 },
}

pub fn sync_result(
    id: &str,
    results: &[(String, ScoreStatus)],
    progress: Option<&ProgressReply>,
    player: Option<&PlayerInfo>,
) -> String {
    let mut map = envelope(id, "sync-result");
    let list: Vec<Value> = results
        .iter()
        .map(|(cid, status)| {
            let mut item = Map::new();
            item.insert("cid".into(), json!(cid));
            match status {
                ScoreStatus::Accepted { best, rank } | ScoreStatus::Duplicate { best, rank } => {
                    let name = if matches!(status, ScoreStatus::Accepted { .. }) { "accepted" } else { "duplicate" };
                    item.insert("status".into(), json!(name));
                    if let Some(best) = best {
                        item.insert("best".into(), Value::Number(best.clone()));
                    }
                    if let Some(rank) = rank {
                        item.insert("rank".into(), json!(rank));
                    }
                }
                ScoreStatus::Rejected(reason) => {
                    item.insert("status".into(), json!("rejected"));
                    item.insert("reason".into(), json!(reason));
                }
                ScoreStatus::Retry => {
                    item.insert("status".into(), json!("retry"));
                }
            }
            Value::Object(item)
        })
        .collect();
    map.insert("results".into(), Value::Array(list));
    if let Some(progress) = progress {
        let value = match progress {
            ProgressReply::Saved(rev) => json!({ "status": "saved", "rev": rev }),
            ProgressReply::Unchanged => json!({ "status": "unchanged" }),
            ProgressReply::Updated { rev, data, at } => json!({ "status": "updated", "rev": rev, "data": data, "at": at }),
            ProgressReply::Conflict { rev, data, at } => json!({ "status": "conflict", "rev": rev, "data": data, "at": at }),
        };
        map.insert("progress".into(), value);
    }
    if let Some(player) = player {
        map.insert("player".into(), player.to_json());
    }
    finish(map)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub rank: u64,
    pub name: String,
    pub score: Number,
    pub avatar: String,
    pub badge: Option<u8>,
    pub me: bool,
}

/// 榜单回复。条目太多、消息超过 4 KiB 时从末尾裁掉。
pub fn board_result(
    id: &str,
    board: &str,
    period: &str,
    device_model: &str,
    total: u64,
    rows: &[Row],
    me: Option<(u64, Number)>,
    avatars: usize,
) -> String {
    let mut count = rows.len();
    loop {
        let mut map = envelope(id, "board-result");
        map.insert("board".into(), json!(board));
        map.insert("period".into(), json!(period));
        if !device_model.is_empty() { map.insert("deviceModel".into(), json!(device_model)); }
        map.insert("total".into(), json!(total));
        let entries: Vec<Value> = rows[..count]
            .iter()
            .map(|row| {
                let mut item = json!({ "r": row.rank, "n": short_name(&row.name), "s": row.score, "a": row.avatar });
                if let Some(badge) = row.badge { item["b"] = json!(badge); }
                if row.me {
                    item["me"] = json!(1);
                }
                item
            })
            .collect();
        map.insert("entries".into(), Value::Array(entries));
        if let Some((rank, score)) = &me {
            map.insert("me".into(), json!({ "r": rank, "s": score }));
        }
        map.insert("avatars".into(), json!(avatars));
        let text = finish(map);
        if text.len() <= 4 * 1024 || count == 0 {
            return text;
        }
        count -= 1;
    }
}

/// 把一张头像切成若干条 `avatar` 消息。
pub fn avatar_chunks(id: &str, hash: &str, png: &[u8]) -> Vec<String> {
    let encoded = base64::engine::general_purpose::STANDARD.encode(png);
    let parts: Vec<&str> = encoded
        .as_bytes()
        .chunks(AVATAR_CHUNK)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or(""))
        .collect();
    let count = parts.len();
    parts
        .iter()
        .enumerate()
        .map(|(index, data)| {
            let mut map = envelope(id, "avatar");
            map.insert("h".into(), json!(hash));
            map.insert("i".into(), json!(index));
            map.insert("c".into(), json!(count));
            map.insert("d".into(), json!(data));
            finish(map)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "com.example.game";

    #[test]
    fn ignores_foreign_messages() {
        assert_eq!(parse(r#"{"v":1,"id":"abcdefgh12","type":"hello"}"#), Parsed::NotOurs);
        assert_eq!(parse("not json"), Parsed::NotOurs);
        assert_eq!(parse(r#"{"ar":1,"id":"abcdefgh12","type":"welcome","game":"com.example.game"}"#), Parsed::NotOurs);
        assert_eq!(parse(r#"{"ar":1,"id":"short","type":"hello","game":"com.example.game"}"#), Parsed::NotOurs);
    }

    #[test]
    fn parses_hello_inside_payload_text() {
        let inner = json!({"ar":1,"id":"abcdefgh12","type":"hello","game":GAME}).to_string();
        let raw = json!({ "payloadText": inner }).to_string();
        match parse(&raw) {
            Parsed::Ok(message) => {
                assert_eq!(message.request, Request::Hello);
                assert_eq!(message.game, GAME);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parses_sync() {
        let raw = json!({
            "ar":1,"id":"abcdefgh12","type":"sync","game":GAME,"deviceModel":"  Xiaomi  Band 10 ",
            "scores":[{"cid":"m4x1c0z9a8s7d6f5","board":"classic","value":1280,"at":1764254400000u64,"dur":1000,"meta":{"f":1}}],
            "progress":{"base":3,"data":{"level":12},"at":5}
        })
        .to_string();
        let Parsed::Ok(message) = parse(&raw) else { panic!() };
        let Request::Sync { scores, progress } = message.request else { panic!() };
        assert_eq!(message.device_model, "Xiaomi Band 10");
        assert_eq!(scores[0].value, Number::from(1280));
        assert_eq!(scores[0].dur, Some(1000));
        assert_eq!(progress, Some(WatchProgress { base: 3, data: Some((json!({"level":12}), 5)) }));
    }

    #[test]
    fn rejects_bad_sync() {
        let raw = json!({"ar":1,"id":"abcdefgh12","type":"sync","game":GAME,"scores":[{"cid":"x","board":"a","value":1,"at":1}]}).to_string();
        assert!(matches!(parse(&raw), Parsed::Bad { .. }));
        let raw = json!({"ar":2,"id":"abcdefgh12","type":"hello","game":GAME}).to_string();
        match parse(&raw) {
            Parsed::Bad { message, .. } => assert!(message.contains("更新")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parses_board_with_defaults() {
        let raw = json!({"ar":1,"id":"abcdefgh12","type":"board","game":GAME,"board":"classic","limit":99,"have":["03bd77e0","bad"]}).to_string();
        let Parsed::Ok(message) = parse(&raw) else { panic!() };
        assert_eq!(
            message.request,
            Request::Board {
                board: "classic".into(),
                period: "all".into(),
                limit: 20,
                around: false,
                avatars: true,
                have: vec!["03bd77e0".into()],
            }
        );
    }

    #[test]
    fn board_result_fits_in_four_kib() {
        let rows: Vec<Row> = (1..=20)
            .map(|rank| Row {
                rank,
                name: "名字很长很长很长很长很长很长很长很长很长".into(),
                score: Number::from(rank * 1000),
                avatar: "03bd77e0".into(),
                badge: (rank != 1).then_some(24),
                me: rank == 2,
            })
            .collect();
        let text = board_result("abcdefgh12", "classic", "all", "小米手环 10", 532, &rows, Some((2, Number::from(2000))), 0);
        assert!(text.len() <= 4096);
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["entries"][1]["me"], 1);
        assert_eq!(value["entries"][1]["b"], 24);
        assert!(value["entries"][0].get("b").is_none());
        assert_eq!(value["deviceModel"], "小米手环 10");
        assert_eq!(value["entries"][0]["n"].as_str().unwrap().chars().count(), 16);
    }

    #[test]
    fn avatar_chunks_round_trip() {
        let png: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let hash = avatar_hash(&png);
        assert!(is_avatar_hash(&hash));
        let chunks = avatar_chunks("abcdefgh12", &hash, &png);
        assert_eq!(chunks.len(), 3);
        let mut joined = String::new();
        for chunk in &chunks {
            let value: Value = serde_json::from_str(chunk).unwrap();
            assert_eq!(value["c"], 3);
            assert!(value["d"].as_str().unwrap().len() <= AVATAR_CHUNK);
            joined.push_str(value["d"].as_str().unwrap());
        }
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(joined).unwrap(), png);
    }

    #[test]
    fn welcome_badge_is_optional_and_independent_of_avatar() {
        let mut player = PlayerInfo { name: "A".into(), avatar: String::new(), badge: Some(6) };
        let welcome_player = |p: &PlayerInfo| {
            serde_json::from_str::<Value>(&welcome("abcdefgh12", Ok(()), Some(p), None)).unwrap()["player"].take()
        };
        assert_eq!(welcome_player(&player), json!({"name":"A","avatar":"","badge":6}));
        player.badge = None;
        assert_eq!(welcome_player(&player), json!({"name":"A","avatar":""}));
    }

    #[test]
    fn sync_result_shape() {
        let text = sync_result(
            "abcdefgh12",
            &[
                ("a".into(), ScoreStatus::Accepted { best: Some(Number::from(5)), rank: Some(2) }),
                ("b".into(), ScoreStatus::Rejected("OUT_OF_RANGE".into())),
                ("c".into(), ScoreStatus::Retry),
            ],
            Some(&ProgressReply::Saved(4)),
            Some(&PlayerInfo { name: "Komorebi".into(), avatar: "9f2c4e1a".into(), badge: Some(3) }),
        );
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["results"][0]["rank"], 2);
        assert_eq!(value["results"][1]["reason"], "OUT_OF_RANGE");
        assert_eq!(value["results"][2]["status"], "retry");
        assert_eq!(value["progress"], json!({"status":"saved","rev":4}));
        assert_eq!(value["player"]["avatar"], "9f2c4e1a");
        assert_eq!(value["player"]["badge"], 3);
    }

    #[test]
    fn validates_packages() {
        assert!(is_package("com.komoridev.watermelon"));
        assert!(!is_package("watermelon"));
        assert!(!is_package("com..x"));
        assert!(!is_package("1com.x"));
    }
}
