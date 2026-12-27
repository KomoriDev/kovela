//! 插件页面。宿主把插件页固定在深色容器里渲染，这里只做深色配色。

use super::{State, Tone, badge, format, game_name, ui};
use crate::{icons, theme};

mod color {
    pub const SURFACE: &str = "#211f26";
    pub const SURFACE_HIGH: &str = "#2b2930";
    pub const ON_SURFACE: &str = "#e6e0e9";
    pub const MUTED: &str = "#a9a3b0";
    pub const PRIMARY: &str = "#d0bcff";
    pub const ON_PRIMARY: &str = "#381e72";
    pub const ME: &str = "#3b2f5c";
    pub const GOLD: &str = "#f2c94c";
    pub const SILVER: &str = "#c9d1d9";
    pub const BRONZE: &str = "#d69a6a";
    pub const SUCCESS_BG: &str = "#1f3b2a";
    pub const SUCCESS: &str = "#b7f7c8";
    pub const ERROR_BG: &str = "#5a1f25";
    pub const ERROR: &str = "#ffdada";
    pub const INFO_BG: &str = "#36343b";
}

fn el(kind: ui::ElementType, content: Option<&str>) -> ui::Element {
    ui::Element::new(kind, content)
}

fn div() -> ui::Element {
    el(ui::ElementType::Div, None)
}

fn column(gap: u32) -> ui::Element {
    div().flex().flex_direction(ui::FlexDirection::Column).gap(gap).min_width(0)
}

fn row(gap: u32) -> ui::Element {
    div().flex().align_center().gap(gap).min_width(0)
}

fn text(content: &str, size: u32, tint: &str) -> ui::Element {
    el(ui::ElementType::P, Some(content)).size(size).text_color(tint)
}

fn card() -> ui::Element {
    column(10).padding(14).bg(color::SURFACE).radius(16).width_full()
}

fn button(label: &str, event: &str, primary: bool) -> ui::Element {
    let base = el(ui::ElementType::Button, Some(label)).size(14).height(36).padding_left(14).padding_right(14).radius(999).on(ui::Event::Click, event);
    if primary {
        base.bg(color::PRIMARY).text_color(color::ON_PRIMARY)
    } else {
        base.bg(color::SURFACE_HIGH).text_color(color::ON_SURFACE).prop("variant", "soft")
    }
}

fn avatar(s: &State, image: Option<&super::api::Avatar>, badge: Option<u8>, name: &str, size: u32) -> ui::Element {
    let source = image.and_then(|a| {
        if s.settings.is_local() && a.url.starts_with("https://") {
            Some(a.url.as_str())
        } else {
            s.portraits.get(&a.hash)
        }
    });
    let portrait = match source {
        Some(url) => el(ui::ElementType::Image, Some(url))
            .prop("alt", name)
            .width(size)
            .height(size)
            .radius(999)
            .flex_shrink(0.0),
        None => {
            let initial: String = name.chars().next().map(|c| c.to_string()).unwrap_or_else(|| "?".into());
            div()
                .width(size)
                .height(size)
                .radius(999)
                .bg(color::SURFACE_HIGH)
                .flex()
                .align_center()
                .justify_center()
                .flex_shrink(0.0)
                .child(text(&initial, size / 2, color::MUTED))
        }
    };
    let Some(badge) = badge.and_then(badge::lookup) else { return portrait };
    let edge = size / 2 + 2;
    div().relative().width(size).height(size).flex_shrink(0.0)
        .child(portrait)
        .child(el(ui::ElementType::Image, Some(&badge.source)).prop("alt", badge.label)
            .absolute().right(0).bottom(0).transform("translate(2px, 2px)").width(edge).height(edge))
}

fn header(s: &State) -> ui::Element {
    theme::app_bar(None, "Kovela", vec![
        theme::icon_button(icons::REFRESH, "刷新排行榜", "refresh", s.refreshing || s.loading_board),
        theme::icon_button(icons::SHARE, "前往官网分享", "help", false),
        theme::icon_button(icons::SLIDERS, "排行榜设置", "settings-toggle", false),
    ])
}

fn profile_row(s: &State) -> ui::Element {
    let name = s.profile.as_ref().map(|v| v.name.as_str()).unwrap_or("读取账号中…");
    let public = s.settings.session.as_ref().filter(|v| s.profile.is_some() && !s.settings.hidden && v.server == s.settings.server);
    let image = public.filter(|_| s.settings.share_avatar).and_then(|v| v.player.avatar.as_ref());
    let status = if s.settings.hidden { "已隐藏" } else if s.settings.is_local() { "本地模式" } else { "已开启" };
    theme::row(10)
        .child(avatar(s, image, public.and_then(|v| v.player.badge), name, 32))
        .child(theme::body(name).flex_grow(1.0).min_width(0))
        .child(theme::chip(status))
}

fn equal_button(label: &str, event: &str, selected: bool) -> ui::Element {
    button(label, event, selected).width(0).min_width(0).flex_grow(1.0).padding(0).height(40)
}

fn banner(message: &str, tone: Tone) -> ui::Element {
    let (bg, fg) = match tone {
        Tone::Info => (color::INFO_BG, color::ON_SURFACE),
        Tone::Success => (color::SUCCESS_BG, color::SUCCESS),
        Tone::Error => (color::ERROR_BG, color::ERROR),
    };
    div().padding(12).radius(12).bg(bg).width_full().child(text(message, 13, fg))
}

fn consent_card(s: &State) -> ui::Element {
    let mut body = card()
        .child(text("公开你的昵称和成绩", 16, color::ON_SURFACE))
        .child(text(
            "同一 AstroBox 账号跨端共用排名。开启后会上传账号标识、终端摘要、型号及成绩。公开昵称、型号、成绩和可选头像。请在升级前备份管理凭据。",
            13,
            color::MUTED,
        ));
    if let Some(game) = &s.consent_asked_by {
        body = body.child(text(&format!("「{}」正在等待上传成绩。", game_name(s, game)), 13, color::PRIMARY));
    }
    body.child(theme::row(8).child(equal_button("昵称和头像", "consent-accept", true)).child(equal_button("仅昵称", "consent-name", false)))
}

fn selectors(s: &State) -> Option<ui::Element> {
    let mut packages: Vec<String> = s.games.iter().map(|g| g.id.clone()).collect();
    for id in &s.settings.dev_games {
        if !packages.contains(id) {
            packages.push(id.clone());
        }
    }
    if packages.is_empty() {
        return None;
    }
    let selected = s.selected_game.clone().unwrap_or_default();
    let mut games = theme::select("选择游戏", "game-select").prop("value", &selected);
    for id in &packages {
        games = games.child(el(ui::ElementType::Option, Some(&game_name(s, id))).prop("value", id));
    }
    let mut block = column(10).width_full().child(games);

    let game = s.games.iter().find(|g| Some(&g.id) == s.selected_game.as_ref());
    if let Some(game) = game {
        if game.boards.len() > 1 {
            let mut boards = theme::select("选择榜单", "board-select")
                .prop("value", s.selected_board.as_deref().unwrap_or(""));
            for board in &game.boards {
                boards = boards.child(el(ui::ElementType::Option, Some(&board.name)).prop("value", &board.id));
            }
            block = block.child(boards);
        }
        let mut models = theme::select("设备型号", "model-select")
            .prop("value", &format!("model:{}", s.device_model))
            .child(el(ui::ElementType::Option, Some("全部型号")).prop("value", "model:"));
        for model in &s.device_models {
            models = models.child(el(ui::ElementType::Option, Some(model)).prop("value", &format!("model:{model}")));
        }
        block = block.child(models);
        let periods = game
            .boards
            .iter()
            .find(|b| Some(&b.id) == s.selected_board.as_ref())
            .map(|b| b.periods.clone())
            .unwrap_or_default();
        if periods.len() > 1 {
            let mut tabs = theme::row(8);
            for period in &periods {
                let label = match period.as_str() {
                    "week" => "本周",
                    "day" => "今日",
                    _ => "总榜",
                };
                tabs = tabs.child(equal_button(label, &format!("period:{period}"), *period == s.period));
            }
            block = block.child(tabs);
        }
    }
    Some(block)
}

fn rank_badge(rank: u64) -> ui::Element {
    let tint = match rank {
        1 => color::GOLD,
        2 => color::SILVER,
        3 => color::BRONZE,
        _ => color::MUTED,
    };
    let badge = div().width(28).height(28).flex_shrink(0.0).flex().align_center().justify_center().radius(14);
    if rank <= 3 {
        badge.bg(tint).child(text(&rank.to_string(), 14, color::SURFACE))
    } else {
        badge.child(text(&rank.to_string(), 14, tint))
    }
}

fn board_card(s: &State) -> ui::Element {
    let mut body = card();
    if s.loading_board && s.board.is_none() {
        return body.child(text("正在加载排行榜…", 13, color::MUTED));
    }
    let Some(board) = &s.board else {
        let hint = if !s.board_error.is_empty() {
            s.board_error.as_str()
        } else if s.selected_board.is_none() {
            "这个游戏还没有成绩。在手环上玩一局并同步后再来看看"
        } else {
            "暂无数据"
        };
        return body.child(text(hint, 13, color::MUTED));
    };
    let unit = board.board.unit.as_deref();
    let count = if s.loading_board { "更新中…".into() } else { format!("{} 人", board.total) };
    body = body.child(theme::row(8)
        .child(theme::section(&board.board.name).flex_grow(1.0).min_width(0))
        .child(theme::label(&count).flex_shrink(0.0)));
    if let Some(me) = &board.me {
        let mine = format!("我的名次：第 {} 名 · {}", me.rank, format::score(&me.value, &board.board.format, unit));
        body = body.child(div().padding(10).radius(12).bg(color::ME).child(text(&mine, 14, color::ON_SURFACE)));
    }
    if board.entries.is_empty() {
        return body.child(text("还没有人上榜", 13, color::MUTED));
    }
    for entry in &board.entries {
        let mut player = column(2).flex_grow(1.0).min_width(0)
            .child(text(&entry.player.name, 14, color::ON_SURFACE));
        if s.device_model.is_empty() {
            let model = if entry.device_model.is_empty() { "型号未知" } else { &entry.device_model };
            player = player.child(text(model, 12, color::MUTED));
        }
        let line = row(8)
            .width_full()
            .padding(6)
            .radius(12)
            .bg(if entry.me { color::ME } else { color::SURFACE })
            .child(rank_badge(entry.rank))
            .child(avatar(s, entry.player.avatar.as_ref(), entry.player.badge, &entry.player.name, 28))
            .child(player)
            .child(text(&format::score(&entry.value, &board.board.format, unit), 14, color::ON_SURFACE).flex_shrink(0.0));
        body = body.child(line);
    }
    body
}

fn activity_card(s: &State) -> Option<ui::Element> {
    if s.activity.is_empty() {
        return None;
    }
    let mut body = card().child(text("最近同步", 14, color::MUTED));
    for line in &s.activity {
        body = body.child(text(line, 13, color::ON_SURFACE));
    }
    Some(body)
}

fn input(placeholder: &str, value: &str, event: &str) -> ui::Element {
    el(ui::ElementType::Input, None)
        .width(0).min_width(0).height(40).flex_grow(1.0)
        .prop("placeholder", placeholder)
        .prop("default-value", value)
        .on(ui::Event::Input, event)
        .on(ui::Event::Change, event)
}

fn settings_card(s: &State) -> ui::Element {
    let mut privacy = card().child(theme::section("账号与隐私"));
    if s.settings.consent {
        privacy = privacy.child(profile_row(s));
        if let Some(saved) = s.settings.session.as_ref().filter(|_| s.profile.is_some()) {
            if !s.settings.is_local() {
                let role = if saved.can_manage { "管理终端" } else { "同步终端" };
                let short_id: String = saved.player.id.chars().take(8).collect();
                privacy = privacy.child(theme::label(&format!("{role} · 玩家 ID 前缀 {short_id}")));
                privacy = if saved.can_manage {
                    privacy.child(theme::label("升级插件可能清空本地凭据。请先备份，以便恢复资料管理权限。"))
                        .child(button("备份管理凭据", "management-export", false))
                } else {
                    privacy.child(theme::label("本终端可同步成绩和查看本人排名。要管理资料，请导入原终端的备份。"))
                        .child(button("恢复管理凭据", "management-restore", false))
                };
            }
            if saved.can_manage {
                let mut avatar_actions = theme::row(8).child(equal_button(if s.settings.share_avatar { "更新头像" } else { "公开头像" }, "avatar-update", false));
                if s.settings.share_avatar || saved.player.avatar.is_some() || s.settings.hidden {
                    avatar_actions = avatar_actions.child(equal_button("移除头像", "avatar-remove", false));
                }
                privacy = privacy.child(avatar_actions)
                    .child(button(if s.settings.hidden { "恢复上榜" } else { "隐藏排名" }, "hide-toggle", false))
                    .child(theme::link("删除我的数据", "delete-me").text_color(theme::color::ERROR));
            }
        } else {
            privacy = privacy.child(button("重新读取账号", "refresh", false));
        }
        privacy = privacy.child(button("停止本机上传", "consent-revoke", false));
    } else {
        privacy = privacy.child(text("尚未开启上传", 13, color::MUTED));
    }
    let mut content = column(16).width_full().child(privacy);
    if let Some(saved) = badge::manager(s) {
        let current = saved.player.badge.and_then(badge::lookup);
        let mut membership = card().child(theme::section("会员徽章"));
        if let Some(current) = current {
            membership = membership.child(theme::body(current.label));
        } else if s.settings.hidden {
            membership = membership.child(theme::label("排名隐藏期间不展示徽章，仍可解除绑定。"));
        }
        membership = membership.child(theme::label("用本人的爱发电会员订单绑定，续费后自动更新。每份会员只能绑定一名玩家。排行榜仅展示徽章，不公开订单号或爱发电账号。"));
        if current.is_none() && !s.settings.hidden {
            membership = membership.child(button("用会员订单绑定", "badge-link", true));
        }
        content = content.child(membership.child(button("解除会员绑定", "badge-remove", false)));
    }
    if let Some(activity) = activity_card(s) { content = content.child(activity); }
    content.child(card()
        .child(theme::section("开发者设置"))
        .child(theme::label("服务地址 · local 仅保存在本机"))
        .child(theme::row(8).child(input("https://… 或 local", &s.server_input, "server-input")).child(button("保存", "server-save", false)))
        .child(theme::label("调试包名 · 多个包名用逗号分隔"))
        .child(theme::row(8).child(input("com.example.game", &s.dev_input, "dev-input")).child(button("保存", "dev-save", false))))
}

fn footer(s: &State) -> ui::Element {
    let devices = match s.devices.len() {
        0 => "没有已连接的设备".to_string(),
        1 => format!("已连接 {}", s.devices[0].1),
        n => format!("已连接 {n} 台设备"),
    };
    theme::centered(theme::label(&devices).min_width(0))
}

pub fn page(s: &State) -> ui::Element {
    let mut page = theme::page();
    if s.settings_open {
        page = page.child(theme::app_bar(Some(("返回排行榜", "settings-toggle", false)), "排行榜设置", vec![]));
        if !s.message.is_empty() { page = page.child(banner(&s.message, s.tone)); }
        return theme::shell().child(page.child(settings_card(s)));
    }
    page = page.child(header(s)).child(theme::navigation(true, false));
    if !s.message.is_empty() {
        page = page.child(banner(&s.message, s.tone));
    }
    if !s.settings.consent {
        page = page.child(consent_card(s));
    } else {
        page = page.child(profile_row(s));
    }
    match selectors(s) {
        Some(selectors) => page = page.child(selectors).child(board_card(s)),
        None => {
            let hint = if s.refreshing {
                "正在读取游戏列表…"
            } else {
                "暂无可用的游戏榜单"
            };
            page = page.child(card().child(text(hint, 13, color::MUTED)));
        }
    }
    theme::shell().child(page.child(footer(s)))
}
