//! 插件设置与本地排行榜的持久化。
//!
//! 插件只能读写自己目录下的文件。宿主把插件目录映射到哪个路径没有文档，
//! 这里依次尝试相对路径与根路径，记住第一个能写的；都写不了就只在内存里保存。

use super::api::Player;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::cell::Cell;

fn default_server() -> String { format!("{}/api/kovela-rank/v1", crate::server_origin().trim_end_matches('/')) }
pub const SETTINGS_FILE: &str = "kovela-rank-settings.json";
pub const LOCAL_DB_FILE: &str = "kovela-rank-local.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSession {
    pub server: String,
    /// `source:id`，账号切换后会话作废。
    pub account: String,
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
    pub share_avatar: bool,
    /// 在榜单上隐藏自己（成绩照常保存）。
    pub hidden: bool,
    /// 开发者模式：服务端还没登记、也要接收消息的快应用包名。
    pub dev_games: Vec<String>,
    pub session: Option<SavedSession>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { server: default_server(), consent: false, share_avatar: false, hidden: false, dev_games: Vec::new(), session: None }
    }
}

impl Settings {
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
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(seed);
    hash.update(serde_json::to_vec(&(server,source,id)).unwrap());
    format!("{:x}", hash.finalize())
}

pub fn owner_key(server: &str, source: &str, id: &str) -> Option<String> {
    const FILE: &str = "kovela-rank-owner.json";
    let seed = match load::<Option<[u8;32]>>(FILE) {
        Some(seed) => seed,
        None => {
            let mut seed = [0u8;32];
            getrandom::fill(&mut seed).ok()?;
            if !save(FILE, &seed) { return None; }
            seed
        }
    };
    Some(derive_key(&seed, server, source, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    const DEFAULT_SERVER: &str = "https://kovela.komoridevs.icu/api/kovela-rank/v1";

    #[test]
    fn old_settings_files_get_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"consent":true}"#).unwrap();
        assert!(settings.consent);
        assert_eq!(settings.server, default_server());
        assert!(!settings.share_avatar);
        assert!(!settings.is_local());
    }

    #[test]
    fn credentials_are_scoped_to_install_server_and_account() {
        let k = derive_key(&[1;32], DEFAULT_SERVER, "host", "123");
        assert_eq!(k.len(),64);
        assert_ne!(k,derive_key(&[2;32], DEFAULT_SERVER, "host", "123"));
        assert_ne!(k,derive_key(&[1;32], "https://other", "host", "123"));
        assert_ne!(k,derive_key(&[1;32], DEFAULT_SERVER, "host", "124"));
    }
}
