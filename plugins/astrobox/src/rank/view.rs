//! 插件页面。宿主把插件页固定在深色容器里渲染，这里只做深色配色。

use super::{State, Tone, format, game_name, ui};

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

fn avatar(url: Option<&str>, name: &str, size: u32) -> ui::Element {
    match url.filter(|url| url.starts_with("https://") || url.starts_with("http://")) {
        Some(url) => el(ui::ElementType::Image, None)
            .prop("src", url)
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
    }
}

fn header(s: &State) -> ui::Element {
    let account = match (&s.profile, s.settings.consent) {
        (Some(profile), true) => row(8)
            .child(avatar(s.settings.session.as_ref().and_then(|v| v.player.avatar.as_ref()).map(|a| a.url.as_str()), &profile.name, 28))
            .child(text(&profile.name, 14, color::ON_SURFACE)),
        (None, true) => row(8).child(text("正在读取账号…", 13, color::MUTED)),
        (_, false) => row(8).child(text("未开启", 13, color::MUTED)),
    };
    column(10).width_full()
        .child(crate::theme::app_bar(Some(("返回激活", "rank-back", false)), "游戏排行榜", vec![
            button(if s.refreshing { "刷新中…" } else { "刷新" }, "refresh", false),
        ]))
        .child(row(8).width_full().child(account.flex_grow(1.0).min_width(0))
            .child(button("官网分享", "help", false))
            .child(button(if s.settings_open { "收起" } else { "设置" }, "settings-toggle", false)))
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
            "开启后会向排行榜服务发送 AstroBox 账号标识、昵称和成绩。官网和分享图会公开昵称、成绩及你选择的头像缩略图。可在设置中隐藏或删除，换机或卸载后可能无法管理原成绩。",
            13,
            color::MUTED,
        ));
    if let Some(game) = &s.consent_asked_by {
        body = body.child(text(&format!("「{}」正在等待上传成绩。", game_name(s, game)), 13, color::PRIMARY));
    }
    body.child(row(8).child(button("昵称和头像", "consent-accept", true)).child(button("仅昵称", "consent-name", false)))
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
    let mut games = el(ui::ElementType::Select, None)
        .prop("value", &selected)
        .prop("aria-label", "游戏")
        .width_full()
        .on(ui::Event::Change, "game-select");
    for id in &packages {
        games = games.child(el(ui::ElementType::Option, Some(&game_name(s, id))).prop("value", id));
    }
    let mut block = column(10).width_full().child(games);

    let game = s.games.iter().find(|g| Some(&g.id) == s.selected_game.as_ref());
    if let Some(game) = game {
        if game.boards.len() > 1 {
            let mut boards = el(ui::ElementType::Select, None)
                .prop("value", s.selected_board.as_deref().unwrap_or(""))
                .prop("aria-label", "榜单")
                .width_full()
                .on(ui::Event::Change, "board-select");
            for board in &game.boards {
                boards = boards.child(el(ui::ElementType::Option, Some(&board.name)).prop("value", &board.id));
            }
            block = block.child(boards);
        }
        let periods = game
            .boards
            .iter()
            .find(|b| Some(&b.id) == s.selected_board.as_ref())
            .map(|b| b.periods.clone())
            .unwrap_or_default();
        if periods.len() > 1 {
            let mut tabs = row(8);
            for period in &periods {
                let label = match period.as_str() {
                    "week" => "本周",
                    "day" => "今日",
                    _ => "总榜",
                };
                tabs = tabs.child(button(label, &format!("period:{period}"), *period == s.period));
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
    div().width(36).flex_shrink(0.0).child(text(&rank.to_string(), 16, tint))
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
    let title = format!("{} · 共 {} 人", board.board.name, board.total);
    body = body.child(row(8).width_full().child(text(&title, 14, color::MUTED).flex_grow(1.0)).child(if s.loading_board {
        text("更新中…", 12, color::MUTED)
    } else {
        div()
    }));
    if let Some(me) = &board.me {
        let mine = format!("我的名次：第 {} 名 · {}", me.rank, format::score(&me.value, &board.board.format, unit));
        body = body.child(div().padding(10).radius(12).bg(color::ME).child(text(&mine, 14, color::ON_SURFACE)));
    }
    if board.entries.is_empty() {
        return body.child(text("还没有人上榜", 13, color::MUTED));
    }
    for entry in &board.entries {
        let url = entry.player.avatar.as_ref().map(|a| a.url.clone());
        let line = row(10)
            .width_full()
            .padding(8)
            .radius(12)
            .bg(if entry.me { color::ME } else { color::SURFACE })
            .child(rank_badge(entry.rank))
            .child(avatar(url.as_deref(), &entry.player.name, 32))
            .child(text(&entry.player.name, 14, color::ON_SURFACE).flex_grow(1.0).min_width(0))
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
        .width_full()
        .prop("placeholder", placeholder)
        .prop("default-value", value)
        .on(ui::Event::Input, event)
        .on(ui::Event::Change, event)
}

fn settings_card(s: &State) -> ui::Element {
    let mut body = card()
        .child(text("服务地址", 14, color::ON_SURFACE))
        .child(text("填 local 使用本地排行榜（只在这台手机上，适合开发调试）；正式服务填 https:// 开头的地址。", 12, color::MUTED))
        .child(row(8).width_full().child(input("https://rank.example.com/v1 或 local", &s.server_input, "server-input").flex_grow(1.0)).child(button("保存", "server-save", true)))
        .child(text("开发者模式", 14, color::ON_SURFACE))
        .child(text("服务端还没登记的快应用，把包名填在这里也能收发消息。多个包名用逗号分隔。", 12, color::MUTED))
        .child(row(8).width_full().child(input("com.example.game", &s.dev_input, "dev-input").flex_grow(1.0)).child(button("保存", "dev-save", true)))
        .child(text("隐私", 14, color::ON_SURFACE));
    let mut privacy = column(8).width_full();
    if s.settings.consent {
        let mut avatar_actions = row(8).child(button(if s.settings.share_avatar { "更新头像" } else { "公开头像" }, "avatar-update", false));
        if s.settings.share_avatar || s.settings.session.as_ref().is_some_and(|v| v.player.avatar.is_some()) {
            avatar_actions = avatar_actions.child(button("移除头像", "avatar-remove", false));
        }
        privacy = privacy
            .child(avatar_actions)
            .child(button("停止上传", "consent-revoke", false))
            .child(button(if s.settings.hidden { "在榜单上显示我" } else { "在榜单上隐藏我" }, "hide-toggle", false))
            .child(button("删除我的数据", "delete-me", false));
    } else {
        privacy = privacy.child(text("尚未开启上传", 13, color::MUTED));
    }
    body = body.child(privacy);
    body
}

fn footer(s: &State) -> ui::Element {
    let server = if s.settings.is_local() { "本地模式".to_string() } else { s.settings.server.clone() };
    let devices = match s.devices.len() {
        0 => "没有已连接的设备".to_string(),
        1 => format!("已连接 {}", s.devices[0].1),
        n => format!("已连接 {n} 台设备"),
    };
    row(8)
        .width_full()
        .child(text(&format!("{devices} · {server}"), 12, color::MUTED).flex_grow(1.0))
}

pub fn page(s: &State) -> ui::Element {
    let mut page = column(14).padding(16).width_full().max_width(560).child(header(s));
    if !s.message.is_empty() {
        page = page.child(banner(&s.message, s.tone));
    }
    if !s.settings.consent {
        page = page.child(consent_card(s));
    }
    if s.settings_open {
        page = page.child(settings_card(s));
    }
    match selectors(s) {
        Some(selectors) => page = page.child(selectors).child(board_card(s)),
        None => {
            let hint = if s.refreshing {
                "正在读取游戏列表…"
            } else {
                "还没有接入 KovelaRank 的游戏。开发者可以在「设置 → 开发者模式」里添加自己的快应用包名"
            };
            page = page.child(card().child(text(hint, 13, color::MUTED)));
        }
    }
    if let Some(activity) = activity_card(s) {
        page = page.child(activity);
    }
    page = page.child(footer(s));
    column(0).align_center().width_full().child(page)
}
