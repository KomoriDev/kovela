//! Web 只接触展示字段和具名操作。账号标识、头像地址、会话及管理凭据留在后端。
use super::{
    Job, Leaderboard, SavedSession, State, Tone, api, avatar, badge, changed, dialog, enqueue,
    format, game_name, parse_packages, pick_board, portraits, store, valid_server, with,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::borrow::Cow;

// 一张 JPEG 最多 10 KiB，含 Base64、键和 JSON 后 12 张仍低于 256 KiB。
const MAX_PORTRAITS: usize = 12;

fn active(s: &State) -> Option<&SavedSession> {
    let saved = s.settings.session.as_ref()?;
    (s.profile.is_some() && s.settings.consent && saved.server == s.settings.server
        && s.settings.consent_account.as_ref() == Some(&saved.account)).then_some(saved)
}

fn portrait<'a>(s: &State, player: &'a api::Player) -> Option<Cow<'a, str>> {
    let hash = avatar::key(s.settings.is_local(), player.avatar.as_ref()?)?;
    s.portraits.get(&hash).map(|_| hash)
}

fn profile(s: &State) -> Value {
    let Some(profile) = s.profile.as_ref().filter(|_| s.settings.consent) else { return Value::Null };
    let session = active(s);
    let public = session.filter(|_| !s.settings.hidden);
    let manager = badge::manager(s);
    json!({
        "name": profile.name,
        "avatar": public.filter(|_| s.settings.share_avatar).and_then(|v| portrait(s, &v.player)),
        "badge": public.and_then(|v| v.player.badge),
        "playerPrefix": session.map(|v| v.player.id.chars().take(8).collect::<String>()),
        "canManage": session.is_some_and(|v| v.can_manage),
        "paired": session.is_some_and(|v| v.paired),
        "pairingCode": s.pairing_code.as_ref().filter(|(_, until)| *until > super::now_ms()
            && session.is_some_and(|v| !v.can_manage && v.server == store::OFFICIAL_SERVER))
            .map(|(code, until)| json!({"code":code,"expiresAt":until})),
        "hasAvatar": session.is_some_and(|v| v.player.avatar.is_some()),
        "canManageBadge": manager.is_some(),
        "badgeLinked": manager.is_some_and(|v| s.badge_linked || v.player.badge.is_some()),
        "badgeHidden": manager.is_some() && s.badge_hidden,
        "afdianStatus": match &s.binding {
            badge::Binding::Linked(_) => "linked",
            badge::Binding::Unlinked => "unlinked",
            badge::Binding::Unavailable => "unavailable",
        },
    })
}

fn board(s: &State, data: &Leaderboard) -> Value {
    let score = |value| format::score(value, &data.board.format, data.board.unit.as_deref());
    let mut result = json!({
        "name": data.board.name,
        "total": data.total,
        "me": data.me.as_ref().map(|me| json!({"rank": me.rank, "score": score(&me.value)})),
    });
    result["entries"] = Value::Array(data.entries.iter().map(|entry| json!({
        "rank": entry.rank, "score": score(&entry.value), "me": entry.me,
        "name": entry.player.name, "deviceModel": entry.device_model,
        "avatar": portrait(s, &entry.player), "badge": entry.player.badge,
    })).collect());
    result
}

fn project(s: &State) -> Value {
    let settings = &s.settings;
    let mut result = json!({
        "settings": {
            "server": settings.server, "officialServer": store::OFFICIAL_SERVER,
            "local": settings.is_local(), "devGames": settings.dev_games,
            "consent": settings.consent, "shareAvatar": settings.share_avatar, "hidden": settings.hidden,
        },
        "consentAskedBy": s.consent_asked_by.as_deref().map(|id| game_name(s, id)),
        "devices": s.devices, "activity": s.activity, "message": s.message, "tone": s.tone,
        "busy": s.busy(), "refreshing": s.refreshing, "loadingBoard": s.loading_board,
        "storageError": s.storage_error,
        "selectedGame": s.selected_game, "selectedBoard": s.selected_board,
        "period": s.period, "deviceModel": s.device_model, "deviceModels": s.device_models,
        "boardError": s.board_error,
    });
    let mut games: Vec<Value> = s.games.iter().map(|game| {
        let mut item = json!({"id": game.id, "name": game.name});
        item["boards"] = Value::Array(game.boards.iter().map(|board| json!({
            "id": board.id, "name": board.name, "periods": board.periods,
        })).collect());
        item
    }).collect();
    for id in &settings.dev_games {
        if !s.games.iter().any(|game| game.id == *id) {
            games.push(json!({"id": id, "name": id, "boards": []}));
        }
    }
    result["games"] = Value::Array(games);
    result["profile"] = profile(s);
    result["board"] = s.board.as_ref().map_or(Value::Null, |data| board(s, data));
    result
}

pub(crate) fn snapshot() -> Value { with(|s| project(s)) }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page { hashes: Vec<String> }

fn avatars(s: &State, page: Page) -> Result<Value, String> {
    if !(1..=MAX_PORTRAITS).contains(&page.hashes.len()) || !page.hashes.iter().all(|key| avatar::is_portrait(key)) {
        return Err("请每次读取 1 至 12 张有效头像".into());
    }
    let mut result = serde_json::Map::new();
    for image in portraits(s) {
        let Some(key) = avatar::key(s.settings.is_local(), image) else { continue };
        if result.contains_key(key.as_ref()) || !page.hashes.iter().any(|hash| hash == key.as_ref()) { continue; }
        if let Some(uri) = s.portraits.get(&key) {
            result.insert(key.into_owned(), Value::String(uri.into()));
        }
    }
    Ok(Value::Object(result))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Filter { Game(String), Board(String), Period(String), DeviceModel(String) }

fn select(s: &mut State, filter: Filter) -> Result<(), String> {
    let game = s.games.iter().find(|g| Some(&g.id) == s.selected_game.as_ref());
    match filter {
        Filter::Game(id) => {
            if !s.games.iter().any(|g| g.id == id) && !s.settings.dev_games.contains(&id) {
                return Err("请选择已登记的游戏或调试包名".into());
            }
            s.selected_game = Some(id);
            s.selected_board = None;
            s.device_models.clear();
            s.device_model.clear();
        }
        Filter::Board(id) => {
            if !game.is_some_and(|g| g.boards.iter().any(|b| b.id == id)) {
                return Err("当前游戏没有这个榜单".into());
            }
            s.selected_board = Some(id);
            s.device_models.clear();
            s.device_model.clear();
        }
        Filter::Period(period) => {
            let board = game.and_then(|g| g.boards.iter().find(|b| Some(&b.id) == s.selected_board.as_ref()));
            if !board.is_some_and(|b| b.periods.contains(&period)) {
                return Err("当前榜单不支持这个周期".into());
            }
            s.period = period;
        }
        Filter::DeviceModel(model) => {
            if !model.is_empty() && !s.device_models.contains(&model) { return Err("请选择榜单中的设备型号".into()); }
            s.device_model = model;
        }
    }
    s.clear_board();
    pick_board(s);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Setting { Server(String), DevGames(String) }

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Consent { share_avatar: bool }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Visibility { hidden: bool }

fn parse<T: DeserializeOwned>(payload: Value) -> Result<T, String> {
    serde_json::from_value(payload).map_err(|_| "排行榜操作参数不正确".into())
}

fn change_settings(s: &mut State, update: impl FnOnce(&mut super::Settings)) -> Result<(), String> {
    // 持久化成功后才切换服务或授权，写入失败时页面和下次启动仍使用同一份设置。
    let mut settings = s.settings.clone();
    update(&mut settings);
    if !store::save_settings(&settings) { return Err("未能保存排行榜设置，请检查插件存储".into()); }
    s.settings = settings;
    Ok(())
}

fn set_banner(s: &mut State, message: impl Into<String>, tone: Tone) {
    s.message = message.into();
    s.tone = tone;
}

fn settings(s: &mut State, change: Setting) -> Result<(), String> {
    match change {
        Setting::Server(input) => {
            let server = input.trim().trim_end_matches('/');
            if !valid_server(server) { return Err("请使用 HTTPS 服务地址、本机调试地址或 local".into()); }
            if server == s.settings.server { return Ok(()); }
            change_settings(s, |settings| {
                settings.server = server.into();
                settings.session = None;
                settings.consent = false;
                settings.consent_account = None;
                settings.hidden = false;
                settings.share_avatar = false;
            })?;
            s.clear_catalog();
            set_banner(s, "服务地址已保存，请在新服务上重新开启上传", Tone::Success);
        }
        Setting::DevGames(input) => {
            let list = parse_packages(&input)?;
            let count = list.len();
            change_settings(s, |settings| settings.dev_games = list)?;
            set_banner(s, format!("开发者模式：{count} 个快应用"), Tone::Success);
        }
    }
    Ok(())
}

fn action(s: &mut State, method: &str, payload: Value) -> Result<Job, String> {
    if !s.storage_error.is_empty() { return Err(s.storage_error.clone()); }
    if method == "rank.refresh" && payload.is_null() {
        s.requested = true;
        if !s.busy() { s.message.clear(); }
        return Ok(Job::Refresh);
    }
    if s.busy() { return Err("排行榜正在处理其他操作，请稍后再试".into()); }
    match method {
        "rank.board" => {
            select(s, parse(payload)?)?;
            Ok(Job::Board)
        }
        "rank.settings.update" => {
            settings(s, parse(payload)?)?;
            Ok(Job::Refresh)
        }
        "rank.consent" => {
            if s.settings.consent { return Err("已开启排行榜，请在设置中管理资料".into()); }
            let Consent { share_avatar } = parse(payload)?;
            change_settings(s, |settings| {
                settings.consent = true;
                settings.share_avatar = share_avatar;
            })?;
            s.consent_asked_by = None;
            set_banner(s, "正在同步排行榜资料…", Tone::Info);
            Ok(Job::Profile { remove_avatar: false })
        }
        "rank.badge.hide" => {
            if badge::manager(s).is_none() { return Err("请在官方排行榜的管理设备上操作".into()); }
            let Visibility { hidden } = parse(payload)?;
            Ok(Job::BadgeHidden(hidden))
        }
        "rank.hide" => {
            if !active(s).is_some_and(|v| v.can_manage) { return Err("请在管理终端操作".into()); }
            let Visibility { hidden } = parse(payload)?;
            Ok(Job::Hidden(hidden))
        }
        _ if !payload.is_null() => Err("排行榜操作参数不正确".into()),
        "rank.revoke" => {
            change_settings(s, |settings| {
                settings.consent = false;
                settings.consent_account = None;
                settings.session = None;
                settings.share_avatar = false;
                settings.hidden = false;
            })?;
            s.clear_account();
            set_banner(s, "已停止本机上传，其他终端不受影响。已上传的成绩仍保留。", Tone::Info);
            Ok(Job::Board)
        }
        "rank.avatar.update" | "rank.avatar.remove" => {
            if !active(s).is_some_and(|v| v.can_manage) { return Err("请在管理终端操作".into()); }
            let remove_avatar = method == "rank.avatar.remove";
            change_settings(s, |settings| {
                settings.share_avatar = !remove_avatar;
                settings.session = None;
            })?;
            s.clear_board();
            s.portraits.clear();
            set_banner(s, "正在更新头像…", Tone::Info);
            Ok(Job::Profile { remove_avatar })
        }
        "rank.pairing.request" | "rank.pairing.approve" | "rank.pairing.reset" => {
            use super::management::Pairing;
            let Some(saved) = active(s).filter(|v| v.server == store::OFFICIAL_SERVER && !v.paired) else {
                return Err("请在官方排行榜的原管理设备或待授权设备上操作".into());
            };
            let action = match (method, saved.can_manage) {
                ("rank.pairing.request", false) => Pairing::Request,
                ("rank.pairing.approve", true) => Pairing::Approve,
                ("rank.pairing.reset", true) => Pairing::Reset,
                _ => return Err("当前终端不能执行此配对操作".into()),
            };
            Ok(Job::Pairing(action))
        }
        "rank.management.export" | "rank.management.restore" => {
            let export = method == "rank.management.export";
            if s.settings.is_local() || !active(s).is_some_and(|v| v.can_manage == export || v.paired) {
                return Err("当前终端不能执行此凭据操作".into());
            }
            Ok(Job::Management { export })
        }
        "rank.delete" => {
            if !active(s).is_some_and(|v| v.can_manage) { return Err("请在管理终端操作".into()); }
            Ok(Job::Delete)
        }
        _ => Err("未知的排行榜操作".into()),
    }
}

pub(crate) fn request(method: &str, payload: Value) -> Result<Value, String> {
    match method {
        "rank.badges" if payload.is_null() => return Ok(badge::catalog()),
        "rank.avatars" => return with(|s| avatars(s, parse(payload)?)),
        "rank.help" if payload.is_null() => dialog::open_url(&format!("{}/rank", crate::server_origin())),
        _ => {
            let job = with(|s| action(s, method, payload))?;
            enqueue(job);
            changed();
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_in() -> State {
        let mut s = State::default();
        s.settings.consent = true;
        s.settings.share_avatar = true;
        s.settings.consent_account = Some("private-account".into());
        s.profile = Some(api::Profile {
            id: "host-id".into(), username: Some("private-username".into()), source: "host".into(),
            name: "小明".into(), avatar: Some("https://private.example/portrait".into()),
        });
        s.settings.session = Some(SavedSession {
            server: store::OFFICIAL_SERVER.into(), account: "private-account".into(), can_manage: true, paired: false,
            token: "secret-token".into(), expires_at: 100,
            player: api::Player {
                id: "12345678-private-suffix".into(), name: "小明".into(), badge: Some(3),
                avatar: Some(api::Avatar { hash: "a".repeat(64), url: "https://private.example/avatar".into() }),
            },
        });
        s.settings.server = store::OFFICIAL_SERVER.into();
        s
    }

    #[test]
    fn snapshot_never_exposes_credentials_or_original_portrait_urls() {
        let mut s = signed_in();
        s.binding = badge::Binding::Linked("a".repeat(32));
        let data = project(&s);
        assert_eq!(data["profile"]["afdianStatus"], "linked");
        assert!(!data.to_string().contains(&"a".repeat(32)));
        assert!(action(&mut s, "rank.badge.hide", json!({"hidden":true})).is_ok());
        assert_eq!(data["profile"]["playerPrefix"], "12345678");
        assert_eq!(data["profile"]["badge"], 3);
        let text = data.to_string();
        for secret in ["private-", "private.example", "secret-token", "host-id"] { assert!(!text.contains(secret)); }
        s.settings.hidden = true;
        assert!(project(&s)["profile"]["badge"].is_null());
    }

    #[test]
    fn only_original_manager_can_approve_or_revoke_and_only_official_sync_can_request() {
        let mut s = signed_in();
        assert!(action(&mut s, "rank.pairing.request", Value::Null).is_err());
        assert!(action(&mut s, "rank.pairing.approve", Value::Null).is_ok());
        assert!(action(&mut s, "rank.pairing.reset", Value::Null).is_ok());
        s.settings.session.as_mut().unwrap().paired = true;
        assert!(action(&mut s, "rank.pairing.approve", Value::Null).is_err());
        assert!(action(&mut s, "rank.pairing.reset", Value::Null).is_err());
        s.settings.session.as_mut().unwrap().paired = false;
        s.settings.session.as_mut().unwrap().can_manage = false;
        assert!(action(&mut s, "rank.pairing.approve", Value::Null).is_err());
        assert!(action(&mut s, "rank.pairing.request", Value::Null).is_ok());
        s.pairing_code = Some(("12345ABCDE".into(), u64::MAX));
        assert_eq!(project(&s)["profile"]["pairingCode"]["code"], "12345ABCDE");
        let mut renewed = s.settings.session.clone().unwrap();
        super::super::cache_session(&mut s, &mut renewed, false);
        assert!(project(&s)["profile"]["pairingCode"].is_null());
        s.settings.server = "https://other.example".into();
        s.settings.session.as_mut().unwrap().server = s.settings.server.clone();
        assert!(action(&mut s, "rank.pairing.request", Value::Null).is_err());
    }

    #[test]
    fn avatar_page_rejects_oversize_and_unlisted_cache_keys() {
        let mut s = State::default();
        let hash = "a".repeat(64);
        s.portraits.cache(&hash, "AQID");
        assert_eq!(avatars(&s, Page { hashes: vec![hash.clone()] }).unwrap(), json!({}));
        assert!(avatars(&s, Page { hashes: vec![hash; 13] }).is_err());
    }

    #[test]
    fn forged_web_actions_cannot_select_foreign_boards_or_manage_anonymous_players() {
        let mut s = State::default();
        assert!(action(&mut s, "rank.board", json!({"game":"com.unknown.game"})).is_err());
        assert!(action(&mut s, "rank.settings.update", json!({"server":"local", "devGames":"com.test.game"})).is_err());
        assert!(action(&mut s, "rank.delete", Value::Null).is_err());
        assert!(action(&mut s, "rank.badge.hide", json!({"hidden":true})).is_err());
        assert!(action(&mut s, "rank.hide", json!({"hidden":true})).is_err());
    }
}
