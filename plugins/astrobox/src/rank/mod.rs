//! KovelaRank AstroBox 插件（API Level 4）。
//!
//! - 手环上的快应用通过互联通道把成绩、进度、看榜请求发过来（rank-docs/protocol.md），
//!   插件补上 AstroBox 账号身份，转交给排行榜服务（rank-docs/api.md），再把结果回给手环。
//! - 插件页面可以浏览所有已登记游戏的排行榜，并管理隐私授权、服务地址与开发者模式。

use crate::astrobox::psys_host_v4::{account, device, dialog, interconnect, register, timer, ui};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

mod api;
mod avatar;
mod badge;
mod management;
mod format;
mod local;
pub(crate) mod model;
mod net;
mod protocol;
mod store;
mod view;

use api::{ApiError, Backend, Game, Leaderboard, Profile, PutProgress, Submission};
use protocol::{Message, Parsed, PlayerInfo, ProgressReply, Request, Row, ScoreStatus};
use store::{SavedSession, Settings};

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 一次看榜最多给手环发几张新头像。
const MAX_AVATARS_PER_BOARD: usize = 10;
const MAX_AVATAR_BYTES: usize = 8 * 1024;
const AVATAR_CACHE: usize = 128;
const ACTIVITY_LINES: usize = 6;

const TIMER_REFRESH: &str = "refresh";
const TIMER_BOARD: &str = "board";
const TIMER_PROFILE: &str = "profile";
const TIMER_REMOVE_AVATAR: &str = "remove-avatar";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Info,
    Success,
    Error,
}

/// 设备与快应用包名的一条互联路由。
#[derive(Clone, Debug, PartialEq)]
struct Route {
    addr: String,
    package: String,
}

#[derive(Default)]
pub struct State {
    root: Option<String>,
    pub settings: Settings,
    pub games: Vec<Game>,
    routes: Vec<Route>,
    pub devices: Vec<(String, String)>,
    pub profile: Option<Profile>,
    avatars: BTreeMap<String, Vec<u8>>,
    portraits: avatar::Portraits,
    board_version: u64,

    pub selected_game: Option<String>,
    pub selected_board: Option<String>,
    pub device_model: String,
    pub device_models: Vec<String>,
    pub period: String,
    pub board: Option<Leaderboard>,
    pub board_error: String,
    pub loading_board: bool,
    pub refreshing: bool,
    pub message: String,
    pub tone: Tone,
    pub settings_open: bool,
    pub server_input: String,
    pub dev_input: String,
    /// 在用户同意之前发来请求的游戏，用来在页面上提示。
    pub consent_asked_by: Option<String>,
    pub activity: Vec<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|state| f(&mut state.borrow_mut()))
}

fn backend() -> Backend {
    with(|s| {
        if s.settings.is_local() {
            Backend::Local(s.settings.dev_games.clone())
        } else {
            Backend::Remote(s.settings.server.trim().to_string())
        }
    })
}

fn save_settings() {
    let settings = with(|s| s.settings.clone());
    store::save(store::SETTINGS_FILE, &settings);
}

fn notify(message: impl Into<String>, tone: Tone) {
    with(|s| {
        s.message = message.into();
        s.tone = tone;
    });
    render();
}

fn log_activity(line: String) {
    with(|s| {
        s.activity.insert(0, line);
        s.activity.truncate(ACTIVITY_LINES);
    });
}

fn render() {
    let root = with(|s| s.root.clone());
    if let Some(root) = root {
        let element = with(|s| view::page(s));
        ui::render(&root, element);
    }
}

fn schedule(payload: &str, delay_ms: u64) {
    let _ = timer::set_timeout(delay_ms, &format!("rank:{payload}"));
}

pub fn game_name(state: &State, package: &str) -> String {
    state
        .games
        .iter()
        .find(|game| game.id == package)
        .map(|game| game.name.clone())
        .unwrap_or_else(|| package.to_string())
}

/// UI 事件的输入值：可能是裸字符串，也可能是 `{"value": ...}`。
fn event_text(payload: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(payload) else { return payload.to_string() };
    let field = value.get("value").or_else(|| value.get("text")).or_else(|| value.get("data"));
    match field {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => value.as_str().unwrap_or(payload).to_string(),
    }
}

// ───────────────────────────── 互联通道 ─────────────────────────────

/// 往手环发一条消息。互联消息里没有发送方设备，所以发给所有注册过这个包名的设备；
/// 每次发送前补注册一次，宿主的回包路由可能只认最近一次注册。
async fn reply(package: &str, text: String) -> bool {
    let mut targets: Vec<String> = with(|s| {
        s.routes.iter().filter(|route| route.package == package).map(|route| route.addr.clone()).collect()
    });
    if targets.is_empty() {
        targets = with(|s| s.devices.iter().map(|(addr, _)| addr.clone()).collect());
    }
    let mut delivered = false;
    for addr in targets {
        let _ = register::register_interconnect_recv(addr.clone(), package.to_string()).await;
        if interconnect::send_qaic_message(addr, package.to_string(), text.clone()).await.is_ok() {
            delivered = true;
        }
    }
    delivered
}

/// 读游戏目录，给所有已连接设备注册互联接收。
async fn refresh() {
    if with(|s| s.refreshing) { return; }
    with(|s| s.refreshing = true);
    render();
    let devices: Vec<(String, String)> = device::get_connected_device_list()
        .await
        .into_iter()
        .map(|info| (info.addr, info.name))
        .collect();
    let catalog = backend().games(&[]).await;
    let (games, error) = match catalog {
        Ok(games) => (Some(games), None),
        Err(error) => (None, Some(error)),
    };
    let packages: Vec<String> = with(|s| {
        if let Some(games) = &games {
            s.games = games.clone();
        }
        let mut list: Vec<String> = s.games.iter().map(|game| game.id.clone()).collect();
        list.extend(s.settings.dev_games.iter().cloned());
        list.sort();
        list.dedup();
        list
    });
    let mut routes = Vec::new();
    for (addr, _) in &devices {
        for package in &packages {
            if register::register_interconnect_recv(addr.clone(), package.clone()).await.is_ok() {
                routes.push(Route { addr: addr.clone(), package: package.clone() });
            }
        }
    }
    let need_board = with(|s| {
        s.devices = devices;
        s.routes = routes;
        s.refreshing = false;
        if s.selected_game.as_ref().is_none_or(|id| !packages.contains(id)) {
            s.selected_game = s
                .games
                .iter()
                .find(|game| !game.boards.is_empty())
                .or(s.games.first())
                .map(|game| game.id.clone())
                .or_else(|| packages.first().cloned());
            s.selected_board = None;
            s.device_model.clear();
            s.device_models.clear();
        }
        pick_board(s);
        s.root.is_some() && s.selected_board.is_some()
    });
    match error {
        Some(error) => notify(format!("读取游戏列表失败：{}", error.message), Tone::Error),
        None => render(),
    }
    if need_board {
        load_board(SessionMode::Refresh).await;
    } else if visible() && with(|s| s.settings.consent) {
        // 未登记游戏或当前游戏尚无榜单时，仍能刷新、管理本人资料。
        match session(None, SessionMode::Refresh).await {
            Ok(_) => { render(); load_portraits(); }
            Err(refusal) => notify(refusal.message, Tone::Error),
        }
    }
}

/// 选中游戏后，选一个存在的榜单与周期。
fn pick_board(s: &mut State) {
    let Some(game) = s.selected_game.as_ref().and_then(|id| s.games.iter().find(|g| &g.id == id)) else {
        s.selected_board = None;
        return;
    };
    let board = s
        .selected_board
        .as_ref()
        .and_then(|id| game.boards.iter().find(|b| &b.id == id))
        .or(game.boards.first());
    s.selected_board = board.map(|b| b.id.clone());
    if let Some(board) = board {
        if !board.periods.contains(&s.period) {
            s.period = board.periods.first().cloned().unwrap_or_else(|| "all".into());
        }
    }
}

// ───────────────────────────── 账号与会话 ─────────────────────────────

/// 处理手环请求时的上下文：需要等用户授权时先回一条 `wait`。
#[derive(Clone)]
struct Ctx {
    id: String,
    game: String,
}

struct Refusal {
    code: &'static str,
    message: String,
}

impl Refusal {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Refusal { code, message: message.into() }
    }

    fn api(error: &ApiError) -> Self {
        let code = match error.protocol_code() {
            "UNKNOWN_GAME" => "UNKNOWN_GAME",
            "UNKNOWN_BOARD" => "UNKNOWN_BOARD",
            "RATE_LIMITED" => "RATE_LIMITED",
            "FORBIDDEN" => "FORBIDDEN",
            "BAD_REQUEST" => "BAD_REQUEST",
            "SERVER_UNREACHABLE" => "SERVER_UNREACHABLE",
            _ => "SERVER_ERROR",
        };
        Refusal::new(code, error.message.clone())
    }
}

fn profile_from(host: account::Profile) -> Profile {
    Profile { id: host.id, name: host.name, username: host.username, avatar: host.avatar, source: host.source }
}

/// 当前登录的 AstroBox 账号。首次调用会弹出授权提示。
async fn current_profile(ctx: Option<&Ctx>) -> Result<Profile, Refusal> {
    if let Some(ctx) = ctx {
        reply(&ctx.game, protocol::wait(&ctx.id, "AUTHORIZING")).await;
    }
    match account::get_current().await {
        Ok(Some(host)) => {
            let profile = profile_from(host);
            let accepted = with(|s| {
                if !s.settings.accept_account(&profile.source, &profile.id) {
                    s.board = None;
                    s.activity.clear();
                    s.profile = None;
                    s.portraits.clear();
                    return false;
                }
                s.profile = Some(profile.clone());
                true
            });
            if !accepted {
                save_settings();
                render();
                return Err(Refusal::new("CONSENT_REQUIRED", "账号已切换，请在 Kovela 中重新开启排行榜"));
            }
            Ok(profile)
        }
        Ok(None) => {
            with(|s| s.profile = None);
            Err(Refusal::new("NOT_SIGNED_IN", "请先在 AstroBox 中登录账号"))
        }
        Err(reason) => {
            with(|s| s.profile = None);
            Err(Refusal::new("PERMISSION_DENIED", format!("无法读取 AstroBox 账号：{}", reason.chars().take(60).collect::<String>())))
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SessionMode {
    Reuse,
    Refresh,
    Renew,
    RemoveAvatar,
}

fn cache_session(s: &mut State, saved: &mut SavedSession, hidden: bool) {
    if hidden { saved.player.badge = None; }
    if hidden != s.settings.hidden {
        s.board = None;
    } else if let Some(board) = &mut s.board {
        if let Some(entry) = board.entries.iter_mut().find(|e| e.player.id == saved.player.id) {
            entry.player.clone_from(&saved.player);
        }
    }
    s.settings.hidden = hidden;
    s.settings.session = Some(saved.clone());
}

// 只应用原账号、原服务上仍然有效的响应。隐藏时不能把之前的徽章带进 welcome。
fn update_player(s: &mut State, saved: &mut SavedSession, me: api::CurrentPlayer) -> bool {
    if me.player.id != saved.player.id || s.settings.server != saved.server || !s.settings.consent || s.profile.is_none()
        || s.settings.session.as_ref() != Some(&*saved) { return false; }
    if me.hidden != s.settings.hidden || saved.player != me.player {
        saved.player = me.player;
        cache_session(s, saved, me.hidden);
    }
    true
}

fn apply_change(mut saved: SavedSession, me: api::CurrentPlayer) -> bool {
    if !with(|s| {
        if !update_player(s, &mut saved, me) { return false; }
        s.board_version += 1;
        s.loading_board = false;
        s.board = None;
        true
    }) { return false; }
    save_settings();
    schedule(TIMER_BOARD, 1);
    true
}

/// 拿一个可用的会话；没有就用账号资料新建。
async fn session(ctx: Option<&Ctx>, mode: SessionMode) -> Result<SavedSession, Refusal> {
    if !with(|s| s.settings.consent) {
        if let Some(ctx) = ctx {
            with(|s| s.consent_asked_by = Some(ctx.game.clone()));
            render();
        }
        return Err(Refusal::new("CONSENT_REQUIRED", "请先在 AstroBox 的 Kovela 插件的排行榜里同意公开昵称"));
    }
    // 复用登录会话，但不能用缓存的账号猜测宿主当前是谁。
    let service = backend();
    // 冷启动时手环可能先发 board 或 sync，没有先发 hello。
    let refresh = mode == SessionMode::Refresh || (ctx.is_some() && with(|s| s.profile.is_none()));
    let mut profile = current_profile(ctx).await?;
    if service != backend() { return Err(Refusal::new("CONSENT_REQUIRED", "排行榜服务已切换，请重试")); }
    let account = store::account_key(&profile.source, &profile.id);
    let saved = with(|s| {
        if refresh && s.settings.server == store::OFFICIAL_SERVER {
            if let Some(saved) = &mut s.settings.session { saved.player.badge = None; }
        }
        s.settings.session.as_ref().filter(|saved| {
            matches!(mode, SessionMode::Reuse | SessionMode::Refresh)
                && saved.server == s.settings.server
                && saved.account == account
                && saved.expires_at > now_ms() + 60_000
        }).cloned()
    });
    if let Some(mut saved) = saved {
        if !refresh || saved.server != store::OFFICIAL_SERVER { return Ok(saved); }
        // 令牌有效期长于会员展示状态。刷新和手环 hello 都要取当前资料，即使本人未上榜。
        if saved.can_manage {
            match api::current_player(&saved.token).await {
                Ok(me) => {
                    if !with(|s| update_player(s, &mut saved, me)) {
                        return Err(Refusal::new("CONSENT_REQUIRED", "排行榜身份已变更，请重试"));
                    }
                    return Ok(saved);
                }
                Err(error) if error.status == 401 => {}
                Err(error) => return Err(Refusal::api(&error)),
            }
        }
        // 同步终端无权 GET /players/me，只能通过会话读取公开资料，不重新上传头像。
        profile.avatar = None;
    }
    let share_avatar = with(|s| s.settings.share_avatar);
    let created = service.session(&profile, share_avatar, mode == SessionMode::RemoveAvatar).await.map_err(|e| Refusal::api(&e))?;
    if service != backend() || !with(|s| s.settings.consent && s.settings.share_avatar == share_avatar
        && s.profile.as_ref().is_some_and(|p| p.source == profile.source && p.id == profile.id)) {
        return Err(Refusal::new("CONSENT_REQUIRED", "排行榜设置已变更，请重试"));
    }
    let saved = with(|s| {
        let mut saved = SavedSession {
            server: s.settings.server.clone(),
            account,
            can_manage: created.can_manage,
            token: created.token,
            expires_at: created.expires_at,
            player: created.player,
        };
        cache_session(s, &mut saved, created.hidden);
        saved
    });
    save_settings();
    Ok(saved)
}

fn player_info(saved: &SavedSession) -> PlayerInfo {
    let hash = saved
        .player
        .avatar
        .as_ref()
        .map(|avatar| avatar.hash.clone())
        .filter(|hash| protocol::is_avatar_hash(hash))
        .unwrap_or_default();
    PlayerInfo { name: saved.player.name.clone(), avatar: hash, badge: saved.player.badge }
}

// ───────────────────────────── 手环请求 ─────────────────────────────

fn known_game(package: &str) -> bool {
    with(|s| s.games.iter().any(|game| game.id == package) || s.settings.dev_games.iter().any(|id| id == package))
}

pub(super) async fn on_watch_message(raw: &str) -> bool {
    let message = match protocol::parse(raw) {
        Parsed::NotOurs => return false,
        Parsed::Bad { id, game, message } => {
            reply(&game, protocol::error(&id, "BAD_REQUEST", &message)).await;
            return true;
        }
        Parsed::Ok(message) => message,
    };
    if !known_game(&message.game) {
        // 服务端目录可能刚更新：重读一次再判断。
        refresh().await;
        if !known_game(&message.game) {
            let text = protocol::error(&message.id, "UNKNOWN_GAME", "这个游戏还没有接入 Kovela 排行榜");
            reply(&message.game, text).await;
            return true;
        }
    }
    // 仅在需要兜底时查询当前连接，不使用刷新页面时留下的旧设备列表。
    let Some(model) = model::resolve(&message, async {
        crate::with_deadline(device::get_connected_device_list(), std::time::Duration::from_secs(2))
            .await.unwrap_or_default()
    }).await else {
        let text = protocol::error(&message.id, "MODEL_UNSUPPORTED", "无法确认设备型号，请切换全部型号");
        reply(&message.game, text).await;
        return true;
    };
    match message.request.clone() {
        Request::Hello => on_hello(&message).await,
        Request::Sync { scores, progress } => on_sync(&message, model, scores, progress).await,
        Request::Board { board, period, limit, around, avatars, have } => {
            on_board(&message, model, &board, &period, limit, around, avatars, &have).await
        }
    }
    true
}

async fn on_hello(message: &Message) {
    let ctx = Ctx { id: message.id.clone(), game: message.game.clone() };
    let boards: Vec<api::Board> = with(|s| {
        s.games.iter().find(|game| game.id == message.game).map(|game| game.boards.clone()).unwrap_or_default()
    });
    let infos: Vec<protocol::BoardInfo> = boards
        .iter()
        .map(|b| protocol::BoardInfo { id: &b.id, name: &b.name, order: &b.order, format: &b.format })
        .collect();
    let text = match session(Some(&ctx), SessionMode::Refresh).await {
        Ok(saved) => protocol::welcome(&message.id, Ok(()), Some(&player_info(&saved)), Some(&infos)),
        Err(refusal) => protocol::welcome(&message.id, Err((refusal.code, &refusal.message)), None, Some(&infos)),
    };
    reply(&message.game, text).await;
}

fn status_of(result: Option<&api::ScoreResult>) -> ScoreStatus {
    match result {
        Some(result) => match result.status.as_str() {
            "accepted" => ScoreStatus::Accepted { best: result.best.clone(), rank: result.rank },
            "duplicate" => ScoreStatus::Duplicate { best: result.best.clone(), rank: result.rank },
            "rejected" => ScoreStatus::Rejected(result.reason.clone().unwrap_or_else(|| "REJECTED".into())),
            _ => ScoreStatus::Retry,
        },
        None => ScoreStatus::Retry,
    }
}

async fn on_sync(message: &Message, model: &str, scores: Vec<protocol::WatchScore>, progress: Option<protocol::WatchProgress>) {
    let ctx = Ctx { id: message.id.clone(), game: message.game.clone() };
    let game = message.game.as_str();
    let submissions: Vec<Submission> = scores
        .into_iter()
        .map(|score| Submission {
            client_id: score.cid,
            board: score.board,
            value: score.value,
            achieved_at: score.at,
            device_model: model.to_owned(),
            duration_ms: score.dur,
            meta: score.meta,
        })
        .collect();

    let mut attempt = 0;
    let (saved, results) = loop {
        let mode = if attempt > 0 { SessionMode::Renew } else { SessionMode::Reuse };
        let saved = match session(Some(&ctx), mode).await {
            Ok(saved) => saved,
            Err(refusal) => {
                reply(game, protocol::error(&message.id, refusal.code, &refusal.message)).await;
                return;
            }
        };
        if submissions.is_empty() {
            break (saved, Vec::new());
        }
        match backend().submit(&saved.token, game, &submissions).await {
            Ok(results) => break (saved, results),
            Err(error) if error.status == 401 && attempt == 0 => attempt += 1,
            Err(error) => {
                let refusal = Refusal::api(&error);
                reply(game, protocol::error(&message.id, refusal.code, &refusal.message)).await;
                log_activity(format!("{}：上传失败（{}）", with(|s| game_name(s, game)), error.message));
                render();
                return;
            }
        }
    };
    let statuses: Vec<(String, ScoreStatus)> = submissions
        .iter()
        .map(|item| (item.client_id.clone(), status_of(results.iter().find(|r| r.client_id == item.client_id))))
        .collect();

    let progress_reply = match progress {
        Some(section) if saved.can_manage => sync_progress(&saved.token, game, section).await,
        Some(_) => None,
        None => None,
    };

    let text = protocol::sync_result(&message.id, &statuses, progress_reply.as_ref(), Some(&player_info(&saved)));
    reply(game, text).await;

    let accepted = statuses.iter().filter(|(_, s)| matches!(s, ScoreStatus::Accepted { .. })).count();
    if accepted > 0 || progress_reply.is_some() {
        let name = with(|s| game_name(s, game));
        let mut line = format!("{name}：上传 {accepted} 条成绩");
        if matches!(progress_reply, Some(ProgressReply::Saved(_))) {
            line.push_str("，已保存进度");
        }
        log_activity(line);
        // 正在看这个游戏的榜：顺手刷新。
        if visible() && with(|s| s.selected_game.as_deref() == Some(game)) && accepted > 0 {
            schedule(TIMER_BOARD, 1);
        }
        render();
    }
}

/// 进度同步失败不影响成绩：返回 None，手环保留本地修改，下次再传。
async fn sync_progress(token: &str, game: &str, section: protocol::WatchProgress) -> Option<ProgressReply> {
    let backend = backend();
    match section.data {
        Some((data, at)) => {
            let mut base = section.base;
            for _ in 0..2 {
                match backend.put_progress(token, game, base, &data, at).await {
                    Ok(PutProgress::Saved(rev)) => return Some(ProgressReply::Saved(rev)),
                    Ok(PutProgress::Conflict(current)) => match current.data {
                        Some(remote) => {
                            return Some(ProgressReply::Conflict { rev: current.rev, data: remote, at: current.updated_at });
                        }
                        // 服务端版本更新了但没有数据（比如被清空）：以它为基线直接覆盖。
                        None => base = current.rev,
                    },
                    Err(_) => return None,
                }
            }
            None
        }
        None => match backend.get_progress(token, game).await {
            Ok(current) if current.rev > section.base => match current.data {
                Some(data) => Some(ProgressReply::Updated { rev: current.rev, data, at: current.updated_at }),
                None => Some(ProgressReply::Unchanged),
            },
            Ok(_) => Some(ProgressReply::Unchanged),
            Err(_) => None,
        },
    }
}

/// 下载一张 48 像素头像并校验指纹与大小。
async fn fetch_avatar(hash: &str) -> Option<Vec<u8>> {
    if let Some(bytes) = with(|s| s.avatars.get(hash).cloned()) {
        return Some(bytes);
    }
    let bytes = backend().avatar(hash, 48).await.ok()?;
    if bytes.len() > MAX_AVATAR_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || protocol::avatar_hash(&bytes) != hash {
        return None;
    }
    with(|s| {
        if s.avatars.len() >= AVATAR_CACHE {
            let first = s.avatars.keys().next().cloned();
            if let Some(first) = first {
                s.avatars.remove(&first);
            }
        }
        s.avatars.insert(hash.to_string(), bytes.clone());
    });
    Some(bytes)
}

// 仅未开启排行榜时允许匿名看榜。账号读取失败不再被误报为「我还未上榜」。
#[allow(clippy::too_many_arguments)]
async fn read_board(ctx: Option<&Ctx>, game: &str, board: &str, period: &str, limit: u32, around: bool, model: &str, mode: SessionMode) -> Result<Leaderboard, Refusal> {
    let signed_in = with(|s| s.settings.consent);
    let mut retry = false;
    loop {
        let token = if signed_in { Some(session(ctx, if retry { SessionMode::Renew } else { mode }).await?.token) } else { None };
        match backend().entries(token.as_deref(), game, board, period, limit, around, model, ctx.is_none()).await {
            Err(e) if signed_in && e.status == 401 && !retry => retry = true,
            Err(e) => return Err(Refusal::api(&e)),
            Ok(result) => return Ok(result),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn on_board(message: &Message, model: &str, board: &str, period: &str, limit: u32, around: bool, want_avatars: bool, have: &[String]) {
    let ctx = Ctx { id: message.id.clone(), game: message.game.clone() };
    let game = message.game.as_str();
    let leaderboard = match read_board(Some(&ctx), game, board, period, limit, around, model, SessionMode::Reuse).await {
        Ok(leaderboard) => leaderboard,
        Err(refusal) => {
            reply(game, protocol::error(&message.id, refusal.code, &refusal.message)).await;
            return;
        }
    };
    let rows: Vec<Row> = leaderboard
        .entries
        .iter()
        .map(|entry| Row {
            rank: entry.rank,
            name: entry.player.name.clone(),
            score: entry.value.clone(),
            badge: entry.player.badge,
            avatar: entry
                .player
                .avatar
                .as_ref()
                .map(|a| a.hash.clone())
                .filter(|hash| protocol::is_avatar_hash(hash))
                .unwrap_or_default(),
            me: entry.me,
        })
        .collect();
    let mut wanted: Vec<String> = Vec::new();
    if want_avatars {
        for row in &rows {
            if !row.avatar.is_empty() && !have.contains(&row.avatar) && !wanted.contains(&row.avatar) {
                wanted.push(row.avatar.clone());
            }
        }
        wanted.truncate(MAX_AVATARS_PER_BOARD);
    }
    let me = leaderboard.me.as_ref().map(|me| (me.rank, me.value.clone()));
    // Backend::entries 已核对实际筛选范围。旧 SDK 按请求原文校验回包和索引缓存。
    let text = protocol::board_result(&message.id, board, period, &message.device_model, leaderboard.total, &rows, me, wanted.len());
    reply(game, text).await;
    for hash in wanted {
        if let Some(bytes) = fetch_avatar(&hash).await {
            for chunk in protocol::avatar_chunks(&message.id, &hash, &bytes) {
                reply(game, chunk).await;
            }
        }
    }
}

// ───────────────────────────── 插件页面 ─────────────────────────────

// 先呈现成绩，头像按当前榜单分批补齐。只取当前服务的 JPEG，不向外链发送会话。
fn load_portraits() {
    let Backend::Remote(base) = backend() else { return };
    let (version, missing) = with(|s| {
        let mut missing = Vec::new();
        let mut add = |player: &api::Player| {
            if let Some(a) = &player.avatar {
                if avatar::is_portrait(&a.hash) && s.portraits.get(&a.hash).is_none() && !missing.contains(&a.hash) {
                    missing.push(a.hash.clone());
                }
            }
        };
        if let Some(saved) = &s.settings.session {
            if s.settings.consent && s.settings.share_avatar && !s.settings.hidden { add(&saved.player); }
        }
        if let Some(board) = &s.board {
            for entry in &board.entries { add(&entry.player); }
        }
        (s.board_version, missing)
    });
    if missing.is_empty() || !visible() { return; }
    wit_bindgen::spawn(async move {
        let current = || with(|s| s.root.is_some() && s.board_version == version && s.settings.server == base);
        for pair in missing.chunks(2) {
            if !current() { break; }
            let (one, two) = futures_util::future::join(avatar::download(&base, &pair[0]), async {
                match pair.get(1) {
                    Some(hash) => avatar::download(&base, hash).await,
                    None => None,
                }
            }).await;
            if !current() { break; }
            let changed = with(|s| {
                let mut changed = false;
                for (hash, bytes) in pair.iter().zip([one, two]) {
                    if let Some(bytes) = bytes { changed |= s.portraits.insert(hash, &bytes); }
                }
                changed
            });
            if changed { render(); }
        }
    });
}

async fn load_board(mode: SessionMode) {
    let target = with(|s| {
        let game = s.selected_game.clone()?;
        let board = s.selected_board.clone()?;
        s.loading_board = true;
        s.board_version += 1;
        Some((game, board, s.period.clone(), s.device_model.clone(), s.board_version))
    });
    let Some((game, board, period, model, version)) = target else { return };
    render();
    let result = read_board(None, &game, &board, &period, 50, false, &model, mode).await;
    if with(|s| s.board_version != version) { return; }
    with(|s| {
        s.loading_board = false;
        // 等待期间用户换了选择：丢弃旧结果。
        if s.selected_game.as_deref() != Some(game.as_str())
            || s.selected_board.as_deref() != Some(board.as_str())
            || s.period != period
            || s.device_model != model
        {
            return;
        }
        match result {
            Ok(mut leaderboard) => {
                s.device_models = std::mem::take(&mut leaderboard.device_models);
                if !model.is_empty() && !s.device_models.contains(&model) {
                    s.device_models.push(model.clone());
                }
                if let Some(saved) = &mut s.settings.session {
                    if let Some(mine) = leaderboard.entries.iter().find(|e| e.me && e.player.id == saved.player.id) {
                        saved.player = mine.player.clone();
                    }
                }
                s.board = Some(leaderboard);
                s.board_error.clear();
            }
            Err(error) => {
                s.board = None;
                s.board_error = if error.code == "UNKNOWN_BOARD" { "这个榜单还没有成绩".into() } else { error.message };
            }
        }
    });
    render();
    load_portraits();
}

async fn load_profile(remove_avatar: bool) {
    if !with(|s| s.settings.consent) {
        return;
    }
    match session(None, if remove_avatar { SessionMode::RemoveAvatar } else { SessionMode::Renew }).await {
        Ok(saved) => {
            if !saved.can_manage {
                notify("已关联同一账号的排行榜。管理资料请在设置中恢复凭据。", Tone::Info);
            } else if with(|s| s.settings.share_avatar && !s.settings.hidden) && saved.player.avatar.is_none() {
                notify("未获取到可用头像，仍可同步成绩", Tone::Info);
            } else if remove_avatar && saved.player.avatar.is_some() {
                notify("头像移除失败，请稍后重试", Tone::Error);
            } else {
                notify("排行榜资料已同步", Tone::Success);
            }
            if visible() { load_board(SessionMode::Reuse).await; }
        }
        Err(refusal) => notify(refusal.message, Tone::Error),
    }
}

async fn confirm(title: &str, content: &str, action: &str) -> bool {
    let result = dialog::show_dialog(
        dialog::DialogType::Alert,
        dialog::DialogStyle::Website,
        dialog::DialogInfo {
            title: title.into(),
            content: content.into(),
            buttons: vec![
                dialog::DialogButton { id: "cancel".into(), primary: false, content: "取消".into() },
                dialog::DialogButton { id: "ok".into(), primary: true, content: action.into() },
            ],
        },
    )
    .await;
    result.clicked_btn_id == "ok"
}

async fn delete_my_data() {
    if !confirm("删除我的数据", "将从排行榜服务删除你在所有游戏里的成绩和进度，无法恢复。", "删除").await {
        return;
    }
    let saved = match session(None, SessionMode::Reuse).await {
        Ok(saved) => saved,
        Err(refusal) => return notify(refusal.message, Tone::Error),
    };
    match backend().delete_me(&saved.token).await {
        Ok(()) => {
            with(|s| {
                s.board_version += 1;
                s.loading_board = false;
                s.portraits.clear();
                s.settings.session = None;
                s.settings.consent = false;
                s.settings.hidden = false;
                s.profile = None;
                s.board = None;
            });
            save_settings();
            notify("已删除你在排行榜上的全部数据", Tone::Success);
            schedule(TIMER_BOARD, 1);
        }
        Err(error) => notify(format!("删除失败：{}", error.message), Tone::Error),
    }
}

fn parse_packages(text: &str) -> Result<Vec<String>, String> {
    let mut list = Vec::new();
    for part in text.split([',', '，', '\n', ' ', ';']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if !protocol::is_package(part) {
            return Err(format!("「{part}」不是合法的快应用包名"));
        }
        if !list.iter().any(|item| item == part) {
            list.push(part.to_string());
        }
    }
    Ok(list)
}

fn valid_server(text: &str) -> bool {
    text.eq_ignore_ascii_case("local") || net::split_base(text).is_some_and(|(https, host, _)| {
        https || matches!(host.split(':').next(), Some("localhost" | "127.0.0.1"))
    })
}

/// 点击之类的 UI 事件：先改状态并重画，耗时的部分交给计时器或在返回前执行。
pub(super) async fn on_ui(id: &str, event: ui::Event, payload: &str) {
    match (id, event) {
        ("server-input", _) => with(|s| s.server_input = event_text(payload)),
        ("dev-input", _) => with(|s| s.dev_input = event_text(payload)),
        ("game-select", ui::Event::Change) => {
            let value = event_text(payload);
            with(|s| {
                s.selected_game = Some(value);
                s.selected_board = None;
                s.device_model.clear();
                s.device_models.clear();
                s.board = None;
                s.board_error.clear();
                pick_board(s);
            });
            render();
            schedule(TIMER_BOARD, 1);
        }
        ("board-select", ui::Event::Change) => {
            let value = event_text(payload);
            with(|s| {
                s.selected_board = Some(value);
                s.device_model.clear();
                s.device_models.clear();
                s.board = None;
                pick_board(s);
            });
            render();
            schedule(TIMER_BOARD, 1);
        }
        ("model-select", ui::Event::Change) => {
            let value = event_text(payload);
            let Some(model) = value.strip_prefix("model:") else { return };
            if !with(|s| {
                if model == s.device_model || (!model.is_empty() && !s.device_models.iter().any(|m| m == model)) { return false; }
                s.device_model = model.into();
                s.board = None;
                s.board_error.clear();
                true
            }) { return; }
            render();
            schedule(TIMER_BOARD, 1);
        }
        (_, ui::Event::Click) => on_click(id).await,
        _ => {}
    }
}

async fn on_click(id: &str) {
    if let Some(period) = id.strip_prefix("period:") {
        with(|s| {
            s.period = period.to_string();
            s.board = None;
        });
        render();
        schedule(TIMER_BOARD, 1);
        return;
    }
    match id {
        "refresh" => {
            with(|s| s.message.clear());
            schedule(TIMER_REFRESH, 1);
        }
        "consent-accept" | "consent-name" => {
            with(|s| {
                s.settings.consent = true;
                s.settings.share_avatar = id == "consent-accept";
                s.consent_asked_by = None;
            });
            save_settings();
            notify("正在同步排行榜资料…", Tone::Info);
            schedule(TIMER_PROFILE, 1);
        }
        "management-export" | "management-restore" => management::handle(id).await,
        "badge-link" | "badge-remove" => badge::handle(id == "badge-remove").await,
        "avatar-update" | "avatar-remove" if with(|s| s.settings.consent) => {
            with(|s| {
                s.board_version += 1;
                s.loading_board = false;
                s.settings.share_avatar = id == "avatar-update";
                s.settings.session = None;
            });
            save_settings();
            notify("正在更新头像…", Tone::Info);
            schedule(if id == "avatar-remove" { TIMER_REMOVE_AVATAR } else { TIMER_PROFILE }, 1);
        }
        "consent-revoke" => {
            with(|s| {
                s.settings.consent = false;
                s.settings.consent_account = None;
                s.settings.session = None;
                s.profile = None;
                s.board = None;
                s.board_version += 1;
                s.loading_board = false;
            });
            save_settings();
            notify("已停止本机上传，其他终端不受影响。已上传的成绩仍保留。", Tone::Info);
            schedule(TIMER_BOARD, 1);
        }
        "settings-toggle" => {
            with(|s| {
                s.settings_open = !s.settings_open;
                s.server_input = s.settings.server.clone();
                s.dev_input = s.settings.dev_games.join(", ");
            });
            render();
        }
        "server-save" => {
            let input = with(|s| s.server_input.trim().trim_end_matches('/').to_string());
            if !valid_server(&input) {
                return notify("服务地址应为 https://… 或 local", Tone::Error);
            }
            with(|s| {
                s.board_version += 1;
                s.loading_board = false;
                s.portraits.clear();
                s.settings.server = input;
                s.settings.consent_account = None;
                s.device_model.clear();
                s.device_models.clear();
                s.settings.session = None;
                s.settings.consent = false;
                s.settings.hidden = false;
                s.profile = None;
                s.games.clear();
                s.board = None;
            });
            save_settings();
            notify("服务地址已保存", Tone::Success);
            schedule(TIMER_REFRESH, 1);
        }
        "dev-save" => match parse_packages(&with(|s| s.dev_input.clone())) {
            Ok(list) => {
                let count = list.len();
                with(|s| s.settings.dev_games = list);
                save_settings();
                notify(format!("开发者模式：{count} 个快应用"), Tone::Success);
                schedule(TIMER_REFRESH, 1);
            }
            Err(message) => notify(message, Tone::Error),
        },
        "hide-toggle" => {
            let hidden = !with(|s| s.settings.hidden);
            let saved = match session(None, SessionMode::Reuse).await {
                Ok(saved) => saved,
                Err(refusal) => return notify(refusal.message, Tone::Error),
            };
            match backend().set_hidden(&saved, hidden).await {
                Ok(me) => {
                    if !apply_change(saved, me) { return; }
                    notify(if hidden { "你已从所有榜单隐藏，成绩仍会继续保存" } else { "你已重新出现在榜单上" }, Tone::Success);
                }
                Err(error) => notify(format!("设置失败：{}", error.message), Tone::Error),
            }
        }
        "delete-me" => delete_my_data().await,
        "help" => dialog::open_url(&format!("{}/rank", crate::server_origin())),
        _ => {}
    }
}

pub(super) async fn on_timer(body: &str) {
    if !visible() && (body != TIMER_REFRESH || !with(|s| s.settings.consent)) { return; }
    match body {
        TIMER_REFRESH => refresh().await,
        TIMER_BOARD => load_board(SessionMode::Reuse).await,
        TIMER_PROFILE => load_profile(false).await,
        TIMER_REMOVE_AVATAR => load_profile(true).await,
        _ => {}
    }
}

pub(super) fn init() {
    let settings: Settings = store::load(store::SETTINGS_FILE);
    with(|s| {
        s.settings = settings;
        s.period = "all".into();
    });
    device_changed();
}

pub(super) fn device_changed() {
    if visible() || with(|s| s.settings.consent) {
        schedule(TIMER_REFRESH, 1);
    }
}

pub(super) fn visible() -> bool { with(|s| s.root.is_some()) }

pub(super) fn open(root: String) {
    with(|s| {
        s.root = Some(root);
        s.profile = None;
        s.board = None;
    });
    render();
    schedule(TIMER_REFRESH, 1);
}

pub(super) fn close() {
    with(|s| {
        s.root = None;
        s.board_version += 1;
        s.loading_board = false;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ui_event_values() {
        assert_eq!(event_text(r#"{"value":"com.a.b"}"#), "com.a.b");
        assert_eq!(event_text("plain"), "plain");
        assert_eq!(crate::timer_body(r#"{"payload":"rank:board"}"#), "rank:board");
    }

    #[test]
    fn parses_developer_packages() {
        assert_eq!(parse_packages("com.a.b, com.c.d，com.a.b").unwrap(), vec!["com.a.b", "com.c.d"]);
        assert!(parse_packages("not-a-package").is_err());
        assert!(parse_packages("").unwrap().is_empty());
    }

    #[test]
    fn checks_server_addresses() {
        assert!(valid_server("local"));
        assert!(valid_server("https://rank.example.com/v1"));
        assert!(!valid_server("rank.example.com"));
    }

    #[test]
    fn badge_management_and_refresh_are_scoped_to_the_official_account() {
        let mut state = State::default();
        state.profile = Some(Profile { id: "1".into(), source: "host".into(), name: "A".into(), username: None, avatar: None });
        state.settings.consent = true;
        assert!(state.settings.accept_account("host", "1"));
        let mut saved = SavedSession {
            server: store::OFFICIAL_SERVER.into(), account: store::account_key("host", "1"), can_manage: true,
            token: "one".into(), expires_at: 100,
            player: api::Player { id: "alice".into(), name: "A".into(), avatar: None, badge: Some(6) },
        };
        state.settings.server = saved.server.clone();
        cache_session(&mut state, &mut saved, false);
        assert_eq!(player_info(&saved).badge, Some(6));
        let hidden = api::CurrentPlayer { player: saved.player.clone(), hidden: true };
        assert!(update_player(&mut state, &mut saved, hidden));
        assert_eq!(player_info(&saved).badge, None);
        assert!(badge::manager(&state).is_some()); // 隐藏时仍可解绑。
        state.settings.session.as_mut().unwrap().can_manage = false;
        assert!(badge::manager(&state).is_none());
        state.settings.session = Some(SavedSession { account: store::account_key("host", "2"), ..saved.clone() });
        assert!(badge::manager(&state).is_none());
        let stale = api::CurrentPlayer { player: saved.player.clone(), hidden: false };
        assert!(!update_player(&mut state, &mut saved, stale));
        for server in ["local", "https://rank.example.com/v1", "https://kovela.komoridevs.icu/api/kovela-rank/v1/other"] {
            state.settings.server = server.into();
            state.settings.session = Some(SavedSession { server: server.into(), ..saved.clone() });
            assert!(badge::manager(&state).is_none());
            let stale = api::CurrentPlayer { player: api::Player { badge: Some(6), ..saved.player.clone() }, hidden: false };
            assert!(!update_player(&mut state, &mut saved, stale));
            assert!(state.settings.hidden);
        }
    }

    #[test]
    fn maps_score_results() {
        let rejected = api::ScoreResult {
            client_id: "x".into(),
            status: "rejected".into(),
            reason: Some("TOO_FAST".into()),
            best: None,
            rank: None,
        };
        assert_eq!(status_of(Some(&rejected)), ScoreStatus::Rejected("TOO_FAST".into()));
        assert_eq!(status_of(None), ScoreStatus::Retry);
    }
}
