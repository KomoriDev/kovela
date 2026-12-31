//! KovelaRank AstroBox 后端。互联接收、账号和存储不依赖网页生命周期。
//!
//! - 手环上的快应用通过互联通道把成绩、进度、看榜请求发过来（rank-docs/protocol.md），
//!   插件补上 AstroBox 账号身份，转交给排行榜服务（rank-docs/api.md），再把结果回给手环。
//! - 插件页面可以浏览所有已登记游戏的排行榜，并管理隐私授权、服务地址与开发者模式。

use crate::astrobox::psys_host_v4::{account, device, dialog, timer};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod api;
mod avatar;
mod badge;
mod management;
mod format;
mod local;
pub(crate) mod model;
mod net;
mod protocol;
#[cfg_attr(not(target_os = "wasi"), path = "native_files.rs")]
mod files;
mod store;
mod rpc;

pub(crate) use rpc::{request, snapshot};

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

// 同一时刻只有一项工作能读写会话或本地榜。定时事件只携带唤醒信号，
// 不接收网页传入的操作、凭据或互联路由。
enum Job {
    Register,
    Refresh,
    Board,
    Profile { remove_avatar: bool },
    Management { export: bool },
    Pairing(management::Pairing),
    BadgeHidden(bool),
    Hidden(bool),
    Delete,
    Watch(String, Message),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Tone {
    #[default]
    Info,
    Success,
    Error,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    running: bool,
    requested: bool,
    storage_error: String,
    settings: Settings,
    games: Vec<Game>,
    devices: Vec<String>,
    profile: Option<Profile>,
    pairing_code: Option<(String, u64)>,
    badge_linked: bool,
    badge_hidden: bool,
    binding: badge::Binding,
    avatars: BTreeMap<String, Vec<u8>>,
    portraits: avatar::Portraits,
    board_version: u64,

    selected_game: Option<String>,
    selected_board: Option<String>,
    device_model: String,
    device_models: Vec<String>,
    period: String,
    board: Option<Leaderboard>,
    board_error: String,
    loading_board: bool,
    refreshing: bool,
    message: String,
    tone: Tone,
    consent_asked_by: Option<String>,
    activity: Vec<String>,
}

impl State {
    fn busy(&self) -> bool { self.running || !self.queue.is_empty() }

    fn clear_board(&mut self) {
        self.board_version += 1;
        self.board = None;
        self.board_error.clear();
        self.loading_board = false;
    }

    fn clear_account(&mut self) {
        self.clear_board();
        self.profile = None;
        self.pairing_code = None;
        self.badge_linked = false;
        self.badge_hidden = false;
        self.binding = badge::Binding::Unavailable;
        self.portraits.clear();
        self.avatars.clear();
        self.activity.clear();
        self.consent_asked_by = None;
    }

    fn clear_catalog(&mut self) {
        self.clear_account();
        self.selected_game = None;
        self.selected_board = None;
        self.device_model.clear();
        self.device_models.clear();
        self.period = "all".into();
        self.games.clear();
    }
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

fn save_settings() -> Result<(), String> {
    with(|s| {
        if store::save_settings(&s.settings) { return Ok(()); }
        s.storage_error = "无法保存排行榜设置，已暂停同步。请检查插件存储。".into();
        Err(s.storage_error.clone())
    })
}

fn notify(message: impl Into<String>, tone: Tone) {
    with(|s| {
        s.message = message.into();
        s.tone = tone;
    });
    changed();
}

fn log_activity(line: String) {
    with(|s| {
        s.activity.insert(0, line);
        s.activity.truncate(ACTIVITY_LINES);
    });
}

fn changed() {
    crate::web::changed("rank.changed");
}

fn wake() {
    let _ = timer::set_timeout(1, "rank:run");
}

fn enqueue(job: Job) {
    let start = with(|s| {
        let idle = !s.busy();
        match job {
            Job::Register if s.queue.iter().any(|j| matches!(j, Job::Register | Job::Refresh)) => return false,
            Job::Refresh if s.queue.iter().any(|j| matches!(j, Job::Refresh)) => return false,
            Job::Board if s.queue.iter().any(|j| matches!(j, Job::Refresh | Job::Board)) => return false,
            _ => {}
        }
        s.queue.push_back(job);
        idle
    });
    if start { wake(); }
}

fn game_name(state: &State, package: &str) -> String {
    state
        .games
        .iter()
        .find(|game| game.id == package)
        .map(|game| game.name.clone())
        .unwrap_or_else(|| package.to_string())
}

// ───────────────────────────── 互联通道 ─────────────────────────────

/// 后台只注册路由，不在没有用户操作时打开账号授权或刷新个人资料。
async fn refresh(show_board: bool) {
    with(|s| s.refreshing = true);
    changed();
    let devices = crate::with_deadline(device::get_connected_device_list(), Duration::from_secs(15)).await.unwrap_or_default();
    let catalog = backend().games(&[]).await.and_then(|games| {
        if games.iter().all(|game| protocol::is_package(&game.id)) { Ok(games) }
        else { Err(ApiError::new(200, "INTERNAL", "游戏目录中有无效的快应用包名")) }
    });
    let packages = with(|s| {
        match catalog {
            Ok(games) => s.games = games,
            Err(error) => {
                s.message = format!("读取游戏列表失败：{}", error.message);
                s.tone = Tone::Error;
            }
        }
        let mut list: Vec<String> = s.games.iter().map(|game| game.id.clone()).collect();
        list.extend(s.settings.dev_games.iter().cloned());
        list.sort();
        list.dedup();
        list
    });
    let mut failed = false;
    for device in &devices {
        for package in &packages {
            if crate::device::register(&device.addr, package).await.is_err() { failed = true; }
        }
    }
    let need_board = with(|s| {
        s.devices = devices.into_iter().map(|device| device.name).collect();
        s.refreshing = false;
        if s.selected_game.as_ref().is_none_or(|id| !packages.contains(id)) {
            s.selected_game = s.games.iter().find(|g| !g.boards.is_empty()).or(s.games.first())
                .map(|g| g.id.clone()).or_else(|| packages.first().cloned());
            s.selected_board = None;
            s.clear_board();
            s.device_model.clear();
            s.device_models.clear();
        }
        pick_board(s);
        s.selected_board.is_some()
    });
    if failed { notify("部分手环应用未能连接，请检查设备授权后刷新", Tone::Error); }
    if !show_board { return; }
    if need_board {
        load_board(SessionMode::Refresh).await;
    } else if with(|s| s.settings.consent) {
        // 未登记游戏或当前游戏尚无榜单时，仍能刷新、管理本人资料。
        match session(None, SessionMode::Refresh).await {
            Ok(_) => load_portraits(),
            Err(refusal) => notify(refusal.message, Tone::Error),
        }
    }
}

/// 选中游戏后，选一个存在的榜单与周期。
fn pick_board(s: &mut State) {
    let Some(game) = s.selected_game.as_ref().and_then(|id| s.games.iter().find(|g| &g.id == id)) else {
        s.selected_board = None;
        s.clear_board();
        return;
    };
    let board = s
        .selected_board
        .as_ref()
        .and_then(|id| game.boards.iter().find(|b| &b.id == id))
        .or(game.boards.first());
    let board_changed = s.selected_board.as_deref() != board.map(|b| b.id.as_str());
    let period_changed = board.is_some_and(|b| !b.periods.contains(&s.period));
    if board_changed {
        s.selected_board = board.map(|b| b.id.clone());
        s.device_model.clear();
        s.device_models.clear();
    }
    if period_changed {
        s.period = board.and_then(|b| b.periods.first()).cloned().unwrap_or_else(|| "all".into());
    }
    if board_changed || period_changed { s.clear_board(); }
}

// ───────────────────────────── 账号与会话 ─────────────────────────────

/// 处理手环请求时的上下文：需要等用户授权时先回一条 `wait`。
struct Ctx<'a> {
    addr: &'a str,
    id: &'a str,
    game: &'a str,
}

// 激活或其他应用可能刚注册过接收。按同一条来源路由补注册并回复，绝不广播。
async fn send_to(addr: &str, game: &str, text: String) {
    let _ = crate::device::register(addr, game).await;
    let _ = crate::device::send(addr, game, &text).await;
}

impl Ctx<'_> {
    async fn reply(&self, text: String) { send_to(self.addr, self.game, text).await; }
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

/// 当前登录的 AstroBox 账号。首次调用会弹出授权提示。
async fn current_profile(ctx: Option<&Ctx<'_>>) -> Result<(Profile, badge::Binding), Refusal> {
    if let Some(ctx) = ctx {
        ctx.reply(protocol::wait(ctx.id, "AUTHORIZING")).await;
    }
    let Some(result) = crate::with_deadline(account::get_current(), Duration::from_secs(20)).await else {
        with(State::clear_account);
        return Err(Refusal::new("PERMISSION_DENIED", "读取 AstroBox 账号超时，请重试"));
    };
    match result {
        Ok(Some(host)) => {
            let binding = if with(|s| s.settings.server == store::OFFICIAL_SERVER) {
                badge::Binding::from_host(host.bindings)
            } else { badge::Binding::Unavailable };
            let profile = Profile { id: host.id, name: host.name, username: host.username, avatar: host.avatar, source: host.source };
            let accepted = with(|s| {
                if !s.settings.accept_account(&profile.source, &profile.id) {
                    s.clear_account();
                    return false;
                }
                s.profile = Some(profile.clone());
                true
            });
            if !accepted {
                let _ = save_settings();
                changed();
                return Err(Refusal::new("CONSENT_REQUIRED", "账号已切换，请在 Kovela 中重新开启排行榜"));
            }
            Ok((profile, binding))
        }
        Ok(None) => {
            with(State::clear_account);
            Err(Refusal::new("NOT_SIGNED_IN", "请先在 AstroBox 中登录账号"))
        }
        Err(_) => {
            with(State::clear_account);
            Err(Refusal::new("PERMISSION_DENIED", "无法读取 AstroBox 账号，请检查账号授权"))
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
    s.pairing_code = None;
    s.settings.hidden = hidden;
    s.settings.session = Some(saved.clone());
}

// 只应用原账号、原服务上仍然有效的响应。隐藏时不能把之前的徽章带进 welcome。
fn update_player(s: &mut State, saved: &mut SavedSession, me: api::CurrentPlayer) -> bool {
    if me.player.id != saved.player.id || s.settings.server != saved.server || !s.settings.consent || s.profile.is_none()
        || s.settings.session.as_ref() != Some(&*saved) { return false; }
    s.badge_linked = me.badge_linked;
    s.badge_hidden = me.badge_hidden;
    if me.hidden != s.settings.hidden || saved.player != me.player {
        saved.player = me.player;
        cache_session(s, saved, me.hidden);
    }
    true
}

fn apply_change(mut saved: SavedSession, me: api::CurrentPlayer) -> bool {
    if !with(|s| {
        if !update_player(s, &mut saved, me) { return false; }
        s.clear_board();
        true
    }) { return false; }
    if save_settings().is_err() { return false; }
    enqueue(Job::Board);
    true
}

/// 拿一个可用的会话；没有就用账号资料新建。
async fn session(ctx: Option<&Ctx<'_>>, mode: SessionMode) -> Result<SavedSession, Refusal> {
    if !with(|s| s.settings.consent) {
        if let Some(ctx) = ctx {
            with(|s| s.consent_asked_by = Some(ctx.game.into()));
            changed();
        }
        return Err(Refusal::new("CONSENT_REQUIRED", "请先在 AstroBox 的 Kovela 插件的排行榜里同意公开昵称"));
    }
    // 复用登录会话，但不能用缓存的账号猜测宿主当前是谁。
    let service = backend();
    // 冷启动时手环可能先发 board 或 sync，没有先发 hello。
    let cold = with(|s| s.profile.is_none());
    let (mut profile, binding) = current_profile(ctx).await?;
    let refresh = mode == SessionMode::Refresh || cold || with(|s| s.binding != binding);
    if service != backend() { return Err(Refusal::new("CONSENT_REQUIRED", "排行榜服务已切换，请重试")); }
    let account = store::account_key(&profile.source, &profile.id);
    let saved = with(|s| {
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
            match api::current_player(&saved.token, &binding).await {
                Ok(me) => {
                    if !with(|s| {
                        if !update_player(s, &mut saved, me) { return false; }
                        s.binding = binding;
                        true
                    }) {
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
    let created = service.session(&profile, &binding, share_avatar, mode == SessionMode::RemoveAvatar).await.map_err(|e| Refusal::api(&e))?;
    if service != backend() || !with(|s| s.settings.consent && s.settings.share_avatar == share_avatar
        && s.profile.as_ref().is_some_and(|p| p.source == profile.source && p.id == profile.id)) {
        return Err(Refusal::new("CONSENT_REQUIRED", "排行榜设置已变更，请重试"));
    }
    let saved = with(|s| {
        let mut saved = SavedSession {
            server: s.settings.server.clone(),
            account,
            can_manage: created.can_manage,
            paired: created.paired,
            token: created.token,
            expires_at: created.expires_at,
            player: created.player,
        };
        s.badge_linked = created.badge_linked;
        s.badge_hidden = created.badge_hidden;
        s.binding = binding;
        cache_session(s, &mut saved, created.hidden);
        saved
    });
    save_settings().map_err(|error| Refusal::new("SERVER_ERROR", error))?;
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

/// 包名来自宿主。连错误回包都不能以手环正文里的 game 选路。
pub(crate) async fn on_watch_message(addr: &str, package: &str, raw: &str) -> bool {
    let message = match protocol::parse(raw) {
        Parsed::NotOurs => return false,
        Parsed::Bad { id, game, message } => {
            if game == package {
                send_to(addr, package, protocol::error(&id, "BAD_REQUEST", &message)).await;
            }
            return true;
        }
        Parsed::Ok(message) if message.game == package => message,
        Parsed::Ok(_) => return true,
    };
    if with(|s| !s.storage_error.is_empty()) {
        send_to(addr, package, protocol::error(&message.id, "SERVER_ERROR", "排行榜存储不可用")).await;
        return true;
    }
    if with(|s| s.queue.len() >= 8) {
        send_to(addr, package, protocol::error(&message.id, "BUSY", "排行榜正在处理其他操作，请稍后再试")).await;
        return true;
    }
    let wait = with(|s| s.busy()).then(|| protocol::wait(&message.id, "CONNECTING"));
    enqueue(Job::Watch(addr.into(), message));
    if let Some(text) = wait { send_to(addr, package, text).await; }
    true
}

async fn handle_watch(addr: &str, message: Message) {
    let ctx = Ctx { addr, id: &message.id, game: &message.game };
    if !known_game(ctx.game) {
        ctx.reply(protocol::wait(ctx.id, "CONNECTING")).await;
        refresh(false).await;
        if !known_game(ctx.game) {
            ctx.reply(protocol::error(ctx.id, "UNKNOWN_GAME", "这个游戏还没有接入 Kovela 排行榜")).await;
            return;
        }
    }
    let Some(model) = model::resolve(&message.device_model, &message.request, addr, async {
        crate::with_deadline(device::get_connected_device_list(), Duration::from_secs(2)).await.unwrap_or_default()
    }).await else {
        ctx.reply(protocol::error(ctx.id, "MODEL_UNSUPPORTED", "无法确认设备型号，请切换全部型号")).await;
        return;
    };
    match message.request {
        Request::Hello => on_hello(&ctx).await,
        Request::Sync { scores, progress } => on_sync(&ctx, model, scores, progress).await,
        Request::Board { board, period, limit, around, avatars, have } => {
            on_board(&ctx, model, &message.device_model, &board, &period, limit, around, avatars, &have).await
        }
    }
}

async fn on_hello(ctx: &Ctx<'_>) {
    let result = session(Some(ctx), SessionMode::Refresh).await;
    let text = with(|s| {
        let infos: Vec<_> = s.games.iter().find(|game| game.id == ctx.game)
            .into_iter().flat_map(|game| &game.boards)
            .map(|b| protocol::BoardInfo { id: &b.id, name: &b.name, order: &b.order, format: &b.format })
            .collect();
        match result {
            Ok(saved) => protocol::welcome(ctx.id, Ok(()), Some(&player_info(&saved)), Some(&infos)),
            Err(refusal) => protocol::welcome(ctx.id, Err((refusal.code, &refusal.message)), None, Some(&infos)),
        }
    });
    ctx.reply(text).await;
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

async fn on_sync(ctx: &Ctx<'_>, model: &str, scores: Vec<protocol::WatchScore>, progress: Option<protocol::WatchProgress>) {
    let game = ctx.game;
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
        let mode = if attempt > 0 { SessionMode::Renew } else if submissions.is_empty() { SessionMode::Refresh } else { SessionMode::Reuse };
        let mut saved = match session(Some(ctx), mode).await {
            Ok(saved) => saved,
            Err(refusal) => {
                ctx.reply(protocol::error(ctx.id, refusal.code, &refusal.message)).await;
                return;
            }
        };
        if submissions.is_empty() {
            break (saved, Vec::new());
        }
        match backend().submit(&saved.token, game, &submissions).await {
            Ok(receipt) => {
                // Refresh on the existing score round-trip, not a second profile lookup.
                if saved.server == store::OFFICIAL_SERVER && saved.player.badge != receipt.badge {
                    with(|s| {
                        if s.settings.session.as_ref() == Some(&saved) {
                            saved.player.badge = receipt.badge;
                            cache_session(s, &mut saved, s.settings.hidden);
                        }
                    });
                }
                break (saved, receipt.results);
            }
            Err(error) if error.status == 401 && attempt == 0 => attempt += 1,
            Err(error) => {
                let refusal = Refusal::api(&error);
                ctx.reply(protocol::error(ctx.id, refusal.code, &refusal.message)).await;
                log_activity(format!("{}：上传失败（{}）", with(|s| game_name(s, game)), error.message));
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

    let text = protocol::sync_result(ctx.id, &statuses, progress_reply.as_ref(), Some(&player_info(&saved)));
    ctx.reply(text).await;

    let accepted = statuses.iter().filter(|(_, s)| matches!(s, ScoreStatus::Accepted { .. })).count();
    if accepted > 0 || progress_reply.is_some() {
        let name = with(|s| game_name(s, game));
        let mut line = format!("{name}：上传 {accepted} 条成绩");
        if matches!(progress_reply, Some(ProgressReply::Saved(_))) {
            line.push_str("，已保存进度");
        }
        log_activity(line);
        // 正在看这个游戏的榜：顺手刷新。
        if accepted > 0 && with(|s| s.requested && s.selected_game.as_deref() == Some(game)) {
            enqueue(if with(|s| s.settings.is_local() || s.selected_board.is_none()) { Job::Refresh } else { Job::Board });
        }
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
async fn read_board(ctx: Option<&Ctx<'_>>, game: &str, board: &str, period: &str, limit: u32, around: bool, model: &str, mode: SessionMode) -> Result<Leaderboard, Refusal> {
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
async fn on_board(ctx: &Ctx<'_>, model: &str, reported: &str, board: &str, period: &str, limit: u32, around: bool, want_avatars: bool, have: &[String]) {
    let leaderboard = match read_board(Some(ctx), ctx.game, board, period, limit, around, model, SessionMode::Reuse).await {
        Ok(leaderboard) => leaderboard,
        Err(refusal) => {
            ctx.reply(protocol::error(ctx.id, refusal.code, &refusal.message)).await;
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
    let text = protocol::board_result(ctx.id, board, period, reported, leaderboard.total, &rows, me, wanted.len());
    ctx.reply(text).await;
    for hash in wanted {
        if let Some(bytes) = fetch_avatar(&hash).await {
            for chunk in protocol::avatar_chunks(ctx.id, &hash, &bytes) {
                ctx.reply(chunk).await;
            }
        }
    }
}

// ───────────────────────────── 网页数据 ─────────────────────────────

/// 只允许当前公开的头像进入网页请求范围。所有缓存命中也要通过此检查。
fn portraits(s: &State) -> impl Iterator<Item = &api::Avatar> {
    let profile = s.settings.session.iter().filter(|_| {
        s.profile.is_some() && s.settings.consent && s.settings.share_avatar && !s.settings.hidden
    }).map(|saved| &saved.player);
    let players = s.board.iter().flat_map(|b| b.entries.iter().map(|e| &e.player));
    profile.chain(players).filter_map(|p| p.avatar.as_ref())
}

// 先发成绩，后端再分批补齐缩略图。远程榜只从当前服务按摘要读取，不信任返回的 URL。
fn load_portraits() {
    let (version, base, missing) = with(|s| {
        let local = s.settings.is_local();
        let mut missing: Vec<(String, Option<String>)> = Vec::new();
        for image in portraits(s) {
            let Some(hash) = avatar::key(local, image) else { continue };
            if s.portraits.get(&hash).is_none() && !missing.iter().any(|(h, _)| h == hash.as_ref()) {
                missing.push((hash.into_owned(), local.then(|| image.url.clone())));
            }
        }
        (s.board_version, s.settings.server.clone(), missing)
    });
    if missing.is_empty() { return; }
    drop(wit_bindgen::spawn_local(async move {
        let current = || with(|s| s.board_version == version && s.settings.server == base);
        for batch in missing.chunks(10) {
            let mut loaded = false;
            for pair in batch.chunks(2) {
                if !current() { return; }
                let (one, two) = futures_util::future::join(avatar::download(&base, &pair[0].0, pair[0].1.as_deref()), async {
                    match pair.get(1) {
                        Some((hash, url)) => avatar::download(&base, hash, url.as_deref()).await,
                        None => None,
                    }
                }).await;
                if !current() { return; }
                with(|s| {
                    for ((hash, _), image) in pair.iter().zip([one, two]) {
                        if let Some(encoded) = image {
                            s.portraits.cache(hash, &encoded);
                            loaded = true;
                        }
                    }
                });
            }
            if loaded { changed(); }
        }
    }));
}

async fn load_board(mode: SessionMode) {
    let target = with(|s| {
        let game = s.selected_game.clone()?;
        let board = s.selected_board.clone()?;
        s.loading_board = true;
        s.board_version += 1;
        Some((game, board, s.period.clone(), s.device_model.clone(), s.board_version))
    });
    let Some((game, board, period, model, version)) = target else { return load_portraits() };
    changed();
    let result = read_board(None, &game, &board, &period, 50, false, &model, mode).await;
    if with(|s| s.board_version != version) {
        if let Err(error) = result { notify(error.message, Tone::Error); }
        return;
    }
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
    changed();
    load_portraits();
}

async fn load_profile(remove_avatar: bool) {
    if !with(|s| s.settings.consent) {
        return;
    }
    match session(None, if remove_avatar { SessionMode::RemoveAvatar } else { SessionMode::Renew }).await {
        Ok(saved) => {
            if !saved.can_manage {
                notify("已关联排行榜。要管理资料或云进度，请在「我的」获取管理权限。", Tone::Info);
            } else if with(|s| s.settings.share_avatar && !s.settings.hidden) && saved.player.avatar.is_none() {
                notify("未获取到可用头像，仍可同步成绩", Tone::Info);
            } else if remove_avatar && saved.player.avatar.is_some() {
                notify("头像移除失败，请稍后重试", Tone::Error);
            } else {
                notify("排行榜资料已同步", Tone::Success);
            }
            load_board(SessionMode::Reuse).await;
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
        Ok(saved) if saved.can_manage => saved,
        Ok(_) => return notify("请在管理终端操作", Tone::Error),
        Err(refusal) => return notify(refusal.message, Tone::Error),
    };
    match backend().delete_me(&saved.token).await {
        Ok(()) => {
            with(|s| {
                s.clear_account();
                s.settings.session = None;
                s.settings.consent_account = None;
                s.settings.consent = false;
                s.settings.share_avatar = false;
                s.settings.hidden = false;
            });
            if save_settings().is_ok() {
                notify("已删除你在排行榜上的全部数据", Tone::Success);
                enqueue(Job::Board);
            }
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
            return Err(format!("「{}」不是合法的快应用包名", part.chars().take(128).collect::<String>()));
        }
        if !list.iter().any(|item| item == part) {
            if list.len() == 64 { return Err("最多可添加 64 个调试包名".into()); }
            list.push(part.to_string());
        }
    }
    Ok(list)
}

fn valid_server(text: &str) -> bool {
    if text.eq_ignore_ascii_case("local") { return true; }
    if text.len() > 2048 || text.contains('\\') || text.chars().any(char::is_control) { return false; }
    let Some((https, host, _)) = net::split_base(text) else { return false };
    url::Url::parse(text).is_ok() && (https || matches!(host.split(':').next(), Some("localhost" | "127.0.0.1")))
}

async fn set_hidden(hidden: bool) {
    let saved = match session(None, SessionMode::Reuse).await {
        Ok(saved) if saved.can_manage => saved,
        Ok(_) => return notify("请在管理终端操作", Tone::Error),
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

async fn run(job: Job) {
    if with(|s| !s.storage_error.is_empty()) {
        if let Job::Watch(addr, msg) = job {
            send_to(&addr, &msg.game, protocol::error(&msg.id, "SERVER_ERROR", "排行榜存储不可用")).await;
        }
        return;
    }
    match job {
        Job::Refresh => refresh(true).await,
        Job::Register => refresh(false).await,
        Job::Board => load_board(SessionMode::Reuse).await,
        Job::Profile { remove_avatar } => load_profile(remove_avatar).await,
        Job::Management { export } => management::handle(export).await,
        Job::Pairing(action) => management::pair(action).await,
        Job::BadgeHidden(hidden) => badge::set_hidden(hidden).await,
        Job::Hidden(hidden) => set_hidden(hidden).await,
        Job::Delete => delete_my_data().await,
        Job::Watch(addr, message) => handle_watch(&addr, message).await,
    }
}

pub(crate) async fn on_timer(body: &str) {
    if body != "run" { return; }
    let Some(job) = with(|s| {
        if s.running { return None; }
        let job = s.queue.pop_front()?;
        s.running = true;
        Some(job)
    }) else { return };
    // 网络、账号授权和原生对话框不能占住宿主的事件投递队列。
    drop(wit_bindgen::spawn_local(async move {
        run(job).await;
        if with(|s| {
            s.running = false;
            !s.queue.is_empty()
        }) { wake(); }
        changed();
    }));
}

pub(crate) fn init() {
    match store::load_settings() {
        Ok(settings) => with(|s| {
            s.settings = settings;
            s.period = "all".into();
        }),
        Err(error) => return with(|s| s.storage_error = error),
    }
    device_changed();
}

pub(crate) fn device_changed() {
    if with(|s| s.storage_error.is_empty() && (s.requested || s.settings.consent || !s.settings.dev_games.is_empty())) {
        enqueue(Job::Register);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_impersonated_watch_requests_including_protocol_errors() {
        use futures_util::FutureExt;
        for version in [1, 2] {
            let raw = serde_json::json!({"ar":version, "id":"abcdefgh", "game":"com.other.game", "type":"hello"}).to_string();
            assert_eq!(on_watch_message("first", "com.example.game", &raw).now_or_never(), Some(true));
            assert!(!with(|s| s.busy()));
        }
        let raw = serde_json::json!({
            "ar":1, "id":"abcdefgh", "game":"com.example.game", "type":"hello",
            "extra":"a".repeat(protocol::MAX_INCOMING),
        }).to_string();
        assert_eq!(on_watch_message("first", "com.example.game", &raw).now_or_never(), Some(false));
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
        assert!(valid_server("http://localhost:8787/v1"));
        assert!(!valid_server("http://rank.example.com"));
        assert!(!valid_server("https://user:secret@rank.example.com"));
        assert!(!valid_server("https://rank.example.com/v1?token=secret"));
    }

    #[test]
    fn badge_management_and_refresh_are_scoped_to_the_official_account() {
        let mut state = State::default();
        state.profile = Some(Profile { id: "1".into(), source: "host".into(), name: "A".into(), username: None, avatar: None });
        state.settings.consent = true;
        assert!(state.settings.accept_account("host", "1"));
        let mut saved = SavedSession {
            server: store::OFFICIAL_SERVER.into(), account: store::account_key("host", "1"), can_manage: true, paired: false,
            token: "one".into(), expires_at: 100,
            player: api::Player { id: "alice".into(), name: "A".into(), avatar: None, badge: Some(6) },
        };
        state.settings.server = saved.server.clone();
        cache_session(&mut state, &mut saved, false);
        assert_eq!(player_info(&saved).badge, Some(6));
        let expired = api::CurrentPlayer { player: api::Player { badge: None, ..saved.player.clone() }, hidden: false, badge_linked: true, badge_hidden: false };
        assert!(update_player(&mut state, &mut saved, expired));
        assert!(state.badge_linked);
        assert_eq!(player_info(&saved).badge, None);
        let renewed = api::CurrentPlayer { player: api::Player { badge: Some(12), ..saved.player.clone() }, hidden: false, badge_linked: true, badge_hidden: false };
        assert!(update_player(&mut state, &mut saved, renewed));
        assert_eq!(player_info(&saved).badge, Some(12));
        let hidden = api::CurrentPlayer { player: saved.player.clone(), hidden: true, badge_linked: true, badge_hidden: false };
        assert!(update_player(&mut state, &mut saved, hidden));
        assert_eq!(player_info(&saved).badge, None);
        assert!(badge::manager(&state).is_some()); // 隐藏时仍可解绑。
        state.settings.session.as_mut().unwrap().can_manage = false;
        assert!(badge::manager(&state).is_none());
        state.settings.session = Some(SavedSession { account: store::account_key("host", "2"), ..saved.clone() });
        assert!(badge::manager(&state).is_none());
        let stale = api::CurrentPlayer { player: saved.player.clone(), hidden: false, badge_linked: false, badge_hidden: false };
        assert!(!update_player(&mut state, &mut saved, stale));
        for server in ["local", "https://rank.example.com/v1", "https://kovela.komoridevs.icu/api/kovela-rank/v1/other"] {
            state.settings.server = server.into();
            state.settings.session = Some(SavedSession { server: server.into(), ..saved.clone() });
            assert!(badge::manager(&state).is_none());
            let stale = api::CurrentPlayer { player: api::Player { badge: Some(6), ..saved.player.clone() }, hidden: false, badge_linked: false, badge_hidden: false };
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
