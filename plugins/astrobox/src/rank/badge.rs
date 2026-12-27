//! 会员订单只在管理终端主动提交时使用，不进入插件状态、备份或手环消息。

use super::{State, Tone, api, confirm, dialog, notify, session, store, with};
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

pub(super) async fn handle(remove: bool) {
    let Some(player) = with(|s| manager(s).map(|saved| saved.player.id.clone())) else { return };
    let order = if remove {
        if !confirm("解除会员绑定", "所有游戏的排行榜将不再显示你的徽章。不会取消爱发电会员。", "解除绑定").await { return; }
        None
    } else {
        let result = dialog::show_dialog(dialog::DialogType::Input, dialog::DialogStyle::Website, dialog::DialogInfo {
            title: "绑定会员徽章".into(),
            content: "请输入本人已支付的爱发电会员订单号（16～32 位数字）。仅提交给 Kovela 官方服务核验，绑定后公开展示徽章。".into(),
            buttons: vec![
                dialog::DialogButton { id: "cancel".into(), primary: false, content: "取消".into() },
                dialog::DialogButton { id: "link".into(), primary: true, content: "绑定并展示".into() },
            ],
        }).await;
        if result.clicked_btn_id != "link" { return; }
        match crate::normalize_order(&result.input_result) {
            Ok(order) => Some(order),
            Err(message) => return notify(message, Tone::Error),
        }
    };
    // 对话框打开期间可能切换账号或服务。重新读取宿主账号，并且只接受原来的管理身份。
    let saved = match session(None, super::SessionMode::Reuse).await {
        Ok(saved) => saved,
        Err(refusal) => return notify(refusal.message, Tone::Error),
    };
    if saved.player.id != player || !with(|s| manager(s) == Some(&saved)) {
        return notify("账号、权限或服务已切换，请刷新后重试", Tone::Error);
    }
    match api::update_badge(&saved.token, order).await {
        Ok(me) => {
            let visible = me.player.badge.is_some();
            if !super::apply_change(saved, me) { return; }
            let message = if remove { "已解除会员绑定" } else if visible { "已绑定并展示会员徽章" } else { "已绑定会员，当前资料未公开展示徽章" };
            notify(message, Tone::Success);
        }
        Err(error) => {
            let message = match error.status {
                401 => "登录已失效，请返回排行榜刷新后重试".into(),
                429 => "操作过于频繁，请稍后重试".into(),
                _ => error.message,
            };
            notify(format!("会员徽章设置失败：{message}"), Tone::Error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
