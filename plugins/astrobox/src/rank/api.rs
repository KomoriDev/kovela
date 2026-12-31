//! 远程服务（rank-docs/api.md）的数据类型与客户端。
//!
//! `Backend::Remote` 走 HTTPS；`Backend::Local` 是不联网的本地排行榜，
//! 给还没有服务端的开发者调试整条链路用（见 local.rs）。两者对外是同一组操作。

use super::local;
use super::net::{self, NetError, Verb};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Number, Value, json};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);

fn default_order() -> String {
    "desc".into()
}
fn default_aggregate() -> String {
    "best".into()
}
fn default_format() -> String {
    "integer".into()
}
fn default_periods() -> Vec<String> {
    vec!["all".into()]
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub id: String,
    pub name: String,
    #[serde(default = "default_order")]
    pub order: String,
    #[serde(default = "default_aggregate")]
    pub aggregate: String,
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default = "default_periods")]
    pub periods: Vec<String>,
}

impl Board {
    pub fn auto(id: &str) -> Self {
        Board {
            id: id.into(),
            name: id.into(),
            order: default_order(),
            aggregate: default_aggregate(),
            format: default_format(),
            unit: None,
            periods: vec!["all".into(), "week".into(), "day".into()],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub boards: Vec<Board>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Avatar {
    pub hash: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Player {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub avatar: Option<Avatar>,
    // 会员等级随续费、隐藏和解绑变化，不写入长期保存的会话。
    #[serde(default, skip_serializing, deserialize_with = "super::badge::deserialize")]
    pub badge: Option<u8>,
}

#[derive(Deserialize)]
pub struct CurrentPlayer {
    #[serde(flatten)]
    pub player: Player,
    pub hidden: bool,
    #[serde(default, rename = "badgeLinked")]
    pub badge_linked: bool,
    #[serde(default, rename = "badgeHidden")]
    pub badge_hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub token: String,
    pub expires_at: u64,
    pub player: Player,
    pub can_manage: bool,
    #[serde(default)]
    pub paired: bool,
    #[serde(default)]
    pub badge_linked: bool,
    #[serde(default)]
    pub badge_hidden: bool,
    pub hidden: bool,
}

/// 上传给服务端的 AstroBox 账号资料（`account.get-current`，不含绑定）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub username: Option<String>,
    pub avatar: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Submission {
    pub client_id: String,
    pub board: String,
    pub value: Number,
    pub achieved_at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device_model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScoreResult {
    pub client_id: String,
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub best: Option<Number>,
    #[serde(default)]
    pub rank: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub rank: u64,
    pub player: Player,
    #[serde(default)]
    pub device_model: String,
    pub value: Number,
    #[serde(default)]
    pub achieved_at: u64,
    #[serde(default)]
    pub me: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Mine {
    pub rank: u64,
    pub value: Number,
    #[serde(default)]
    pub achieved_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Leaderboard {
    pub board: Board,
    #[serde(default)]
    pub device_model: String,
    #[serde(default)]
    pub device_models: Vec<String>,
    pub period: String,
    pub total: u64,
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub me: Option<Mine>,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub rev: u64,
    pub data: Option<Value>,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PutProgress {
    Saved(u64),
    Conflict(Progress),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    /// 0 表示没有收到 HTTP 响应。
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, code: &str, message: &str) -> Self {
        ApiError { status, code: code.into(), message: message.into() }
    }

    fn network(error: NetError) -> Self {
        match error {
            NetError::BadUrl => ApiError::new(0, "SERVER_UNREACHABLE", "服务地址不正确，请在 Kovela 插件设置里检查"),
            NetError::Timeout => ApiError::new(0, "SERVER_UNREACHABLE", "连接排行榜服务超时"),
            NetError::Connect | NetError::Body => ApiError::new(0, "SERVER_UNREACHABLE", "无法连接排行榜服务"),
        }
    }

    /// 映射成协议里的错误码（rank-docs/protocol.md）。
    pub fn protocol_code(&self) -> &str {
        match (self.status, self.code.as_str()) {
            (0, _) => "SERVER_UNREACHABLE",
            (_, "UNKNOWN_GAME" | "UNKNOWN_BOARD" | "RATE_LIMITED" | "FORBIDDEN" | "BAD_REQUEST") => &self.code,
            (429, _) => "RATE_LIMITED",
            (403, _) => "FORBIDDEN",
            (400, _) => "BAD_REQUEST",
            _ => "SERVER_ERROR",
        }
    }
}

/// 把非 2xx 响应解析成 `ApiError`；响应体不是约定格式时给一个通用提示。
pub fn parse_error(status: u16, body: &[u8]) -> ApiError {
    #[derive(Deserialize)]
    struct Body {
        error: Inner,
    }
    #[derive(Deserialize)]
    struct Inner {
        code: String,
        message: String,
    }
    match serde_json::from_slice::<Body>(body) {
        Ok(Body { error }) if !error.code.is_empty() => {
            let message = if error.message.trim().is_empty() {
                format!("排行榜服务返回错误（{status}）")
            } else {
                error.message.chars().take(80).collect()
            };
            ApiError { status, code: error.code, message }
        }
        _ => {
            let code = match status {
                401 => "UNAUTHENTICATED",
                403 => "FORBIDDEN",
                404 => "NOT_FOUND",
                426 => "UPGRADE_REQUIRED",
                429 => "RATE_LIMITED",
                _ => "INTERNAL",
            };
            ApiError { status, code: code.into(), message: format!("排行榜服务返回错误（{status}）") }
        }
    }
}

fn parse_ok<T: DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(body).map_err(|_| ApiError::new(200, "INTERNAL", "排行榜服务的响应格式不正确"))
}

/// 查询串里的值只允许这些字符，其余转义。
pub fn encode_component(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

async fn call(verb: Verb, base: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Result<(u16, Vec<u8>), ApiError> {
    let mut headers = Vec::new();
    if let Some(token) = token {
        headers.push(("Authorization", format!("Bearer {token}")));
    }
    let bytes = body.map(|value| value.to_string().into_bytes());
    let reply = net::send(verb, base, path, &headers, bytes.as_deref(), TIMEOUT)
        .await
        .map_err(ApiError::network)?;
    Ok((reply.status, reply.body))
}

async fn json_call<T: DeserializeOwned>(verb: Verb, base: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Result<T, ApiError> {
    let (status, bytes) = call(verb, base, path, token, body).await?;
    if (200..300).contains(&status) {
        parse_ok(&bytes)
    } else {
        Err(parse_error(status, &bytes))
    }
}

async fn empty_call(verb: Verb, base: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Result<(), ApiError> {
    let (status, bytes) = call(verb, base, path, token, body).await?;
    if (200..300).contains(&status) { Ok(()) } else { Err(parse_error(status, &bytes)) }
}

pub(super) async fn current_player(token: &str, binding: &super::badge::Binding) -> Result<CurrentPlayer, ApiError> {
    let mut body = json!({});
    binding.include(super::store::OFFICIAL_SERVER, &mut body);
    let (verb, body) = if body.get("afdianUserId").is_some() { (Verb::Patch, Some(body)) } else { (Verb::Get, None) };
    json_call(verb, super::store::OFFICIAL_SERVER, "/players/me", Some(token), body).await
}

pub(super) async fn set_badge_hidden(token: &str, hidden: bool) -> Result<CurrentPlayer, ApiError> {
    json_call(Verb::Patch, super::store::OFFICIAL_SERVER, "/players/me", Some(token), Some(json!({ "badgeHidden": hidden }))).await
}

#[derive(Deserialize)]
pub struct Receipt {
    pub results: Vec<ScoreResult>,
    #[serde(default, deserialize_with = "super::badge::deserialize")]
    pub badge: Option<u8>,
}

const PAIRING: &str = "/players/me/pairing";

pub(super) async fn pairing_code(token: &str) -> Result<String, ApiError> {
    #[derive(Deserialize)]
    struct Pairing { code: String }
    let reply: Pairing = json_call(Verb::Post, super::store::OFFICIAL_SERVER, PAIRING,
        Some(token), Some(json!({}))).await?;
    Ok(reply.code)
}

pub(super) async fn authorize_device(token: &str, profile: &Profile, key: &str, code: Option<&str>) -> Result<(), ApiError> {
    let mut body = json!({"source":profile.source, "id":profile.id, "ownerKey":key});
    let verb = if let Some(code) = code {
        body["code"] = json!(code);
        Verb::Put
    } else { Verb::Delete };
    empty_call(verb, super::store::OFFICIAL_SERVER, PAIRING, Some(token), Some(body)).await
}

/// 数据去哪里：远程服务，或插件里的本地排行榜。
#[derive(Debug, Clone, PartialEq)]
pub enum Backend {
    /// 服务地址，例如 `https://rank.example.com/v1`。
    Remote(String),
    /// 本地排行榜，带上开发者模式里的包名。
    Local(Vec<String>),
}

impl Backend {
    pub async fn games(&self, packages: &[String]) -> Result<Vec<Game>, ApiError> {
        match self {
            Backend::Remote(base) => {
                #[derive(Deserialize)]
                struct Games {
                    games: Vec<Game>,
                }
                let mut path = String::from("/games");
                if !packages.is_empty() {
                    let list: Vec<String> = packages.iter().take(50).map(|p| encode_component(p)).collect();
                    path.push_str("?packages=");
                    path.push_str(&list.join(","));
                }
                Ok(json_call::<Games>(Verb::Get, base, &path, None, None).await?.games)
            }
            Backend::Local(dev) => local::with(dev, false, |db| Ok(db.games(packages))),
        }
    }

    pub(super) async fn session(&self, profile: &Profile, binding: &super::badge::Binding, share_avatar: bool, remove_avatar: bool) -> Result<Session, ApiError> {
        match self {
            Backend::Remote(base) => {
                let owner = super::store::owner_key(base, &profile.source, &profile.id)
                    .ok_or_else(|| ApiError::new(0, "INTERNAL", "无法保存排行榜身份，请检查插件存储"))?;
                let host = crate::host_install_id_bounded(Duration::from_secs(3)).await;
                let terminal = super::store::terminal_id(host.as_deref(), base, &profile.source, &profile.id)
                    .ok_or_else(|| ApiError::new(0, "INTERNAL", "无法保存终端信息"))?;
                let mut body = json!({"ownerKey": owner, "terminalId": terminal, "profile": {
                    "id": profile.id, "source": profile.source, "name": profile.name
                }});
                binding.include(base, &mut body["profile"]);
                if remove_avatar {
                    body["profile"]["avatarJpeg"] = Value::Null;
                } else if let Some(url) = profile.avatar.as_deref().filter(|_| share_avatar) {
                    // Missing field preserves an existing avatar on transient download failures.
                    if let Some(jpeg) = super::avatar::fetch(url).await {
                        body["profile"]["avatarJpeg"] = Value::String(jpeg);
                    }
                }
                if !super::with(|s| s.settings.consent && s.settings.share_avatar == share_avatar && s.settings.server == *base) {
                    return Err(ApiError::new(403,"FORBIDDEN","排行榜设置已更改，请重试"));
                }
                let jpeg = body["profile"]["avatarJpeg"].as_str().map(str::to_owned);
                let session: Session = json_call(Verb::Post, base, "/sessions", None, Some(body)).await?;
                if let (Some(encoded), Some(portrait)) = (jpeg, &session.player.avatar) {
                    use base64::{Engine, engine::general_purpose::STANDARD};
                    if let Ok(bytes) = STANDARD.decode(encoded) {
                        super::with(|s| {
                            if s.settings.server == *base && s.settings.consent && s.settings.share_avatar {
                                s.portraits.insert(&portrait.hash, &bytes);
                            }
                        });
                    }
                }
                Ok(session)
            }
            Backend::Local(dev) => {
                let mut local_profile = profile.clone();
                if !share_avatar { local_profile.avatar = None; }
                local::with(dev, true, |db| Ok(db.session(&local_profile)))
            }
        }
    }

    pub async fn submit(&self, token: &str, game: &str, scores: &[Submission]) -> Result<Receipt, ApiError> {
        match self {
            Backend::Remote(base) => {
                let path = format!("/games/{}/scores:batch", encode_component(game));
                let body = json!({ "scores": scores });
                json_call(Verb::Post, base, &path, Some(token), Some(body)).await
            }
            Backend::Local(dev) => local::with(dev, true, |db| db.submit(token, game, scores, super::now_ms()))
                .map(|results| Receipt { results, badge: None }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn entries(
        &self,
        token: Option<&str>,
        game: &str,
        board: &str,
        period: &str,
        limit: u32,
        around: bool,
        device_model: &str,
        include_models: bool,
    ) -> Result<Leaderboard, ApiError> {
        match self {
            Backend::Remote(base) => {
                let mut path = format!(
                    "/games/{}/boards/{}/entries?period={}&limit={}{}",
                    encode_component(game),
                    encode_component(board),
                    encode_component(period),
                    limit,
                    if around && token.is_some() { "&around=true" } else { "" },
                );
                if !device_model.is_empty() {
                    path.push_str("&deviceModel=");
                    path.push_str(&encode_component(device_model));
                }
                if include_models { path.push_str("&includeModels=1"); }
                let result: Leaderboard = json_call(Verb::Get, base, &path, token, None).await?;
                if !result.device_model.eq_ignore_ascii_case(device_model) {
                    return Err(ApiError::new(409, "MODEL_UNSUPPORTED", "服务暂不支持同型号榜，请切换全部型号"));
                }
                Ok(result)
            }
            Backend::Local(dev) => local::with(dev, false, |db| db.entries(token, game, board, period, limit, around, device_model, super::now_ms())),
        }
    }

    pub async fn get_progress(&self, token: &str, game: &str) -> Result<Progress, ApiError> {
        match self {
            Backend::Remote(base) => {
                let path = format!("/games/{}/progress/me", encode_component(game));
                json_call(Verb::Get, base, &path, Some(token), None).await
            }
            Backend::Local(dev) => local::with(dev, false, |db| db.get_progress(token, game)),
        }
    }

    pub async fn put_progress(&self, token: &str, game: &str, base_rev: u64, data: &Value, at: u64) -> Result<PutProgress, ApiError> {
        match self {
            Backend::Remote(base) => {
                #[derive(Deserialize)]
                struct Saved {
                    rev: u64,
                }
                let path = format!("/games/{}/progress/me", encode_component(game));
                let body = json!({ "baseRev": base_rev, "data": data, "updatedAt": at });
                let (status, bytes) = call(Verb::Put, base, &path, Some(token), Some(body)).await?;
                match status {
                    200..=299 => Ok(PutProgress::Saved(parse_ok::<Saved>(&bytes)?.rev)),
                    409 => Ok(PutProgress::Conflict(parse_ok::<Progress>(&bytes)?)),
                    _ => Err(parse_error(status, &bytes)),
                }
            }
            Backend::Local(dev) => local::with(dev, true, |db| db.put_progress(token, game, base_rev, data, at)),
        }
    }

    /// 48 或 96 像素的头像 PNG。本地模式没有头像缩略图。
    pub async fn avatar(&self, hash: &str, size: u32) -> Result<Vec<u8>, ApiError> {
        match self {
            Backend::Remote(base) => {
                let path = format!("/avatars/{}.png?size={}", encode_component(hash), size);
                let (status, bytes) = call(Verb::Get, base, &path, None, None).await?;
                if (200..300).contains(&status) { Ok(bytes) } else { Err(parse_error(status, &bytes)) }
            }
            Backend::Local(_) => Err(ApiError::new(404, "NOT_FOUND", "本地模式没有头像缩略图")),
        }
    }

    pub async fn set_hidden(&self, saved: &super::store::SavedSession, hidden: bool) -> Result<CurrentPlayer, ApiError> {
        match self {
            Backend::Remote(base) => {
                let body = Some(json!({ "hidden": hidden }));
                if base == super::store::OFFICIAL_SERVER {
                    return json_call(Verb::Patch, base, "/players/me", Some(&saved.token), body).await;
                }
                empty_call(Verb::Patch, base, "/players/me", Some(&saved.token), body).await?;
            }
            Backend::Local(dev) => local::with(dev, true, |db| db.set_hidden(&saved.token, hidden))?,
        }
        // 本地模式及自定义服务不要求 PATCH 返回玩家资料。
        Ok(CurrentPlayer { player: saved.player.clone(), hidden, badge_linked: false, badge_hidden: false })
    }

    pub async fn verify_key(&self, token: &str, profile: &Profile, key: &str) -> Result<(), ApiError> {
        let Self::Remote(base) = self else { return Err(ApiError::new(400, "BAD_REQUEST", "本地模式不需要管理凭据")) };
        empty_call(Verb::Post, base, "/players/me/verify-key", Some(token),
            Some(json!({"source":profile.source,"id":profile.id,"ownerKey":key}))).await
    }

    pub async fn delete_me(&self, token: &str) -> Result<(), ApiError> {
        match self {
            Backend::Remote(base) => empty_call(Verb::Delete, base, "/players/me", Some(token), None).await,
            Backend::Local(dev) => local::with(dev, true, |db| db.delete_player(token)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_error_bodies() {
        let error = parse_error(404, r#"{"error":{"code":"UNKNOWN_GAME","message":"这个游戏还没有登记"}}"#.as_bytes());
        assert_eq!(error.code, "UNKNOWN_GAME");
        assert_eq!(error.protocol_code(), "UNKNOWN_GAME");
        let error = parse_error(502, b"<html>bad gateway</html>");
        assert_eq!(error.code, "INTERNAL");
        assert_eq!(error.protocol_code(), "SERVER_ERROR");
        assert_eq!(parse_error(429, b"").protocol_code(), "RATE_LIMITED");
    }

    #[test]
    fn deserializes_a_leaderboard() {
        let body = r#"{
            "board":{"id":"classic","name":"经典模式","order":"desc","aggregate":"best","format":"integer","periods":["all","week"]},
            "period":"all","total":532,
            "entries":[{"rank":1,"player":{"id":"p1","name":"西瓜大王","avatar":{"hash":"03bd77e0","url":"https://x/a.png"}},"value":98120,"achievedAt":1}],
            "me":null,"nextCursor":null
        }"#;
        let board: Leaderboard = parse_ok(body.as_bytes()).unwrap();
        assert_eq!(board.entries[0].player.avatar.as_ref().unwrap().hash, "03bd77e0");
        assert_eq!(board.entries[0].value, Number::from(98120));
        assert!(!board.entries[0].me);
    }

    #[test]
    fn keeps_integer_scores_integral() {
        let submission = Submission {
            client_id: "m4x1c0z9a8s7d6f5".into(),
            board: "classic".into(),
            value: Number::from(1280),
            achieved_at: 1,
            device_model: String::new(),
            duration_ms: None,
            meta: None,
        };
        let text = serde_json::to_string(&submission).unwrap();
        assert_eq!(text, r#"{"clientId":"m4x1c0z9a8s7d6f5","board":"classic","value":1280,"achievedAt":1}"#);
    }

    #[test]
    fn encodes_query_components() {
        assert_eq!(encode_component("com.a.b"), "com.a.b");
        assert_eq!(encode_component("a b/c"), "a%20b%2Fc");
    }
}
