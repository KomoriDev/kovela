//! 徽章只在官方排行榜自动识别。爱发电 ID 不进入网页、备份、手环或自定义服务。

use super::{State, Tone, api, notify, session, store, with};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageFormat, imageops::FilterType};
use serde::{Deserialize, Deserializer};
use std::{io::Cursor, sync::LazyLock};

pub(super) struct Badge {
    months: u8,
    pub label: &'static str,
    pub source: LazyLock<String>,
}

// 一页可能重复显示几十次。每种徽章首次用到时生成一份两倍分辨率的透明缩略图。
fn thumbnail(bytes: &[u8]) -> String {
    let image = image::load_from_memory_with_format(bytes, ImageFormat::Png).expect("内置会员徽章")
        .resize_exact(36, 36, FilterType::Triangle);
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).expect("编码会员徽章");
    let mut source = String::from("data:image/png;base64,");
    STANDARD.encode_string(png.get_ref(), &mut source);
    source
}

macro_rules! badge {
    ($months:literal, $label:literal, $file:literal) => {
        Badge { months: $months, label: $label, source: LazyLock::new(|| {
            thumbnail(include_bytes!(concat!("../../../../assets/emotion-badges/", $file)))
        }) }
    };
}

static BADGES: [Badge; 6] = [
    badge!(1, "新会员 · 原味球", "01-new.png"),
    badge!(2, "会员 2 个月 · 心动球", "02-months.png"),
    badge!(3, "会员 3 个月 · 能量球", "03-months.png"),
    badge!(6, "会员 6 个月 · 闪耀球", "06-months.png"),
    badge!(12, "会员 1 年 · 太阳球", "12-months.png"),
    badge!(24, "会员 2 年 · 宇宙球", "24-months.png"),
];

pub(super) fn catalog() -> serde_json::Value {
    serde_json::Value::Object(BADGES.iter().map(|b| {
        (b.months.to_string(), serde_json::json!({"label": b.label, "source": b.source.as_str()}))
    }).collect())
}

pub(super) fn lookup(months: u8) -> Option<&'static Badge> {
    BADGES.iter().find(|b| b.months == months)
}

// 未知等级不影响读榜，也不转发给手环。
pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_u64().and_then(|n| u8::try_from(n).ok())
        .filter(|&months| lookup(months).is_some()))
}

pub(super) fn manager(s: &State) -> Option<&store::SavedSession> {
    let saved = s.settings.session.as_ref()?;
    (s.settings.consent && s.profile.is_some() && saved.can_manage && s.settings.server == store::OFFICIAL_SERVER
        && saved.server == s.settings.server && s.settings.consent_account.as_ref() == Some(&saved.account))
        .then_some(saved)
}

#[derive(Default, Debug, PartialEq)]
pub(super) enum Binding {
    #[default]
    Unavailable,
    Unlinked,
    Linked(String),
}

impl Binding {
    pub(super) fn from_host(bindings: Vec<super::account::Binding>) -> Self {
        match crate::identity::afdian_binding(bindings) {
            Ok(Some(id)) => Self::Linked(id),
            Ok(None) => Self::Unlinked,
            Err(_) => Self::Unavailable,
        }
    }

    // Absent means no change, null means confirmed unlink.
    pub(super) fn include(&self, server: &str, fields: &mut serde_json::Value) {
        if server != store::OFFICIAL_SERVER { return; }
        match self {
            Self::Unavailable => {}
            Self::Unlinked => fields["afdianUserId"] = serde_json::Value::Null,
            Self::Linked(id) => fields["afdianUserId"] = serde_json::json!(id),
        }
    }
}

pub(super) async fn set_hidden(hidden: bool) {
    let Some(player) = with(|s| manager(s).map(|saved| saved.player.id.clone())) else { return };
    let saved = match session(None, super::SessionMode::Reuse).await {
        Ok(saved) if saved.player.id == player && with(|s| manager(s) == Some(&saved)) => saved,
        Ok(_) => return notify("账号、权限或服务已切换，请刷新后重试", Tone::Error),
        Err(error) => return notify(error.message, Tone::Error),
    };
    match api::set_badge_hidden(&saved.token, hidden).await {
        Ok(me) => {
            if super::apply_change(saved, me) {
                notify(if hidden { "已隐藏会员徽章，排名不受影响" } else { "已允许展示有效会员徽章" }, Tone::Success);
            }
        }
        Err(error) => notify(format!("会员徽章设置失败：{}", error.message), Tone::Error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_unlink_clears_the_binding_and_custom_services_never_receive_it() {
        use super::super::account::{Binding as HostBinding, BindingStatus};
        let host = |status, id: Option<String>| HostBinding {
            provider: "afdian".into(), status, id, username: None, display_name: None, avatar: None,
        };
        let linked = Binding::from_host(vec![host(BindingStatus::Linked, Some("A".repeat(32)))]);
        let mut body = serde_json::json!({});
        linked.include("https://rank.example", &mut body);
        linked.include("local", &mut body);
        assert_eq!(body, serde_json::json!({}));
        linked.include(store::OFFICIAL_SERVER, &mut body);
        assert_eq!(body["afdianUserId"], "a".repeat(32));
        for invalid in [vec![], vec![host(BindingStatus::Unavailable, None)],
            vec![host(BindingStatus::Linked, None)], vec![host(BindingStatus::Linked, Some("bad".into()))]] {
            let mut payload = serde_json::json!({});
            Binding::from_host(invalid).include(store::OFFICIAL_SERVER, &mut payload);
            assert!(payload.get("afdianUserId").is_none());
        }
        Binding::from_host(vec![host(BindingStatus::Unlinked, None)]).include(store::OFFICIAL_SERVER, &mut body);
        assert_eq!(body, serde_json::json!({"afdianUserId":null}));
    }

    #[test]
    fn only_supported_numeric_badges_are_forwarded() {
        for (raw, expected) in [("24", Some(24)), ("9", None), ("257", None), ("\"3\"", None), ("null", None)] {
            let raw = format!(r#"{{"id":"p","name":"A","badge":{raw}}}"#);
            let player: api::Player = serde_json::from_str(&raw).unwrap();
            assert_eq!(player.badge, expected);
        }
    }

    #[test]
    fn thumbnail_keeps_transparency_and_stays_small_for_full_boards() {
        for badge in &BADGES {
            let png = STANDARD.decode(badge.source.strip_prefix("data:image/png;base64,").unwrap()).unwrap();
            let image = image::load_from_memory(&png).unwrap();
            assert!(image.color().has_alpha());
            assert_eq!((image.width(), image.height()), (36, 36));
            assert!(png.len() < 8 * 1024);
        }
    }
}
