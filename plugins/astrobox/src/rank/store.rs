//! 插件设置与本地排行榜的持久化。
//!
//! 插件只能读写自己目录下的文件。宿主把插件目录映射到哪个路径没有文档，
//! 这里依次尝试相对路径与根路径，记住第一个能写的；都写不了就只在内存里保存。

use super::api::Player;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::cell::Cell;
use sha2::{Digest, Sha256};

// 订单核验限生产环境，不能随开发版的 KOVELA_ORIGIN 或用户填写的地址改变。
pub const OFFICIAL_SERVER: &str = "https://kovela.komoridevs.icu/api/kovela-rank/v1";
fn default_server() -> String { format!("{}/api/kovela-rank/v1", crate::server_origin().trim_end_matches('/')) }
pub const SETTINGS_FILE: &str = "kovela-rank-settings.json";
pub const LOCAL_DB_FILE: &str = "kovela-rank-local.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSession {
    pub server: String,
    /// 序列化的 [source,id]，不同于旧版拼接格式，升级后重新建立账号会话。
    pub account: String,
    #[serde(default)]
    pub can_manage: bool,
    pub token: String,
    pub expires_at: u64,
    pub player: Player,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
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
    /// A different AstroBox account must opt in before any score or avatar is sent.
    pub fn accept_account(&mut self, source: &str, id: &str) -> bool {
        if !self.consent { return false; }
        let current = account_key(source, id);
        let previous = self.consent_account.as_deref().or_else(|| self.session.as_ref().map(|s| s.account.as_str()));
        if previous.is_some_and(|key| key != current && key != format!("{source}:{id}")) {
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

thread_local! {
    /// 0 = 还没试过，1 = 相对路径，2 = 根路径，3 = 都不能写
    static ROOT: Cell<u8> = const { Cell::new(0) };
}

fn candidates(name: &str) -> [String; 2] {
    [name.to_string(), format!("/{name}")]
}

pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    for path in candidates(name) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(value) = serde_json::from_str(&text) {
                return value;
            }
        }
    }
    T::default()
}

/// 写入文件。返回是否真的落盘了。
pub fn save<T: Serialize>(name: &str, value: &T) -> bool {
    let Ok(text) = serde_json::to_string(value) else { return false };
    let paths = candidates(name);
    let chosen = ROOT.with(Cell::get);
    match chosen {
        1 | 2 => {
            let path = &paths[(chosen - 1) as usize];
            // 先写临时文件再改名，写到一半被杀不会留下半个 JSON。
            let temp = format!("{path}.tmp");
            if std::fs::write(&temp, &text).is_ok() && std::fs::rename(&temp, path).is_ok() {
                return true;
            }
            std::fs::write(path, &text).is_ok()
        }
        3 => false,
        _ => {
            for (index, path) in paths.iter().enumerate() {
                if std::fs::write(path, &text).is_ok() {
                    ROOT.with(|root| root.set(index as u8 + 1));
                    return true;
                }
            }
            ROOT.with(|root| root.set(3));
            false
        }
    }
}

// A per-install seed never leaves the plugin. Switching servers must not expose
// a credential that can be reused against the production service.
fn derive_key(seed: &[u8;32], server: &str, source: &str, id: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(seed);
    hash.update(serde_json::to_vec(&(server,source,id)).unwrap());
    format!("{:x}", hash.finalize())
}

fn seed() -> Option<[u8; 32]> {
    const FILE: &str = "kovela-rank-owner.json";
    let seed = match load::<Option<[u8;32]>>(FILE) {
        Some(seed) => seed,
        None => {
            // A broken seed file is not a first installation. Never overwrite it.
            if candidates(FILE).iter().any(|path| std::fs::metadata(path).is_ok()) { return None; }
            let mut seed = [0u8;32];
            getrandom::fill(&mut seed).ok()?;
            if !save(FILE, &seed) { return None; }
            seed
        }
    };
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
        None => hash.update(seed()?),
    }
    hash.update(serde_json::to_vec(&(server, source, id)).unwrap());
    Some(format!("{:x}", hash.finalize()))
}

pub fn scope(server: &str, source: &str, id: &str) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(&(server, source, id)).unwrap()))
}

pub fn save_restored_key(scope: &str, key: &str) -> bool {
    save(&format!("kovela-rank-management-{scope}.json"), &key)
}

pub fn owner_key(server: &str, source: &str, id: &str) -> Option<String> {
    let file = format!("kovela-rank-management-{}.json", scope(server, source, id));
    if let Some(key) = load::<Option<String>>(&file) {
        return (key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit())).then_some(key);
    }
    Some(derive_key(&seed()?, server, source, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_files_get_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"consent":true}"#).unwrap();
        assert!(settings.consent);
        assert_eq!(settings.server, default_server());
        assert!(!settings.share_avatar);
        assert!(!settings.is_local());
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
