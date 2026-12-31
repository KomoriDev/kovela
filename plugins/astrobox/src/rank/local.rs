//! 本地排行榜：服务地址填 `local` 时使用。
//!
//! 数据只存在宿主管理的 /data 里，没有头像缩略图，也没有任何反作弊。
//! 它的用途是让开发者在服务端还没部署时，就能在真机上跑通「手环提交 →
//! 插件上传 → 手环看榜」的整条链路。行为尽量与 rank-docs/api.md 一致：
//! 榜单在第一次提交时自动创建（分数越大越好、取最好成绩）。

use super::api::{ApiError, Avatar, Board, Entry, Game, Leaderboard, Mine, Player, Profile, Progress, PutProgress, ScoreResult, Session, Submission};
use super::{protocol, store};
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static DB: RefCell<Option<LocalDb>> = const { RefCell::new(None) };
}

/// 在本地排行榜上做一次同步操作。第一次使用时从文件加载；`mutate` 为真时操作完写回文件。
pub fn with<R>(dev_games: &[String], mutate: bool, f: impl FnOnce(&mut LocalDb) -> Result<R, ApiError>) -> Result<R, ApiError> {
    let storage_error = |msg: String| ApiError::new(500, "INTERNAL", &msg);
    DB.with(|cell| {
        let mut slot = cell.borrow_mut();
        let db = match slot.as_mut() {
            Some(db) => db,
            None => slot.insert(store::load_local().map_err(storage_error)?),
        };
        if db.dev_games != dev_games { db.dev_games = dev_games.to_vec(); }
        let result = f(db);
        if mutate {
            // Never acknowledge an uncommitted score or deduplicate against it on retry.
            if result.is_err() {
                *slot = None;
            } else if let Err(error) = store::save_local(db) {
                *slot = None;
                return Err(storage_error(error));
            }
        }
        result
    })
}

const TOKEN_PREFIX: &str = "local.";
const MAX_SEEN: usize = 1000;
const DAY_MS: u64 = 86_400_000;
/// Asia/Shanghai，周榜与日榜的边界按它算。
const OFFSET_MS: u64 = 8 * 3_600_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Record {
    value: Number,
    at: u64,
    #[serde(default)]
    device_model: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PlayerScores {
    #[serde(flatten)]
    global: Slot,
    #[serde(default)]
    models: BTreeMap<String, Slot>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Slot {
    all: Option<Record>,
    week: Option<(u64, Record)>,
    day: Option<(u64, Record)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalPlayer {
    id: String,
    key: String,
    name: String,
    avatar: Option<String>,
    #[serde(default)]
    hidden: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalGame {
    boards: Vec<Board>,
    /// 榜单 → 玩家 → 成绩
    scores: BTreeMap<String, BTreeMap<String, PlayerScores>>,
    progress: BTreeMap<String, Progress>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalDb {
    players: Vec<LocalPlayer>,
    games: BTreeMap<String, LocalGame>,
    /// 玩家 → 已收到的 clientId 与当时的结果
    seen: BTreeMap<String, Vec<(String, ScoreResult)>>,
    #[serde(default)]
    next_player: u64,
    /// 开发者模式里手动添加的包名，由插件设置注入，不持久化在这里。
    #[serde(skip)]
    pub dev_games: Vec<String>,
}

fn period_key(period: &str, now: u64) -> u64 {
    let local_day = (now + OFFSET_MS) / DAY_MS;
    match period {
        "day" => local_day,
        // 1970-01-01 是周四；+3 让周一成为一周的第一天。
        "week" => (local_day + 3) / 7,
        _ => 0,
    }
}

fn number(value: &Number) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

fn add(a: &Number, b: &Number) -> Number {
    match (a.as_i64(), b.as_i64()) {
        (Some(x), Some(y)) => x.checked_add(y).map(Number::from).unwrap_or_else(|| a.clone()),
        _ => Number::from_f64(number(a) + number(b)).unwrap_or_else(|| a.clone()),
    }
}

fn better(order: &str, a: &Number, b: &Number) -> bool {
    if order == "asc" { number(a) < number(b) } else { number(a) > number(b) }
}

impl Slot {
    fn submit(&mut self, board: &Board, score: &Submission, now: u64) {
        let merge = |previous: Option<&Record>| {
            let value = match (board.aggregate.as_str(), previous) {
                ("sum", Some(old)) => add(&old.value, &score.value),
                ("latest", _) | (_, None) => score.value.clone(),
                (_, Some(old)) if better(&board.order, &score.value, &old.value) => score.value.clone(),
                (_, Some(old)) => return old.clone(),
            };
            Record { value, at: now, device_model: score.device_model.clone() }
        };
        self.all = Some(merge(self.all.as_ref()));
        if score.meta.as_ref().and_then(|m| m.get("restoreBest")).and_then(Value::as_bool) == Some(true) {
            return;
        }
        for (period, store) in [("week", &mut self.week), ("day", &mut self.day)] {
            let key = period_key(period, now);
            let previous = store.as_ref().filter(|(k, _)| *k == key).map(|(_, record)| record);
            *store = Some((key, merge(previous)));
        }
    }
}

impl LocalDb {
    pub(super) fn validate(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for player in &self.players {
            let number = player.id.strip_prefix("local-").and_then(|n| n.parse::<u64>().ok());
            if !number.is_some_and(|n| n > 0 && n <= self.next_player && player.id == format!("local-{n}"))
                || !store::valid_key(&player.key) || !ids.insert(&player.id) || !keys.insert(&player.key)
                || player.name.chars().count() > 16
            {
                return Err("本地玩家身份无效或重复".into());
            }
        }
        if self.next_player == u64::MAX { return Err("本地玩家序号无效".into()); }
        for (package, game) in &self.games {
            let mut boards = BTreeSet::new();
            if !protocol::is_package(package)
                || game.boards.iter().any(|b| {
                    !protocol::is_board_id(&b.id) || !boards.insert(&b.id)
                        || !matches!(b.order.as_str(), "asc" | "desc")
                        || !matches!(b.aggregate.as_str(), "best" | "sum" | "latest")
                        || !matches!(b.format.as_str(), "integer" | "decimal" | "duration_ms")
                        || b.periods.is_empty() || b.periods.iter().any(|p| !matches!(p.as_str(), "all" | "week" | "day"))
                })
                || game.scores.iter().any(|(board, players)| {
                    !boards.contains(board) || players.keys().any(|id| !ids.contains(id))
                })
                || game.progress.iter().any(|(id, progress)| {
                    !ids.contains(id) || progress.rev == 0 || progress.rev == u64::MAX
                        || !progress.data.as_ref().is_some_and(|data| data.is_object() && data.to_string().len() <= 2048)
                })
            {
                return Err("本地榜单或进度数据无效".into());
            }
        }
        for (id, seen) in &self.seen {
            let mut clients = BTreeSet::new();
            if !ids.contains(id) || seen.len() > MAX_SEEN || seen.iter().any(|(cid, result)| {
                cid != &result.client_id || !protocol::is_client_id(cid) || !clients.insert(cid)
                    || !matches!(result.status.as_str(), "accepted" | "rejected")
            }) {
                return Err("本地同步记录无效".into());
            }
        }
        Ok(())
    }

    fn player_of(&self, token: &str) -> Result<&LocalPlayer, ApiError> {
        let id = token.strip_prefix(TOKEN_PREFIX).unwrap_or("");
        self.players
            .iter()
            .find(|player| player.id == id)
            .ok_or_else(|| ApiError::new(401, "UNAUTHENTICATED", "本地会话已失效"))
    }

    fn public(player: &LocalPlayer) -> Player {
        Player {
            id: player.id.clone(),
            name: player.name.clone(),
            // 本地模式没有缩略图：hash 留空，账号头像由插件后端读取。
            avatar: player.avatar.clone().map(|url| Avatar { hash: String::new(), url }),
            badge: None,
        }
    }

    pub fn games(&self, packages: &[String]) -> Vec<Game> {
        let mut ids: Vec<&String> = self.dev_games.iter().chain(self.games.keys()).collect();
        ids.sort();
        ids.dedup();
        ids.into_iter()
            .filter(|id| packages.is_empty() || packages.contains(id))
            .map(|id| Game {
                id: id.clone(),
                name: id.rsplit('.').next().unwrap_or(id).to_string(),
                icon: None,
                boards: self.games.get(id).map(|game| game.boards.clone()).unwrap_or_default(),
            })
            .collect()
    }

    pub fn session(&mut self, profile: &Profile) -> Session {
        // Store only an unambiguous, local-only pseudonym, not the host account id.
        let key = store::scope("local", &profile.source, &profile.id);
        let index = match self.players.iter().position(|player| player.key == key) {
            Some(index) => index,
            None => {
                self.next_player += 1;
                self.players.push(LocalPlayer {
                    id: format!("local-{}", self.next_player),
                    key,
                    name: String::new(),
                    avatar: None,
                    hidden: false,
                });
                self.players.len() - 1
            }
        };
        let player = &mut self.players[index];
        player.name = profile.name.chars().take(16).collect();
        player.avatar = profile.avatar.clone().filter(|url| url.starts_with("http"));
        Session {
            token: format!("{TOKEN_PREFIX}{}", player.id),
            can_manage: true,
            paired: false,
            badge_linked: false,
            badge_hidden: false,
            hidden: player.hidden,
            expires_at: u64::MAX / 2,
            player: Self::public(player),
        }
    }

    pub fn submit(&mut self, token: &str, game: &str, scores: &[Submission], now: u64) -> Result<Vec<ScoreResult>, ApiError> {
        let player = self.player_of(token)?.id.clone();
        if !self.dev_games.iter().any(|id| id == game) && !self.games.contains_key(game) {
            return Err(ApiError::new(404, "UNKNOWN_GAME", "这个游戏不在开发者模式的列表里"));
        }
        let mut results = Vec::with_capacity(scores.len());
        for score in scores {
            let seen = self.seen.entry(player.clone()).or_default();
            if let Some((_, first)) = seen.iter().find(|(cid, _)| *cid == score.client_id) {
                let mut again = first.clone();
                if again.status == "accepted" {
                    again.status = "duplicate".into();
                }
                results.push(again);
                continue;
            }
            let result = if !score.value.as_f64().is_some_and(f64::is_finite) {
                ScoreResult { client_id: score.client_id.clone(), status: "rejected".into(), reason: Some("INVALID_VALUE".into()), best: None, rank: None }
            } else {
                let entry = self.games.entry(game.to_string()).or_default();
                if !entry.boards.iter().any(|board| board.id == score.board) {
                    entry.boards.push(Board::auto(&score.board));
                }
                let board = entry.boards.iter().find(|board| board.id == score.board).cloned().unwrap_or_else(|| Board::auto(&score.board));
                let scores = entry.scores.entry(score.board.clone()).or_default().entry(player.clone()).or_default();
                scores.global.submit(&board, score, now);
                let model = score.device_model.to_ascii_lowercase();
                let slot = if model.is_empty() { &scores.global } else {
                    let slot = scores.models.entry(model.clone()).or_default();
                    slot.submit(&board, score, now);
                    slot
                };
                let best = slot.all.as_ref().map(|record| record.value.clone());
                let rank = self.rank_of(game, &board, "all", &player, &model, now);
                ScoreResult { client_id: score.client_id.clone(), status: "accepted".into(), reason: None, best, rank }
            };
            let seen = self.seen.entry(player.clone()).or_default();
            seen.push((score.client_id.clone(), result.clone()));
            if seen.len() > MAX_SEEN {
                seen.drain(..seen.len() - MAX_SEEN);
            }
            results.push(result);
        }
        Ok(results)
    }

    /// 某个周期里所有可见玩家的成绩，已排好序。
    fn ranked(&self, game: &str, board: &Board, period: &str, model: &str, now: u64) -> Vec<(String, Record)> {
        let key = period_key(period, now);
        let mut rows: Vec<(String, Record)> = self
            .games
            .get(game)
            .and_then(|game| game.scores.get(&board.id))
            .map(|players| {
                players
                    .iter()
                    .filter(|(id, _)| self.players.iter().any(|p| &p.id == *id && !p.hidden))
                    .filter_map(|(id, scores)| {
                        let slot = if model.is_empty() { &scores.global } else { scores.models.get(model)? };
                        let record = match period {
                            "week" => slot.week.as_ref().filter(|(k, _)| *k == key).map(|(_, r)| r),
                            "day" => slot.day.as_ref().filter(|(k, _)| *k == key).map(|(_, r)| r),
                            _ => slot.all.as_ref(),
                        };
                        record.map(|record| (id.clone(), record.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_by(|(_, a), (_, b)| {
            let by_value = if board.order == "asc" {
                number(&a.value).partial_cmp(&number(&b.value))
            } else {
                number(&b.value).partial_cmp(&number(&a.value))
            };
            by_value.unwrap_or(Ordering::Equal).then(a.at.cmp(&b.at))
        });
        rows
    }

    fn rank_of(&self, game: &str, board: &Board, period: &str, player: &str, model: &str, now: u64) -> Option<u64> {
        self.ranked(game, board, period, model, now)
            .iter()
            .position(|(id, _)| id == player)
            .map(|index| index as u64 + 1)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn entries(&self, token: Option<&str>, game: &str, board: &str, period: &str, limit: u32, around: bool, model: &str, now: u64) -> Result<Leaderboard, ApiError> {
        let me = match token {
            Some(token) => Some(self.player_of(token)?.id.clone()),
            None => None,
        };
        let config = self
            .games
            .get(game)
            .and_then(|game| game.boards.iter().find(|b| b.id == board))
            .cloned()
            .ok_or_else(|| ApiError::new(404, "UNKNOWN_BOARD", "这个榜单还没有任何成绩"))?;
        let rows = self.ranked(game, &config, period, &model.to_ascii_lowercase(), now);
        let mut models = BTreeMap::new();
        if let Some(scores) = self.games.get(game).and_then(|g| g.scores.get(board)) {
            for (id, player) in scores {
                if !self.players.iter().any(|p| &p.id == id && !p.hidden) { continue; }
                for (key, slot) in &player.models {
                    if let Some(best) = &slot.all { models.insert(key, best.device_model.clone()); }
                }
            }
        }
        let mine = me.as_ref().and_then(|me| rows.iter().position(|(id, _)| id == me));
        let limit = limit.clamp(1, 100) as usize;
        let start = match (around, mine) {
            (true, Some(index)) => index.saturating_sub(limit / 2).min(rows.len().saturating_sub(limit)),
            _ => 0,
        };
        let entries = rows
            .iter()
            .enumerate()
            .skip(start)
            .take(limit)
            .filter_map(|(index, (id, record))| {
                let player = self.players.iter().find(|p| &p.id == id)?;
                Some(Entry {
                    rank: index as u64 + 1,
                    player: Self::public(player),
                    device_model: record.device_model.clone(),
                    value: record.value.clone(),
                    achieved_at: record.at,
                    me: me.as_deref() == Some(id.as_str()),
                })
            })
            .collect();
        Ok(Leaderboard {
            board: config,
            device_model: model.into(),
            device_models: models.into_values().collect(),
            period: period.into(),
            total: rows.len() as u64,
            entries,
            me: mine.map(|index| Mine { rank: index as u64 + 1, value: rows[index].1.value.clone(), achieved_at: rows[index].1.at }),
            next_cursor: None,
        })
    }

    pub fn get_progress(&self, token: &str, game: &str) -> Result<Progress, ApiError> {
        let player = &self.player_of(token)?.id;
        Ok(self
            .games
            .get(game)
            .and_then(|game| game.progress.get(player))
            .cloned()
            .unwrap_or(Progress { rev: 0, data: None, updated_at: 0 }))
    }

    pub fn put_progress(&mut self, token: &str, game: &str, base_rev: u64, data: &Value, at: u64) -> Result<PutProgress, ApiError> {
        let player = self.player_of(token)?.id.clone();
        let current = self.get_progress(token, game)?;
        if current.rev != base_rev {
            return Ok(PutProgress::Conflict(current));
        }
        let rev = current.rev + 1;
        self.games
            .entry(game.to_string())
            .or_default()
            .progress
            .insert(player, Progress { rev, data: Some(data.clone()), updated_at: at });
        Ok(PutProgress::Saved(rev))
    }

    pub fn set_hidden(&mut self, token: &str, hidden: bool) -> Result<(), ApiError> {
        let id = self.player_of(token)?.id.clone();
        if let Some(player) = self.players.iter_mut().find(|p| p.id == id) {
            player.hidden = hidden;
        }
        Ok(())
    }

    pub fn delete_player(&mut self, token: &str) -> Result<(), ApiError> {
        let id = self.player_of(token)?.id.clone();
        self.players.retain(|p| p.id != id);
        self.seen.remove(&id);
        for game in self.games.values_mut() {
            for players in game.scores.values_mut() {
                players.remove(&id);
            }
            game.progress.remove(&id);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const GAME: &str = "com.example.game";
    const NOW: u64 = 1_764_254_400_000;

    fn profile(id: &str, name: &str) -> Profile {
        Profile { id: id.into(), name: name.into(), username: None, avatar: Some("https://cdn/a.png".into()), source: "casAstralsight".into() }
    }

    fn score(cid: &str, value: i64) -> Submission {
        Submission { client_id: cid.into(), board: "classic".into(), value: Number::from(value), achieved_at: NOW, device_model: String::new(), duration_ms: None, meta: None }
    }

    fn db() -> LocalDb {
        LocalDb { dev_games: vec![GAME.into()], ..LocalDb::default() }
    }

    #[test]
    fn ranks_best_scores_and_deduplicates() {
        let mut db = db();
        let a = db.session(&profile("1", "Alice")).token;
        let b = db.session(&profile("2", "Bob")).token;
        db.submit(&a, GAME, &[score("aaaaaaaaaaaaaaaa", 100)], NOW).unwrap();
        db.submit(&b, GAME, &[score("bbbbbbbbbbbbbbbb", 300)], NOW + 1).unwrap();
        let results = db.submit(&a, GAME, &[score("cccccccccccccccc", 50), score("aaaaaaaaaaaaaaaa", 100)], NOW + 2).unwrap();
        assert_eq!(results[0].best, Some(Number::from(100)));
        assert_eq!(results[0].rank, Some(2));
        assert_eq!(results[1].status, "duplicate");

        let board = db.entries(Some(&a), GAME, "classic", "all", 10, false, "", NOW + 3).unwrap();
        assert_eq!(board.total, 2);
        assert_eq!(board.entries[0].player.name, "Bob");
        assert!(board.entries[1].me);
        assert_eq!(board.me.unwrap().rank, 2);
    }

    #[test]
    fn unknown_games_are_rejected() {
        let mut db = db();
        let a = db.session(&profile("1", "Alice")).token;
        let error = db.submit(&a, "com.other.game", &[score("aaaaaaaaaaaaaaaa", 1)], NOW).unwrap_err();
        assert_eq!(error.code, "UNKNOWN_GAME");
    }

    #[test]
    fn historical_score_does_not_beat_today_on_period_boards() {
        let mut db = db();
        let token = db.session(&profile("1", "Alice")).token;
        let mut history = score("aaaaaaaaaaaaaaaa", 11879);
        history.meta = Some(json!({"restoreBest":true}));
        db.submit(&token, GAME, &[history,score("bbbbbbbbbbbbbbbb",300)], NOW).unwrap();
        for (period,expected) in [("all",11879),("week",300),("day",300)] {
            let page = db.entries(Some(&token), GAME, "classic", period, 10, false, "", NOW).unwrap();
            assert_eq!(page.me.unwrap().value,Number::from(expected));
        }
    }

    #[test]
    fn daily_board_resets() {
        let mut db = db();
        let a = db.session(&profile("1", "Alice")).token;
        db.submit(&a, GAME, &[score("aaaaaaaaaaaaaaaa", 100)], NOW).unwrap();
        assert_eq!(db.entries(None, GAME, "classic", "day", 10, false, "", NOW).unwrap().total, 1);
        assert_eq!(db.entries(None, GAME, "classic", "day", 10, false, "", NOW + DAY_MS).unwrap().total, 0);
        assert_eq!(db.entries(None, GAME, "classic", "all", 10, false, "", NOW + DAY_MS).unwrap().total, 1);
    }

    #[test]
    fn week_starts_on_monday_in_shanghai() {
        // 2026-11-23 是周一，Asia/Shanghai 00:00 = 2026-11-22T16:00Z。
        let monday = 1_795_363_200_000;
        assert_eq!(period_key("week", monday), period_key("week", monday + 6 * DAY_MS + DAY_MS - 1));
        assert_ne!(period_key("week", monday - 1), period_key("week", monday));
    }

    #[test]
    fn progress_detects_conflicts() {
        let mut db = db();
        let a = db.session(&profile("1", "Alice")).token;
        assert_eq!(db.put_progress(&a, GAME, 0, &json!({"level":1}), 1).unwrap(), PutProgress::Saved(1));
        match db.put_progress(&a, GAME, 0, &json!({"level":2}), 2).unwrap() {
            PutProgress::Conflict(current) => assert_eq!(current.rev, 1),
            other => panic!("{other:?}"),
        }
        assert_eq!(db.get_progress(&a, GAME).unwrap().data, Some(json!({"level":1})));
    }

    #[test]
    fn hidden_and_deleted_players_leave_the_board() {
        let mut db = db();
        let a = db.session(&profile("1", "Alice")).token;
        db.submit(&a, GAME, &[score("aaaaaaaaaaaaaaaa", 1)], NOW).unwrap();
        db.set_hidden(&a, true).unwrap();
        assert_eq!(db.entries(None, GAME, "classic", "all", 10, false, "", NOW).unwrap().total, 0);
        db.delete_player(&a).unwrap();
        assert!(db.get_progress(&a, GAME).is_err());
    }

    #[test]
    fn survives_a_json_round_trip() {
        let mut db = db();
        let a = db.session(&profile("1", "Alice")).token;
        db.submit(&a, GAME, &[score("aaaaaaaaaaaaaaaa", 7)], NOW).unwrap();
        let text = serde_json::to_string(&db).unwrap();
        let restored: LocalDb = serde_json::from_str(&text).unwrap();
        assert_eq!(restored.entries(None, GAME, "classic", "all", 10, false, "", NOW).unwrap().entries[0].value, Number::from(7));
    }

    #[test]
    fn rejects_mixed_players_and_orphaned_progress() {
        let mut db = db();
        let token = db.session(&profile("1", "Alice")).token;
        db.session(&profile("2", "Bob"));
        db.put_progress(&token, GAME, 0, &json!({"level":1}), 1).unwrap();
        db.validate().unwrap();
        db.players[1].key = db.players[0].key.clone();
        assert!(db.validate().is_err());
        db.players.remove(0);
        assert!(db.validate().is_err());
    }

    #[test]
    fn separate_models_keep_their_own_best_and_hide_with_the_player() {
        let mut db = db();
        let a = db.session(&profile("1", "Alice")).token;
        let b = db.session(&profile("2", "Bob")).token;
        let on = |model:&str, cid:&str, value| Submission { device_model:model.into(), ..score(cid, value) };
        db.submit(&a, GAME, &[on("Band 10", "a", 100),on("Watch 5", "b", 42)], NOW).unwrap();
        db.submit(&b, GAME, &[on("Watch 5", "c", 51)], NOW).unwrap();
        let list = |db:&LocalDb, model:&str| db.entries(Some(&a), GAME, "classic", "all", 10, false, model, NOW).unwrap();
        assert_eq!(list(&db, "").total, 2);
        assert_eq!(list(&db, "").entries[0].device_model, "Band 10");
        let watch = list(&db, "watch 5");
        assert_eq!(watch.me.unwrap().rank, 2);
        assert_eq!(watch.entries[1].value, Number::from(42));
        assert_eq!(watch.device_models, ["Band 10", "Watch 5"]);
        db.set_hidden(&a, true).unwrap();
        assert_eq!(list(&db, "Band 10").total, 0);
        assert_eq!(list(&db, "").device_models, ["Watch 5"]);
    }
}
