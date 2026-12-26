//! Material Design 3（M3）令牌与插件 UI 的控件构造器。
//!
//! 宿主把插件页面固定在深色容器里渲染：前端组件写死 `appearance="dark"`、
//! `bg-[#191919]`、`text-white`，容器本身不跟随 `os.appearance()`——那个接口
//! 返回的是宿主应用级主题，用在插件页上会在应用处于浅色时画出一张亮卡片。
//! 因此这里只实现 M3 深色方案，配色取 Material 3 baseline 紫（色相与品牌
//! #7C3AED 一致，深浅两档都能保证与白/深色文字的对比度）。
//!
//! 宿主用 Radix Themes 渲染这些元素，`bg`/`text-color`/`radius`/`border` 等
//! 都会变成行内样式，因此行内样式能压过组件默认样式；复合控件（TEXTAREA、
//! PROGRESS 之类）的样式落在组件根节点上，不是内部的原生控件。
//!
//! 界面骨架统一为：顶栏（返回 · 标题 · 服务状态 · 更多）→ 分段步骤条 →
//! 大标题与一句说明 → 状态横幅 → 一到两张内容卡片 → 唯一的主按钮 → 页脚。

use crate::{ServiceStatus, SERVICE_STATUS_EVENT, icons, ui};

/// M3 深色配色角色，名称沿用 Material 3 的 token 名。
pub(crate) mod color {
    pub(crate) const PRIMARY: &str = "#d0bcff";
    pub(crate) const ON_PRIMARY: &str = "#381e72";
    pub(crate) const PRIMARY_CONTAINER: &str = "#4f378b";
    pub(crate) const ON_PRIMARY_CONTAINER: &str = "#eaddff";
    pub(crate) const SECONDARY_CONTAINER: &str = "#4a4458";
    pub(crate) const ON_SECONDARY_CONTAINER: &str = "#e8def8";
    pub(crate) const SURFACE_CONTAINER: &str = "#211f26";
    pub(crate) const SURFACE_CONTAINER_HIGH: &str = "#2b2930";
    pub(crate) const SURFACE_CONTAINER_HIGHEST: &str = "#36343b";
    pub(crate) const ON_SURFACE: &str = "#e6e0e9";
    pub(crate) const ON_SURFACE_VARIANT: &str = "#cac4d0";
    pub(crate) const OUTLINE_VARIANT: &str = "#49454f";
    pub(crate) const TRANSPARENT: &str = "transparent";
    pub(crate) const SUCCESS: &str = "#8fdba8";
    pub(crate) const SUCCESS_CONTAINER: &str = "#1f3b2a";
    pub(crate) const ON_SUCCESS_CONTAINER: &str = "#b7f7c8";
    pub(crate) const ERROR: &str = "#ffb4ab";
    pub(crate) const ERROR_CONTAINER: &str = "#5a1f25";
    pub(crate) const ON_ERROR_CONTAINER: &str = "#ffdada";
}

/// M3 圆角等级。
pub(crate) mod shape {
    pub(crate) const SMALL: u32 = 8;
    pub(crate) const MEDIUM: u32 = 12;
    pub(crate) const LARGE: u32 = 16;
    /// M3 标准按钮是全圆角药丸形。
    pub(crate) const FULL: u32 = 999;
}

/// 用到的 M3 字号（dp）。
pub(crate) mod type_scale {
    pub(crate) const HEADLINE_SMALL: u32 = 24;
    pub(crate) const TITLE_MEDIUM: u32 = 16;
    pub(crate) const BODY_MEDIUM: u32 = 14;
    pub(crate) const LABEL_MEDIUM: u32 = 12;
}

/// M3 的 4dp 间距栅格。
pub(crate) mod space {
    pub(crate) const ONE: u32 = 4;
    pub(crate) const TWO: u32 = 8;
    pub(crate) const THREE: u32 = 12;
    pub(crate) const FOUR: u32 = 16;
    pub(crate) const FIVE: u32 = 20;
}

/// M3 标准缓动（standard easing）下的颜色过渡。
const TRANSITION: &str = "background-color 200ms cubic-bezier(0.2, 0, 0, 1), \
                          color 200ms cubic-bezier(0.2, 0, 0, 1), \
                          border-color 200ms cubic-bezier(0.2, 0, 0, 1), \
                          opacity 200ms cubic-bezier(0.2, 0, 0, 1)";

const BUTTON_HEIGHT: u32 = 44;
const TOOL_SIZE: u32 = 40;
const FIELD_HEIGHT: u32 = 56;
const PROGRESS_HEIGHT: u32 = 6;
const LINK_HEIGHT: u32 = 32;
const BADGE_WIDTH: u32 = 92;
const BADGE_HEIGHT: u32 = 28;

/// 状态横幅与时间线共用的语气。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tone {
    #[default]
    Info,
    Progress,
    Success,
    Error,
}

/// 步骤状态：已完成 / 当前 / 失败（停在这一段）/ 未开始。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepState {
    Done,
    Current,
    Failed,
    Upcoming,
}

impl StepState {
    pub(crate) fn of(index: usize, reached: usize, failed: bool) -> Self {
        match index.cmp(&reached) {
            std::cmp::Ordering::Less => Self::Done,
            std::cmp::Ordering::Equal if failed => Self::Failed,
            std::cmp::Ordering::Equal => Self::Current,
            std::cmp::Ordering::Greater => Self::Upcoming,
        }
    }
}

fn div() -> ui::Element {
    ui::Element::new(ui::ElementType::Div, None)
}

fn column(gap: u32) -> ui::Element {
    div().flex().flex_direction(ui::FlexDirection::Column).gap(gap).min_width(0)
}

/// 页面内容与页脚共享宿主的深色底。
pub(crate) fn shell() -> ui::Element {
    column(space::TWO).align_center().width_full()
}

/// 无额外边框的内容列。
pub(crate) fn page() -> ui::Element {
    column(space::FOUR)
        .padding(space::FOUR)
        .width_full()
        .max_width(560)
}

/// 横向排布的一行，用来让 chip 之类的元素按内容宽度收窄。
pub(crate) fn row(gap: u32) -> ui::Element {
    div().flex().gap(gap).align_center().width_full().min_width(0)
}

/// 按内容收窄的一组控件（工具按钮之类）。不能用 `row`：它占满整行，
/// 放进标题行会把标题挤成一列一个字。
pub(crate) fn cluster(gap: u32) -> ui::Element {
    div().flex().gap(gap).align_center().flex_shrink(0.0)
}

/// 图标。图标串里写死 20×20，换成需要的尺寸后再交给宿主。
pub(crate) fn icon(svg: &str, size: u32, tint: &str) -> ui::Element {
    let markup = svg.replacen(
        r#"width="20" height="20""#,
        &format!(r#"width="{size}" height="{size}""#),
        1,
    );
    ui::Element::new(ui::ElementType::Svg, Some(&markup))
        .width(size)
        .height(size)
        .flex()
        .align_center()
        .justify_center()
        .flex_shrink(0.0)
        .text_color(tint)
}

// ───────────────────────────── 文字 ─────────────────────────────

/// M3 headlineSmall：每屏一个的大标题。
pub(crate) fn headline(text: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::P, Some(text))
        .size(type_scale::HEADLINE_SMALL)
        .text_color(color::ON_SURFACE)
}

/// 大标题下面那句说明：这一屏要做什么。
pub(crate) fn supporting(text: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::P, Some(text))
        .size(type_scale::BODY_MEDIUM)
        .text_color(color::ON_SURFACE_VARIANT)
}

/// M3 titleMedium：卡片标题。
pub(crate) fn section(text: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::P, Some(text))
        .size(type_scale::TITLE_MEDIUM)
        .text_color(color::ON_SURFACE)
}

/// M3 bodyMedium：正文。
pub(crate) fn body(text: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::P, Some(text))
        .size(type_scale::BODY_MEDIUM)
        .text_color(color::ON_SURFACE)
}

/// M3 labelMedium：辅助说明。
pub(crate) fn label(text: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::P, Some(text))
        .size(type_scale::LABEL_MEDIUM)
        .text_color(color::ON_SURFACE_VARIANT)
}

// ───────────────────────────── 顶栏与步骤 ─────────────────────────────

/// 两个视图共用一行，按钮从相同的零基宽分配空间，不参与顶栏排版。
pub(crate) fn navigation(ranking: bool, locked: bool) -> ui::Element {
    let tab = |svg: &str, label: &str, event: &str, selected: bool| {
        let (bg, fg) = if selected {
            (color::SECONDARY_CONTAINER, color::ON_SECONDARY_CONTAINER)
        } else {
            (color::TRANSPARENT, color::ON_SURFACE_VARIANT)
        };
        let content = cluster(space::TWO)
            .child(icon(svg, 18, fg))
            .child(body(label).text_color(fg));
        let segment = ui::Element::new(ui::ElementType::Button, None)
            .width(0).min_width(0).flex_grow(1.0).height(TOOL_SIZE)
            .padding(0).margin(0).flex().align_center().justify_center()
            .radius(shape::MEDIUM).bg(bg).text_color(fg).transition(TRANSITION)
            .prop("aria-label", label).prop("aria-pressed", if selected { "true" } else { "false" })
            .child(content);
        if selected { segment } else if locked { segment.disabled().opacity(0.5) }
        else { segment.on(ui::Event::Click, event) }
    };
    row(space::ONE).padding(space::ONE).radius(shape::LARGE).bg(color::SURFACE_CONTAINER)
        .child(tab(icons::KEY, "应用激活", "rank-back", !ranking))
        .child(tab(icons::TROPHY, "排行榜", "rank-open", ranking))
}

/// 顶栏只放紧凑工具。整行按钮应放在标题下方。
pub(crate) fn app_bar(back: Option<(&str, &str, bool)>, title: &str, actions: Vec<ui::Element>) -> ui::Element {
    let mut bar = row(space::ONE);
    if let Some((label, event, disabled)) = back {
        bar = bar.child(icon_button(icons::ARROW_LEFT, label, event, disabled));
    }
    bar = bar.child(section(title).flex_grow(1.0).min_width(0).padding_left(
        if back.is_some() { space::ONE } else { 0 },
    ));
    for action in actions {
        bar = bar.child(action);
    }
    bar
}

/// 分段步骤条：每段一根进度条 + 序号文字，走过的段落点亮。
/// `current` 从 1 起算；大于段数表示全部完成。
pub(crate) fn stepper(labels: &[&str], current: u32) -> ui::Element {
    let mut bar = div().flex().gap(space::TWO).width_full();
    for (index, text) in labels.iter().enumerate() {
        let position = index as u32 + 1;
        let (track, ink) = match position.cmp(&current) {
            std::cmp::Ordering::Less => (color::PRIMARY, color::ON_SURFACE_VARIANT),
            std::cmp::Ordering::Equal => (color::PRIMARY, color::PRIMARY),
            std::cmp::Ordering::Greater => (color::SURFACE_CONTAINER_HIGHEST, color::ON_SURFACE_VARIANT),
        };
        let caption = if position < current { format!("✓ {text}") } else { format!("{position} · {text}") };
        bar = bar.child(
            column(space::TWO)
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .child(div().width_full().height(4).radius(2).bg(track).transition(TRANSITION))
                .child(
                    ui::Element::new(ui::ElementType::P, Some(&caption))
                        .size(type_scale::LABEL_MEDIUM)
                        .text_color(ink)
                        .transition(TRANSITION),
                ),
        );
    }
    bar
}

/// 大标题 + 说明，构成每一屏的开头。
pub(crate) fn intro(title: &str, text: &str) -> ui::Element {
    let block = column(space::TWO).width_full().child(headline(title));
    if text.is_empty() { block } else { block.child(supporting(text)) }
}

// ───────────────────────────── 容器 ─────────────────────────────

/// M3 surface container：承载一组相关内容的卡片。
pub(crate) fn card() -> ui::Element {
    column(space::THREE)
        .padding(space::FOUR)
        .width_full()
        .bg(color::SURFACE_CONTAINER)
        .radius(shape::LARGE)
        .border(1, color::OUTLINE_VARIANT)
}

/// 突出显示的卡片：推荐路径用主色描边。
pub(crate) fn featured_card() -> ui::Element {
    card().bg(color::SURFACE_CONTAINER_HIGH).border(1, color::PRIMARY_CONTAINER)
}

/// 卡片标题行：图标底座 + 标题 + 可选的右侧元素。
pub(crate) fn card_header(svg: &str, title: &str, trailing: Option<ui::Element>) -> ui::Element {
    let header = row(space::THREE)
        .child(icon_tile(svg, color::SECONDARY_CONTAINER, color::ON_SECONDARY_CONTAINER))
        .child(section(title).flex_grow(1.0).min_width(0));
    match trailing {
        Some(element) => header.child(cluster(0).child(element)),
        None => header,
    }
}

/// 圆角方块里的图标，用作卡片与列表项的视觉锚点。
fn icon_tile(svg: &str, background: &str, tint: &str) -> ui::Element {
    div()
        .flex()
        .align_center()
        .justify_center()
        .width(36)
        .height(36)
        .flex_shrink(0.0)
        .radius(shape::MEDIUM)
        .bg(background)
        .child(icon(svg, 20, tint))
}

// ───────────────────────────── 标签与横幅 ─────────────────────────────

/// M3 assist chip：标注绑定状态之类的短信息。
pub(crate) fn chip(text: &str) -> ui::Element {
    tag(text, color::SECONDARY_CONTAINER, color::ON_SECONDARY_CONTAINER)
}

/// 主色标签：「推荐」「离线」这类需要一眼看到的标注。
pub(crate) fn accent_chip(text: &str) -> ui::Element {
    tag(text, color::PRIMARY_CONTAINER, color::ON_PRIMARY_CONTAINER)
}

fn tag(text: &str, background: &str, foreground: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::Span, Some(text))
        .size(type_scale::LABEL_MEDIUM)
        .text_color(foreground)
        .padding_top(2)
        .padding_bottom(2)
        .padding_left(space::TWO)
        .padding_right(space::TWO)
        .bg(background)
        .radius(shape::FULL)
        .flex_shrink(0.0)
}

fn tone_colors(tone: Tone) -> (&'static str, &'static str, &'static str) {
    match tone {
        Tone::Info => (icons::INFO, color::SURFACE_CONTAINER_HIGH, color::ON_SURFACE),
        Tone::Progress => (icons::LOADER, color::SECONDARY_CONTAINER, color::ON_SECONDARY_CONTAINER),
        Tone::Success => (icons::CIRCLE_CHECK, color::SUCCESS_CONTAINER, color::ON_SUCCESS_CONTAINER),
        Tone::Error => (icons::CIRCLE_ALERT, color::ERROR_CONTAINER, color::ON_ERROR_CONTAINER),
    }
}

/// 状态横幅：图标 + 一句话，按语气上色；可以带一个行内动作。
pub(crate) fn banner(text: &str, tone: Tone, action: Option<ui::Element>) -> ui::Element {
    let (svg, background, foreground) = tone_colors(tone);
    let glyph = icon(svg, 18, foreground);
    let glyph = if tone == Tone::Progress { glyph.animation("spin 1s linear infinite") } else { glyph };
    let mut content = column(space::ONE)
        .flex_grow(1.0)
        .align_start()
        .child(ui::Element::new(ui::ElementType::P, Some(text))
            .size(type_scale::BODY_MEDIUM)
            .text_color(foreground));
    if let Some(action) = action {
        content = content.child(action.text_color(foreground));
    }
    div()
        .flex()
        .gap(space::THREE)
        .align_start()
        .width_full()
        .padding(space::THREE)
        .bg(background)
        .radius(shape::MEDIUM)
        .transition(TRANSITION)
        .child(glyph.margin_top(1))
        .child(content)
}

/// 固定尺寸的服务状态按钮，异常时可展开原因。
pub(crate) fn service_badge(status: ServiceStatus) -> ui::Element {
    let (text, background, foreground) = match status {
        ServiceStatus::Checking => ("○ 检查中", color::SURFACE_CONTAINER_HIGH, color::ON_SURFACE_VARIANT),
        ServiceStatus::Healthy => ("● 服务正常", color::SUCCESS_CONTAINER, color::ON_SUCCESS_CONTAINER),
        ServiceStatus::Unstable => ("○ 连接不稳", color::SURFACE_CONTAINER_HIGH, color::ON_SURFACE_VARIANT),
        ServiceStatus::Unavailable => ("● 服务异常", color::ERROR_CONTAINER, color::ON_ERROR_CONTAINER),
    };
    let badge = ui::Element::new(ui::ElementType::Badge, Some(text))
        .size(type_scale::LABEL_MEDIUM)
        .width(BADGE_WIDTH)
        .height(BADGE_HEIGHT)
        .flex()
        .align_center()
        .justify_center()
        .bg(background)
        .text_color(foreground)
        .radius(shape::FULL)
        .flex_shrink(0.0)
        .transition(TRANSITION);
    ui::Element::new(ui::ElementType::Button, None)
        .width(BADGE_WIDTH)
        .height(BADGE_HEIGHT)
        .padding(0)
        .margin(0)
        .bg(color::TRANSPARENT)
        .radius(shape::FULL)
        .flex_shrink(0.0)
        .prop("variant", "ghost")
        .prop("aria-label", text.trim_start_matches(['●', '○', ' ']))
        .on(ui::Event::Click, SERVICE_STATUS_EVENT)
        .child(badge)
}

pub(crate) fn service_reason(status: ServiceStatus, reason: &str, locked: bool, running: bool) -> ui::Element {
    let action = link(if running { "检测中…" } else { "重新检测" }, "service-recheck");
    let action = Some(if locked || running { action.disabled() } else { action });
    if status == ServiceStatus::Unstable {
        banner(&format!("{reason}。可以继续尝试在线激活，或换个网络再试。"), Tone::Info, action)
    } else {
        banner(reason, Tone::Error, action)
    }
}

// ───────────────────────────── 输入 ─────────────────────────────

/// M3 filled text field：容器用 surface container（最高），文字用 bodyLarge（16dp）。
pub(crate) fn field(placeholder: &str, event: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::Textarea, None)
        .height(FIELD_HEIGHT)
        .width_full()
        .padding(space::TWO)
        .bg(color::SURFACE_CONTAINER_HIGHEST)
        .radius(shape::SMALL)
        .transition(TRANSITION)
        .prop("size", "3")
        .prop("placeholder", placeholder)
        .on(ui::Event::Input, event)
}

/// 带标签的字段：标签在上、控件在下，可选一行提示。
pub(crate) fn labeled(text: &str, control: ui::Element, hint: Option<&str>) -> ui::Element {
    let block = column(space::TWO).width_full().child(label(text)).child(control);
    match hint {
        Some(hint) => block.child(label(hint)),
        None => block,
    }
}

pub(crate) fn select(placeholder: &str, event: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::Select, None)
        .width_full()
        .min_width(0)
        .height(TOOL_SIZE)
        .bg(color::SURFACE_CONTAINER_HIGHEST)
        .radius(shape::SMALL)
        .prop("size", "3")
        .prop("placeholder", placeholder)
        .prop("aria-label", placeholder)
        .on(ui::Event::Change, event)
}

// ───────────────────────────── 按钮 ─────────────────────────────

fn tool_button(svg: &str, label: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::Button, None)
        .width(TOOL_SIZE)
        .height(TOOL_SIZE)
        .padding(0)
        .margin(0)
        .flex()
        .align_center()
        .justify_center()
        .flex_shrink(0.0)
        .bg(color::TRANSPARENT)
        .text_color(color::ON_SURFACE_VARIANT)
        .radius(shape::FULL)
        .prop("variant", "ghost")
        .prop("aria-label", label)
        .prop("title", label)
        .child(icon(svg, 20, color::ON_SURFACE_VARIANT))
}

pub(crate) fn icon_button(svg: &str, label: &str, event: &str, disabled: bool) -> ui::Element {
    let button = tool_button(svg, label).on(ui::Event::Click, event);
    let button = if disabled { button.disabled().opacity(0.38) } else { button };
    ui::Element::new(ui::ElementType::Tooltip, None)
        .prop("content", label)
        .child(button)
}

pub(crate) fn more_menu(items: &[(&str, &str)], disabled: bool) -> ui::Element {
    let trigger = tool_button(icons::MORE, "更多操作");
    let mut content = ui::Element::new(ui::ElementType::DropdownMenuContent, None)
        .prop("align", "end");
    for (label, event) in items {
        content = content.child(
            if disabled {
                ui::Element::new(ui::ElementType::DropdownMenuItem, Some(label)).disabled()
            } else {
                ui::Element::new(ui::ElementType::DropdownMenuItem, Some(label))
                    .on(ui::Event::Click, event)
            },
        );
    }
    ui::Element::new(ui::ElementType::DropdownMenuRoot, None)
        .child(ui::Element::new(ui::ElementType::DropdownMenuTrigger, None)
            .child(ui::Element::new(ui::ElementType::Tooltip, None)
                .prop("content", "更多操作")
                .child(if disabled { trigger.disabled().opacity(0.38) } else { trigger })))
        .child(content)
}

fn button(label: &str, event: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::Button, Some(label))
        .size(type_scale::BODY_MEDIUM)
        .height(BUTTON_HEIGHT)
        .width_full()
        .radius(shape::FULL)
        .transition(TRANSITION)
        .on(ui::Event::Click, event)
}

/// M3 filled button：一屏只有一个主动作。
pub(crate) fn filled_button(label: &str, event: &str) -> ui::Element {
    button(label, event)
        .bg(color::PRIMARY)
        .text_color(color::ON_PRIMARY)
}

/// M3 outlined button：次要动作。
pub(crate) fn outlined_button(label: &str, event: &str) -> ui::Element {
    button(label, event)
        .bg(color::TRANSPARENT)
        .text_color(color::PRIMARY)
        .border(1, color::PRIMARY)
}

/// 主动作不可用时压暗，让用户一眼看出「现在还不能点」。
pub(crate) fn primary(element: ui::Element, disabled: bool) -> ui::Element {
    if disabled {
        element.disabled().bg(color::SURFACE_CONTAINER_HIGHEST).text_color(color::ON_SURFACE_VARIANT).border(0, color::TRANSPARENT)
    } else {
        element
    }
}

/// 行内文本链接。用按钮承载，才能拿到宿主的指针光标与悬停反馈。
/// 左右内边距清零，间距统一交给页脚的间隔点控制。
pub(crate) fn link(label: &str, event: &str) -> ui::Element {
    ui::Element::new(ui::ElementType::Button, Some(label))
        .size(type_scale::LABEL_MEDIUM)
        .height(LINK_HEIGHT)
        .padding_left(0)
        .padding_right(0)
        .bg(color::TRANSPARENT)
        .text_color(color::PRIMARY)
        .radius(shape::FULL)
        .transition(TRANSITION)
        .on(ui::Event::Click, event)
}

/// 居中的一行次要链接。
pub(crate) fn centered(element: ui::Element) -> ui::Element {
    div().flex().justify_center().width_full().child(element)
}

/// 整行可点的按钮。宿主按钮自带居中排版、变体内外边距和固定宽高计算，
/// 直接往里塞一行内容会出现文字居中、右侧图标溢出按钮背景的问题。所以按钮
/// 只负责「可点」：内边距清零，排版全部交给里面占满按钮的一层 Div；文字靠后面
/// 的弹性占位推到左侧，不依赖按钮的 text-align。
fn row_button(event: &str, height: u32, background: &str, radius: u32, content: ui::Element) -> ui::Element {
    ui::Element::new(ui::ElementType::Button, None)
        .flex()
        .align_center()
        .width_full()
        .height(height)
        .padding(0)
        .bg(background)
        .text_color(color::ON_SURFACE)
        .radius(radius)
        .prop("variant", "soft")
        .transition(TRANSITION)
        .on(ui::Event::Click, event)
        .child(content.width_full().height_full().min_width(0))
}

/// 占满剩余空间的空白，把它后面的元素推到行尾。
fn spacer() -> ui::Element {
    div().flex_grow(1.0).min_width(0)
}

/// 整行可点的列表项：图标、标题、说明、右箭头。用来挑应用。
pub(crate) fn choice(svg: &str, title: &str, detail: &str, event: &str, disabled: bool) -> ui::Element {
    let content = div()
        .flex()
        .align_center()
        .gap(space::THREE)
        .padding_left(space::FOUR)
        .padding_right(space::THREE)
        .child(icon_tile(svg, color::PRIMARY_CONTAINER, color::ON_PRIMARY_CONTAINER))
        .child(column(2).align_start().flex_shrink(1.0).child(section(title)).child(label(detail)))
        .child(spacer())
        .child(icon(icons::CHEVRON_RIGHT, 20, color::ON_SURFACE_VARIANT));
    let item = row_button(event, 72, color::SURFACE_CONTAINER, shape::LARGE, content)
        .border(1, color::OUTLINE_VARIANT);
    if disabled { item.disabled().opacity(0.5) } else { item }
}

// ───────────────────────────── 设备 ─────────────────────────────

/// 只有一台手环时不给下拉框：直接展示这台设备。
pub(crate) fn device_row(name: &str, detail: &str, connected: bool) -> ui::Element {
    let dot = if connected { color::SUCCESS } else { color::ON_SURFACE_VARIANT };
    row(space::THREE)
        .padding(space::THREE)
        .bg(color::SURFACE_CONTAINER_HIGHEST)
        .radius(shape::MEDIUM)
        .child(icon(icons::WATCH, 22, color::ON_SURFACE))
        .child(column(2).flex_grow(1.0)
            .child(body(name))
            .child(ui::Element::new(ui::ElementType::P, Some(detail))
                .size(type_scale::LABEL_MEDIUM)
                .text_color(dot)))
}

/// 一段可展开的说明：标题行可点，展开后显示正文。
pub(crate) fn disclosure(svg: &str, title: &str, text: &str, open: bool, event: &str) -> ui::Element {
    let content = div()
        .flex()
        .align_center()
        .gap(space::THREE)
        .padding_left(space::THREE)
        .padding_right(space::THREE)
        .child(icon(svg, 18, color::ON_SURFACE_VARIANT))
        .child(label(title).flex_shrink(1.0).min_width(0))
        .child(spacer())
        .child(icon(if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, 18, color::ON_SURFACE_VARIANT));
    let head = row_button(event, 48, color::SURFACE_CONTAINER, shape::MEDIUM, content)
        .prop("aria-expanded", if open { "true" } else { "false" });
    let block = column(0)
        .width_full()
        .bg(color::SURFACE_CONTAINER)
        .radius(shape::MEDIUM)
        .child(head);
    if open {
        block.child(label(text).padding_left(space::THREE + 18 + space::THREE).padding_right(space::FOUR).padding_bottom(space::THREE))
    } else {
        block
    }
}

// ───────────────────────────── 进度 ─────────────────────────────

/// M3 线性进度条：轨道 + 按 flex-grow 分配比例的指示条。
pub(crate) fn progress(value: u32, failed: bool) -> ui::Element {
    let done = value.min(100) as f32;
    let track = div()
        .flex()
        .width_full()
        .height(PROGRESS_HEIGHT)
        .radius(PROGRESS_HEIGHT / 2)
        .bg(color::SURFACE_CONTAINER_HIGHEST)
        .child(
            div()
                .height_full()
                .radius(PROGRESS_HEIGHT / 2)
                .bg(if failed { color::ERROR } else { color::PRIMARY })
                .flex_grow(done)
                .transition("flex-grow 300ms cubic-bezier(0.2, 0, 0, 1), background-color 200ms"),
        );
    if done >= 100.0 {
        return track;
    }
    track.child(div().height_full().flex_grow(100.0 - done))
}

/// 激活过程的时间线：每段一行，图标标出完成 / 进行中 / 失败 / 未开始。
pub(crate) fn timeline(labels: &[&str], reached: usize, failed: bool) -> ui::Element {
    let mut list = column(space::THREE).width_full();
    for (index, text) in labels.iter().enumerate() {
        let state = StepState::of(index, reached, failed);
        let (svg, tint, ink) = match state {
            StepState::Done => (icons::CIRCLE_CHECK, color::PRIMARY, color::ON_SURFACE_VARIANT),
            StepState::Current => (icons::LOADER, color::PRIMARY, color::ON_SURFACE),
            StepState::Failed => (icons::CIRCLE_ALERT, color::ERROR, color::ERROR),
            StepState::Upcoming => (icons::CIRCLE, color::OUTLINE_VARIANT, color::ON_SURFACE_VARIANT),
        };
        let glyph = icon(svg, 20, tint);
        let glyph = if state == StepState::Current { glyph.animation("spin 1s linear infinite") } else { glyph };
        let caption = ui::Element::new(ui::ElementType::P, Some(text))
            .size(if state == StepState::Current { type_scale::TITLE_MEDIUM } else { type_scale::BODY_MEDIUM })
            .text_color(ink)
            .opacity(if state == StepState::Upcoming { 0.6 } else { 1.0 })
            .transition(TRANSITION);
        list = list.child(row(space::THREE).child(glyph).child(caption));
    }
    list
}

/// 完成页的大图标。
pub(crate) fn hero(svg: &str, tone: Tone) -> ui::Element {
    let (background, tint) = match tone {
        Tone::Error => (color::ERROR_CONTAINER, color::ERROR),
        _ => (color::SUCCESS_CONTAINER, color::SUCCESS),
    };
    div()
        .flex()
        .justify_center()
        .width_full()
        .padding_top(space::FIVE)
        .child(div()
            .flex()
            .align_center()
            .justify_center()
            .width(80)
            .height(80)
            .radius(shape::FULL)
            .bg(background)
            .child(icon(svg, 40, tint)))
}

// ───────────────────────────── 页脚 ─────────────────────────────

/// 页脚：一排链接，间距由间隔点统一控制。
pub(crate) fn footer(links: &[(&str, &str)]) -> ui::Element {
    let mut footer = div()
        .flex()
        .justify_center()
        .align_center()
        .width_full()
        .padding_bottom(space::TWO);
    for (index, (label, event)) in links.iter().enumerate() {
        if index > 0 {
            footer = footer.child(link_separator());
        }
        footer = footer.child(link(label, event).text_color(color::ON_SURFACE_VARIANT));
    }
    footer
}

/// 页脚链接之间的间隔点，纯展示、不可点。
fn link_separator() -> ui::Element {
    ui::Element::new(ui::ElementType::Span, Some("·"))
        .size(type_scale::LABEL_MEDIUM)
        .text_color(color::ON_SURFACE_VARIANT)
        .padding_left(space::TWO)
        .padding_right(space::TWO)
}

#[cfg(test)]
mod tests {
    use super::StepState;

    #[test]
    fn step_state_marks_the_reached_step_as_failed_only_on_retry() {
        assert!(StepState::of(0, 1, false) == StepState::Done);
        assert!(StepState::of(1, 1, false) == StepState::Current);
        assert!(StepState::of(1, 1, true) == StepState::Failed);
        assert!(StepState::of(2, 1, true) == StepState::Upcoming);
    }
}
