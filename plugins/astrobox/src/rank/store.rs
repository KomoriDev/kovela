//! 插件设置与本地排行榜的持久化。
//!
//! 只用宿主挂载的 /data。写入以改名提交，已有 V5 数据始终使用当前文件组。

use super::{api::Player, local::LocalDb, protocol, valid_server};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use super::files;
use std::{collections::BTreeSet, path::Path};

// 订单核验限生产环境，不能随开发版的 KOVELA_ORIGIN 或用户填写的地址改变。
pub const OFFICIAL_SERVER: &str = "https://kovela.komoridevs.icu/api/kovela-rank/v1";
fn default_server() -> String { format!("{}/api/kovela-rank/v1", crate::server_origin().trim_end_matches('/')) }
const DATA: &str = "/data";
const SEED: &str = "kovela-rank-owner.json";
const GENERATION: &str = "kovela-rank-generation.json";
const INVALID: &str = "排行榜存储数据损坏，已停止读写。请保留插件数据并联系开发者。";
const READ_ERROR: &str = "无法读取排行榜数据，请检查 AstroBox 存储权限和版本";
const WRITE_ERROR: &str = "无法保存排行榜数据，请检查存储权限和剩余空间";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSession {
    pub server: String,
    /// 序列化的 [source,id]，不同于旧版拼接格式，升级后重新建立账号会话。
    pub account: String,
    #[serde(default)]
    pub can_manage: bool,
    #[serde(default)]
    pub paired: bool,
    pub token: String,
    pub expires_at: u64,
    pub player: Player,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// 服务地址，`local` 表示本地排行榜。
    pub server: String,
    /// 用户是否同意在排行榜上公开 AstroBox 昵称。
    pub consent: bool,
    pub consent_account: Option<String>,
    pub share_avatar: bool,
    /// 在榜单上隐藏自己（成绩照常保存）。
    pub hidden: bool,
    /// 开发者模式：服务端还没登记、也要接收消息的快应用包名。
    pub dev_games: Vec<String>,
    pub session: Option<SavedSession>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { server: default_server(), consent: false, consent_account: None, share_avatar: false, hidden: false, dev_games: Vec::new(), session: None }
    }
}

impl Settings {
    pub(super) fn validate(&self) -> Result<(), String> {
        let mut games = BTreeSet::new();
        if self.server.len() > 2048 || self.server.trim() != self.server || !valid_server(&self.server)
            || self.server.chars().any(char::is_control) || self.server.contains('\\')
            || (!self.is_local() && url::Url::parse(&self.server).is_err())
            || self.dev_games.len() > 64
            || self.dev_games.iter().any(|id| !protocol::is_package(id) || !games.insert(id))
        {
            return Err("排行榜服务地址或调试包名无效".into());
        }
        Ok(())
    }

    /// A different AstroBox account must opt in before any score or avatar is sent.
    pub fn accept_account(&mut self, source: &str, id: &str) -> bool {
        if !self.consent { return false; }
        let current = account_key(source, id);
        let previous = self.consent_account.as_deref().or_else(|| self.session.as_ref().map(|s| s.account.as_str()));
        if source.is_empty() || id.is_empty() || previous.is_some_and(|key| key != current) {
            self.consent = false;
            self.share_avatar = false;
            self.hidden = false;
            self.session = None;
            self.consent_account = None;
            return false;
        }
        self.consent_account = Some(current);
        true
    }

    pub fn is_local(&self) -> bool {
        self.server.trim().eq_ignore_ascii_case("local")
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Generation { A, B }

impl Generation {
    fn files(self) -> (&'static str, &'static str) {
        match self {
            Self::A => ("kovela-rank-settings.json", "kovela-rank-local.json"),
            Self::B => ("kovela-rank-settings-b.json", "kovela-rank-local-b.json"),
        }
    }
}

struct Store<'a>(&'a Path);

impl Store<'_> {
    fn read<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, String> {
        let bytes = files::read(self.0, name).map_err(|_| READ_ERROR)?;
        bytes.map(|data| serde_json::from_slice(&data).map_err(|_| INVALID.into())).transpose()
    }

    fn write(&self, name: &str, value: &impl Serialize) -> Result<(), String> {
        let data = serde_json::to_vec(value).map_err(|_| WRITE_ERROR)?;
        files::write(self.0, name, &data).map_err(|_| WRITE_ERROR.into())
    }

    fn generation(&self) -> Result<Generation, String> {
        Ok(self.read(GENERATION)?.unwrap_or(Generation::A))
    }

    fn settings(&self) -> Result<Settings, String> {
        let generation = self.read::<Generation>(GENERATION)?;
        let mut settings = match self.read::<Settings>(generation.unwrap_or(Generation::A).files().0)? {
            Some(settings) => settings,
            None if generation.is_none() => return Ok(Settings::default()),
            None => return Err(INVALID.into()),
        };
        settings.validate()?;
        // A click awaiting an account lookup may have been interrupted. Never bind
        // this unfinished authorization to whoever signs in after a restart.
        if !settings.consent || settings.consent_account.is_none() {
            settings.consent = false;
            settings.consent_account = None;
            settings.share_avatar = false;
            settings.hidden = false;
            settings.session = None;
        } else if settings.session.as_ref().is_some_and(|s| {
            s.server != settings.server || Some(&s.account) != settings.consent_account.as_ref() || s.token.is_empty()
        }) {
            return Err(INVALID.into());
        }
        Ok(settings)
    }

    fn local(&self) -> Result<LocalDb, String> {
        let generation = self.read::<Generation>(GENERATION)?;
        match self.read::<LocalDb>(generation.unwrap_or(Generation::A).files().1)? {
            Some(db) => { db.validate()?; Ok(db) }
            None if generation.is_none() => Ok(LocalDb::default()),
            None => Err(INVALID.into()),
        }
    }
}

fn data() -> Store<'static> { Store(Path::new(DATA)) }

pub fn load_settings() -> Result<Settings, String> { data().settings() }

pub fn save_settings(settings: &Settings) -> bool {
    let store = data();
    settings.validate().is_ok() && store.generation().is_ok_and(|g| store.write(g.files().0, settings).is_ok())
}

pub(super) fn load_local() -> Result<LocalDb, String> { data().local() }

pub(super) fn save_local(db: &LocalDb) -> Result<(), String> {
    let store = data();
    store.write(store.generation()?.files().1, db)
}

// A per-install seed never leaves the plugin. Switching servers must not expose
// a credential that can be reused against the production service.
fn derive_key(seed: &[u8;32], server: &str, source: &str, id: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(seed);
    hash.update(serde_json::to_vec(&(server,source,id)).unwrap());
    format!("{:x}", hash.finalize())
}

fn seed(store: &Store<'_>) -> Option<[u8; 32]> {
    if let Some(seed) = store.read::<[u8; 32]>(SEED).ok()? { return Some(seed); }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).ok()?;
    store.write(SEED, &seed).ok()?;
    Some(seed)
}

pub fn account_key(source: &str, id: &str) -> String {
    serde_json::to_string(&(source, id)).unwrap()
}

pub fn terminal_id(host: Option<&str>, server: &str, source: &str, id: &str) -> Option<String> {
    // This is a pseudonym, not proof of control. No raw host identifier on the wire.
    let mut hash = Sha256::new();
    hash.update(b"kovela-rank/terminal/v1");
    match host {
        Some(value) => hash.update(value.as_bytes()),
        None => hash.update(seed(&data())?),
    }
    hash.update(serde_json::to_vec(&(server, source, id)).unwrap());
    Some(format!("{:x}", hash.finalize()))
}

pub fn scope(server: &str, source: &str, id: &str) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(&(server, source, id)).unwrap()))
}

pub(super) fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit())
}

fn restored(store: &Store<'_>, file: &str) -> Result<Option<String>, String> {
    let key = store.read::<String>(file)?;
    if key.as_ref().is_some_and(|s| !valid_key(s)) { return Err(INVALID.into()); }
    Ok(key)
}

pub fn save_restored_key(scope: &str, key: &str) -> bool {
    if !valid_key(scope) || !valid_key(key) { return false; }
    let file = format!("kovela-rank-management-{scope}.json");
    let store = data();
    restored(&store, &file).is_ok() && store.write(&file, &key).is_ok()
}

pub fn owner_key(server: &str, source: &str, id: &str) -> Option<String> {
    let file = format!("kovela-rank-management-{}.json", scope(server, source, id));
    let store = data();
    if let Some(key) = restored(&store, &file).ok()? { return Some(key); }
    Some(derive_key(&seed(&store)?, server, source, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn partial_json_cannot_grant_consent() {
        assert!(serde_json::from_str::<Settings>(r#"{"consent":true}"#).is_err());
    }

    fn with_store(test: impl FnOnce(&Store<'_>)) {
        let root = std::env::temp_dir().join(format!("kovela-store-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        test(&Store(&root));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn damaged_identity_does_not_become_a_new_install() {
        with_store(|store| {
            for bytes in ["null", "[42]", "{", "\"bad\""] {
                fs::write(store.0.join(SEED), bytes).unwrap();
                assert!(seed(store).is_none());
                assert!(restored(store, SEED).is_err());
                assert_eq!(fs::read_to_string(store.0.join(SEED)).unwrap(), bytes);
            }
            assert!(Store(&store.0.join("missing")).settings().is_err());
        });
    }

    #[test]
    fn existing_v5_local_progress_survives_restart_and_failed_writes() {
        with_store(|store| {
            fs::write(store.0.join(GENERATION), r#""b""#).unwrap();
            let (settings, scores) = store.generation().unwrap().files();
            store.write(settings, &Settings { server: "local".into(), ..Default::default() }).unwrap();
            let mut db = LocalDb::default();
            let profile = super::super::api::Profile { id: "1".into(), name: "测试".into(), username: None,
                source: "host".into(), avatar: None };
            let token = db.session(&profile).token;
            let progress = serde_json::json!({"level": 7});
            db.put_progress(&token, "test.game", 0, &progress, 1).unwrap();
            store.write(scores, &db).unwrap();
            fs::create_dir(store.0.join(scores).with_extension("json.tmp")).unwrap();
            assert!(store.write(scores, &LocalDb::default()).is_err());
            assert!(store.settings().unwrap().is_local());
            assert_eq!(store.local().unwrap().get_progress(&token, "test.game").unwrap().data, Some(progress));
            fs::remove_file(store.0.join(scores)).unwrap();
            assert!(store.local().is_err());
        });
    }

    #[test]
    fn unfinished_consent_cannot_be_claimed_after_restart() {
        with_store(|store| {
            let settings = Settings { server: "local".into(), consent: true, share_avatar: true, ..Default::default() };
            store.write(Generation::A.files().0, &settings).unwrap();
            let mut restored = store.settings().unwrap();
            assert!(!restored.accept_account("host", "another-account"));
            assert!(!restored.share_avatar);
        });
    }

    #[test]
    fn switching_accounts_does_not_reuse_consent() {
        let mut settings = Settings { consent:true, share_avatar:true, ..Default::default() };
        assert!(settings.accept_account("host", "alice"));
        assert!(settings.accept_account("host", "alice"));
        assert!(!settings.accept_account("host", "bob"));
        assert!(!settings.consent && !settings.share_avatar);
        assert!(!settings.accept_account("host", "bob"));
    }

    #[test]
    fn terminal_hint_is_scoped_and_account_keys_do_not_collide() {
        let host = Some("ab-install-test");
        let terminal = terminal_id(host, OFFICIAL_SERVER, "host", "1").unwrap();
        assert_eq!(terminal.len(), 64);
        assert_eq!(Some(&terminal), terminal_id(host, OFFICIAL_SERVER, "host", "1").as_ref());
        assert_ne!(Some(&terminal), terminal_id(host, OFFICIAL_SERVER, "host", "2").as_ref());
        assert_ne!(Some(&terminal), terminal_id(host, "https://other", "host", "1").as_ref());
        assert_ne!(account_key("a:b", "c"), account_key("a", "b:c"));
    }

    #[test]
    fn credentials_are_scoped_to_install_server_and_account() {
        let k = derive_key(&[1;32], OFFICIAL_SERVER, "host", "123");
        assert_eq!(k.len(),64);
        assert_ne!(k,derive_key(&[2;32], OFFICIAL_SERVER, "host", "123"));
        assert_ne!(k,derive_key(&[1;32], "https://other", "host", "123"));
        assert_ne!(k,derive_key(&[1;32], OFFICIAL_SERVER, "host", "124"));
    }
}
