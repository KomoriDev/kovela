wit_bindgen::generate!({
    path: "wit",
    world: "kovela",
    generate_all,
});

use astrobox::psys_host_v4::{
    clipboard, device, dialog, interconnect, register, thirdpartyapp, timer, ui,
};
use exports::astrobox::psys_plugin_v4::{
    event::{self, EventType},
    lifecycle,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cell::RefCell, time::{Duration, Instant}};
use uuid::Uuid;

mod theme;
mod icons;
mod offline;
mod identity;
mod net;
mod rank;

/// 取许可证走哪条路：订单号查询得到的 handoff 凭证，或 AstroBox 账号里绑定的
/// 爱发电账号。两条路只在「签发」那一次请求上分叉，写入设备与回执完全一样。
#[derive(Clone)]
enum Route {
    Order { handoff_token: String },
    Account { afdian_user_id: String },
}

#[derive(Clone)]
struct Handoff {
    server_origin: String,
    route: Route,
    product_id: String,
    product_name: String,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Issued {
    license_id: String,
    license_token: String,
    receipt_token: Option<String>,
    product_id: String,
    device_id: String,
}
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Hello,
    AwaitingLicense,
    Issuing,
    Installing,
    Reporting,
    Retry,
    Complete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ServiceStatus {
    #[default]
    Checking,
    Healthy,
    Unstable,
    Unavailable,
}

enum ServiceError {
    Network(net::NetError),
    Server(String),
}

#[derive(Clone)]
struct Pending {
    id: String,
    addr: String,
    offline: bool,
    device_id: Option<String>,
    device_model: Option<String>,
    issued: Option<Issued>,
    ack: Option<bool>,
    reported: bool,
    phase: Phase,
    hello_tries: u32,
    install_retries: u32,
}
#[derive(Clone)]
struct Offer {
    product_id: String,
    product_name: String,
    route: Route,
    bound_device_id: Option<String>,
}

#[derive(Clone)]
struct OfflineState {
    product_id: String,
    license_input: String,
    importing: bool,
}
impl Default for OfflineState {
    fn default() -> Self {
        Self {
            product_id: offline::PRODUCTS[0].0.into(),
            license_input: String::new(),
            importing: false,
        }
    }
}
#[derive(Default)]
struct State {
    root: Option<String>,
    order_no: String,
    offers: Vec<Offer>,
    verifying: bool,
    handoff: Option<Handoff>,
    offline: Option<OfflineState>,
    devices: Vec<(String, String)>,
    selected: Option<usize>,
    pending: Option<Pending>,
    message: String,
    /// 横幅语气：错误、进行中、成功或普通提示。
    tone: theme::Tone,
    /// iOS 蓝牙冲突说明默认收起，用户点开后保持展开。
    ios_hint_open: bool,
    /// 正在进行的查询是不是账号查询（决定哪个按钮显示「查询中」）。
    account_lookup: bool,
    device_note: String,
    scan_gen: u32,
    scan_tries: u32,
    scanning: bool,
    // 点击「激活」后、定时事件真正开跑之前的窗口：这期间必须算忙，
    // 否则两次快点击会起两条握手与两条 tick 链，互相把重试次数耗掉。
    activation_queued: bool,
    /// 账号查询代次：超时或重试后，迟到的旧结果直接丢弃。
    account_gen: u32,
    /// 宿主安装标识读一次就够（它属于同一份安装），避免每次重试都再要一次权限。
    host_id: Option<String>,
    service_status: ServiceStatus,
    notices: Vec<Notice>,
    service_reason: String,
    service_check_started: bool,
    /// 后台服务检查是否在跑：同一时刻只跑一个。
    service_probe_running: bool,
    /// 探测期间若已有业务请求更新状态，丢弃迟到的探测结论。
    service_revision: u32,
    service_reason_visible: bool,
    status_clicks: u8,
    last_status_click: Option<Instant>,
    /// 重发轮次里被吞掉的宿主错误原文（补注册 / 重发失败不立即报错，
    /// 但等到超时收场时要带上，否则用户只看到「超时」猜不出原因）。
    host_error: Option<String>,
}

thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }
struct Kovela;

/// 官方群（QQ）加群链接，页脚的「官群」用它打开系统浏览器。
const COMMUNITY_URL: &str = "https://qm.qq.com/q/JQRdtQcPIc";
/// 爱发电店铺页，页脚的「爱发电」用它打开系统浏览器。
const PURCHASE_URL: &str = "https://afdian.com/a/komoridev";
/// 页脚链接的点击事件 id。
const COMMUNITY_EVENT: &str = "community";
const PURCHASE_EVENT: &str = "purchase";
const WEBSITE_EVENT: &str = "website";

const SERVICE_STATUS_EVENT: &str = "service-status";
/// 展开 / 收起 iOS 连接说明。和流程无关，锁定时也能点。
const IOS_HINT_EVENT: &str = "ios-hint";
const IOS_HINT_TEXT: &str = "小米运动健康会和 AstroBox 抢占手环的蓝牙连接。请打开 iPhone「设置」，找到「小米运动健康」，关闭其中的「蓝牙」权限，然后在后台划掉小米运动健康，再回到 AstroBox 连接手环。";
const SERVICE_CHECK_PAYLOAD: &str = "service-check";
const SERVICE_CHECK_DELAY_MS: u64 = 60_000;
/// 查询订单与激活的延迟启动载荷。宿主只在导出返回后才绘制界面，点击处理器
/// 里就地做网络或主机调用（查询订单、打开手环应用）会让界面停在点击前的
/// 画面一到数秒，用户以为卡住了。先渲染进行中的状态，动作交给定时事件。
const LOOKUP_PAYLOAD: &str = "lookup";
const ACTIVATE_PAYLOAD: &str = "activate";
/// 按账号查询的延迟启动载荷：读取宿主账号资料要弹授权、单项最多等 10 秒。
const ACCOUNT_PAYLOAD: &str = "account";
/// 账号查询的总等待上限。它必须在同一个异步任务内竞速，不能另排一个 timer
/// 事件——宿主账号接口卡住时，后续事件也可能暂时进不来。
const ACCOUNT_TIMEOUT: Duration = Duration::from_secs(20);
/// 签发前读宿主安装标识的等待上限：它只用于限流，等不到就不带，别拖住激活。
const HOST_ID_TIMEOUT: Duration = Duration::from_secs(3);

async fn host_register_recv(addr: &str, package: &str) -> Result<(), String> {
    register::register_interconnect_recv(addr.to_string(), package.to_string()).await
}
async fn host_send(addr: &str, package: &str, data: &str) -> Result<(), String> {
    interconnect::send_qaic_message(addr.to_string(), package.to_string(), data.to_string()).await
}
/// 宿主错误原文附在提示后面的最大字数：卡片放得下，截图反馈也够定位。
const HOST_ERROR_LIMIT: usize = 80;

/// v4 宿主接口返回 `result<_, string>`：把原文压成一行、截断后附在面向
/// 用户的提示后面。原文为空时只给提示本身。
fn with_detail(message: &str, detail: Option<&str>) -> String {
    let detail = detail.unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if detail.is_empty() {
        return message.to_string();
    }
    let mut short: String = detail.chars().take(HOST_ERROR_LIMIT).collect();
    if detail.chars().count() > HOST_ERROR_LIMIT {
        short.push('…');
    }
    format!("{message}（详情：{short}）")
}
/// 记下本轮被吞掉的宿主错误：多个结果里取第一个失败，全部成功则清空。
fn remember_host_error(results: &[&Result<(), String>]) {
    let error = results.iter().find_map(|result| result.as_ref().err().cloned());
    STATE.with(|state| state.borrow_mut().host_error = error);
}
fn host_error() -> Option<String> {
    STATE.with(|state| state.borrow().host_error.clone())
}

async fn host_timeout(delay_ms: u64, payload: &str) {
    let _ = timer::set_timeout(delay_ms, payload);
}

// 快应用必须先在前台运行并建立 interconnect 通道，插件才能收发消息。
// 设备端应用列表读不到时继续尝试发送，避免宿主版本差异导致整条链路不可用。
async fn open_app(addr: &str, package: &str) -> Result<(), String> {
    let Ok(apps) = thirdpartyapp::get_thirdparty_app_list(addr.to_string()).await else {
        return Ok(());
    };
    let Some(app) = apps.into_iter().find(|app| app.package_name == package) else {
        return Err("手环上未安装该应用，请先在 AstroBox 中安装".into());
    };
    for page in ["pages/activation", "/pages/activation", "pages/index"] {
        if thirdpartyapp::launch_qa(addr.to_string(), app.clone(), page.to_string())
            .await
            .is_ok()
        {
            return Ok(());
        }
    }
    Ok(())
}

fn is_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn usable_label(value: &str) -> Option<&str> {
    let text = value.trim();
    let count = text.chars().count();
    if (1..=80).contains(&count) && !text.chars().any(char::is_control) {
        Some(text)
    } else {
        None
    }
}
fn server_origin() -> &'static str {
    match option_env!("KOVELA_ORIGIN") {
        Some(origin) if !origin.is_empty() => origin,
        _ => "https://kovela.komoridevs.icu",
    }
}
fn valid_product_id(value: &str) -> bool {
    value.len() <= 128
        && value.contains('.')
        && value.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        })
}
fn normalize_order(input: &str) -> Result<String, String> {
    let order: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if (16..=32).contains(&order.len()) && order.bytes().all(|c| c.is_ascii_digit()) {
        Ok(order)
    } else {
        Err("请输入 16～32 位爱发电订单号".into())
    }
}
fn event_text(payload: &str) -> String {
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        return payload.to_string();
    };
    let field = value
        .get("value")
        .or_else(|| value.get("text"))
        .or_else(|| value.get("data"));
    if let Some(text) = field.and_then(Value::as_str) {
        return text.to_string();
    }
    if let Some(number) = field.and_then(Value::as_u64) {
        return number.to_string();
    }
    if let Some(number) = field.and_then(Value::as_f64) {
        if number.is_finite() && number >= 0.0 {
            return format!("{number:.0}");
        }
    }
    value.as_str().unwrap_or(payload).to_string()
}
fn remember_order(payload: &str) {
    if payload.is_empty() || payload.len() > 4096 {
        return;
    }
    let text = event_text(payload);
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    let stored = if (16..=32).contains(&digits.len()) {
        digits
    } else {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 64 {
            return;
        }
        trimmed.to_string()
    };
    STATE.with(|state| state.borrow_mut().order_no = stored);
}
fn timer_body(payload: &str) -> String {
    serde_json::from_str::<Value>(payload)
        .ok()
        .and_then(|value| {
            value
                .get("payload")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| payload.to_string())
}
// 设备端快应用可能还在启动，hello 每条 tick 重发一次，约 20 秒后放弃。
fn hello_tick(id: &str) -> Option<Option<(String, String)>> {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        let (phase, pending_id, tries) = match s.pending.as_ref() {
            Some(p) => (p.phase, p.id.clone(), p.hello_tries),
            None => return None,
        };
        if phase != Phase::Hello || pending_id != id {
            return None;
        }
        if tries >= 10 {
            return Some(None);
        }
        if let Some(p) = s.pending.as_mut() {
            p.hello_tries += 1;
        }
        let package = target(&s)?.0;
        let addr = s.pending.as_ref()?.addr.clone();
        Some(Some((addr, package)))
    })
}
fn locked() -> bool {
    busy() || STATE.with(|state| state.borrow().verifying)
}

fn target(s: &State) -> Option<(String, String)> {
    if let Some(local) = &s.offline {
        return Some((local.product_id.clone(), offline::product_name(&local.product_id)?.into()));
    }
    s.handoff.as_ref().map(|item| (item.product_id.clone(), item.product_name.clone()))
}

fn enter_offline() {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        let product_id = s.handoff.as_ref().map(|item| item.product_id.as_str())
            .filter(|id| offline::product_name(id).is_some())
            .unwrap_or(offline::PRODUCTS[0].0).to_string();
        let mut license_input = String::new();
        if let Some(p) = s.pending.as_mut().filter(|p| p.device_id.is_some()) {
            p.offline = true;
            if let Some(issued) = p.issued.as_mut() {
                license_input = issued.license_token.clone();
                issued.receipt_token = None;
            }
            p.phase = if p.ack == Some(true) { Phase::Complete } else { Phase::AwaitingLicense };
            p.reported = p.ack == Some(true);
        } else {
            s.pending = None;
        }
        s.verifying = false;
        s.activation_queued = false;
        let importing = !license_input.trim().is_empty();
        s.offline = Some(OfflineState { product_id, license_input, importing });
        s.status_clicks = 0;
        s.last_status_click = None;
        s.service_reason_visible = false;
        s.message = if s.pending.as_ref().is_some_and(|p| p.phase == Phase::Complete) {
            "激活成功，许可证已保存在手环".into()
        } else { String::new() };
        s.tone = theme::Tone::Success;
    });
    render();
}

fn return_online() {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.offline = None;
        s.pending = None;
        s.handoff = None;
        s.offers.clear();
        s.message.clear();
        s.service_reason_visible = s.service_status == ServiceStatus::Unavailable;
    });
    render();
}

fn offline_request() -> Result<String, String> {
    STATE.with(|state| {
        let s = state.borrow();
        let local = s.offline.as_ref().ok_or("请切换到离线激活")?;
        let pending = s.pending.as_ref().ok_or("请先获取设备码")?;
        let device_id = pending.device_id.as_deref().ok_or("请先获取设备码")?;
        if s.order_no.is_empty() { return Ok(device_id.to_owned()); }
        offline::request(&s.order_no, &local.product_id, device_id, pending.device_model.as_deref())
    })
}

async fn copy_offline_request() {
    let text = match offline_request() {
        Ok(text) => text,
        Err(error) => { show(error); return; }
    };
    let device_only = !text.starts_with('{');
    match clipboard::write_text(text).await {
        Ok(()) if device_only => notify("设备码已复制，请到官网兑换授权", theme::Tone::Success),
        Ok(()) => notify("申请已复制，粘贴到爱发电私信发给创作者即可", theme::Tone::Success),
        Err(error) => show(error),
    }
}

fn remember_license(payload: &str) {
    if payload.len() > 16_384 { return; }
    let text = event_text(payload);
    if text.len() > 8192 { show("许可证内容过长"); return; }
    STATE.with(|state| {
        if let Some(local) = state.borrow_mut().offline.as_mut() {
            local.license_input = text;
        }
    });
}

async fn paste_offline_license() {
    let result = clipboard::read_text().await;
    match result {
        Ok(text) => { remember_license(&serde_json::to_string(&text).unwrap()); render(); }
        Err(error) => show(error),
    }
}

async fn load_offline_license() {
    let config = dialog::PickConfig { read: true, copy_to: None };
    let filter = dialog::FilterConfig { multiple: false, extensions: vec!["json".into(), "txt".into()], default_directory: String::new(), default_file_name: String::new() };
    accept_license_file(dialog::pick_file(config, filter).await);
}

fn accept_license_file(result: Result<dialog::PickResult, String>) {
    match result {
        Ok(file) if file.data.is_empty() => {},
        Ok(file) if file.data.len() > 8192 => show("许可证文件过长"),
        Ok(file) => match String::from_utf8(file.data) {
            Ok(text) => { remember_license(&serde_json::to_string(&text).unwrap()); render(); }
            Err(_) => show("许可证文件不是 UTF-8 文本"),
        },
        Err(error) => show(error),
    }
}

async fn import_offline_license() {
    let result: Result<Option<Pending>, String> = STATE.with(|state| {
        let mut s = state.borrow_mut();
        let local = s.offline.as_ref().ok_or("请切换到离线激活")?;
        let license = offline::parse_license(&local.license_input)?;
        if license.product_id != local.product_id { return Err("许可证不属于所选应用".into()); }
        if let Some(p) = s.pending.as_mut() {
            if p.device_id.as_deref().is_some_and(|id| id != license.device_id) { return Err("许可证不属于当前手环".into()); }
            if p.device_id.is_some() {
                p.issued = Some(Issued { license_id: license.license_id, license_token: license.license_token, receipt_token: None, product_id: license.product_id, device_id: license.device_id });
                p.ack = None;
                p.reported = false;
                p.install_retries = 0;
                return Ok(Some(p.clone()));
            }
        }
        Ok(None)
    });
    match result {
        Ok(Some(pending)) => send_install(pending).await,
        Ok(None) => start_activation().await,
        Err(error) => show(error),
    }
}

/// 宿主把只能在历史记录里找到的设备标成「· 历史」：展示时拆成名称与状态。
fn device_label(addr: &str, name: &str) -> (String, bool) {
    let label = if name.trim().is_empty() { addr } else { name };
    match label.strip_suffix(" · 历史") {
        Some(base) => (base.to_string(), false),
        None => (label.to_string(), true),
    }
}

/// 手环卡片：一台直接展示，多台给下拉框，一台都没有就告诉用户怎么办。
fn device_card(
    devices: &[(String, String)],
    selected: Option<usize>,
    note: &str,
    scanning: bool,
    disabled: bool,
) -> ui::Element {
    let refresh = theme::icon_button(icons::REFRESH, "刷新设备", "refresh", disabled || scanning);
    let card = theme::card().child(theme::card_header(icons::WATCH, "写入到这台手环", Some(refresh)));
    match devices {
        [] if scanning => card.child(theme::banner("正在读取设备列表…", theme::Tone::Progress, None)),
        [] => card
            .child(theme::banner(
                if note.is_empty() { "还没有读取到手环" } else { note },
                theme::Tone::Info,
                None,
            ))
            .child(theme::label("在 AstroBox 首页连接手环，然后点右上角的刷新。")),
        [(addr, name)] => {
            let (label, connected) = device_label(addr, name);
            let detail = if scanning {
                "正在刷新…"
            } else if connected {
                "已连接"
            } else {
                "历史设备 · 当前未连接，激活前请先连接"
            };
            card.child(theme::device_row(&label, detail, connected && !scanning))
        }
        _ => {
            let mut selector = theme::select("选择手环", "device-select")
                .prop("value", &selected.map(|index| index.to_string()).unwrap_or_default());
            for (index, (addr, name)) in devices.iter().enumerate() {
                let (label, connected) = device_label(addr, name);
                let label = if connected { label } else { format!("{label}（未连接）") };
                selector = selector.child(ui::Element::new(ui::ElementType::Option, Some(&label))
                    .prop("value", &index.to_string()));
            }
            card.child(gate(selector, disabled))
                .child(theme::label(if scanning { "正在刷新…" } else { note }))
        }
    }
}

/// iOS 上小米运动健康会和 AstroBox 抢手环的蓝牙连接，连不上时多半是它占着。
/// 文案与合成大西瓜自定义工具、口袋台球的 AstroBox 应用介绍一致；默认收起，
/// 只占一行，需要时再点开。
fn ios_hint(open: bool) -> ui::Element {
    theme::disclosure(icons::SMARTPHONE, "用 iPhone？连不上手环先看这里", IOS_HINT_TEXT, open, IOS_HINT_EVENT)
}

/// 横幅：没有消息就不画。「进行中」只在确实有动作在跑时才转圈。
fn message_banner(message: &str, tone: theme::Tone, working: bool) -> Option<ui::Element> {
    if message.is_empty() {
        return None;
    }
    Some(theme::banner(message, banner_tone(tone, working), None))
}
fn banner_tone(tone: theme::Tone, working: bool) -> theme::Tone {
    if tone == theme::Tone::Progress && !working { theme::Tone::Info } else { tone }
}

/// 完成页：大对勾、标题、说明和一个收尾按钮。
fn success_screen(page: ui::Element, title: &str, detail: &str, message: &str, event: &str) -> ui::Element {
    let mut hero = ui::Element::new(ui::ElementType::Div, None)
        .flex()
        .flex_direction(ui::FlexDirection::Column)
        .align_center()
        .gap(theme::space::TWO)
        .width_full()
        .child(theme::hero(icons::CHECK, theme::Tone::Success))
        .child(theme::headline(title))
        .child(theme::supporting(detail));
    if !message.is_empty() {
        hero = hero.child(theme::label(message));
    }
    page.child(hero).child(theme::filled_button("完成", event))
}

fn render_offline(root: &str) {
    let page = STATE.with(|state| {
        let s = state.borrow();
        let Some(local) = s.offline.as_ref() else { return theme::page(); };
        let active = busy();
        let phase = s.pending.as_ref().map(|p| p.phase);
        let complete = phase == Some(Phase::Complete);
        let importing = local.importing;
        let ready = s.pending.as_ref().and_then(|p| p.device_id.as_ref());
        let current = if complete { 3 } else if importing { 2 } else { 1 };
        let product_name = offline::product_name(&local.product_id).unwrap_or(&local.product_id);
        let mut page = theme::page()
            .child(theme::app_bar(
                Some(("返回在线激活", "return-online", active)),
                "离线激活",
                vec![theme::more_menu(&[("返回在线激活", "return-online"), ("重新开始", "cancel")], active)],
            ))
            .child(theme::stepper(&["生成申请", "导入许可证"], current));
        if complete {
            return success_screen(page, "离线激活完成", &format!("{product_name} 的许可证已保存在手环"), "", "return-online");
        }
        let mut products = theme::select("应用", "offline-product")
            .prop("value", &local.product_id);
        for (id, name) in offline::PRODUCTS {
            products = products.child(ui::Element::new(ui::ElementType::Option, Some(name)).prop("value", id));
        }
        let products = gate(products, active);
        let device_name = s.pending.as_ref()
            .and_then(|p| s.devices.iter().find(|(addr, _)| *addr == p.addr))
            .map(|(addr, name)| device_label(addr, name).0);
        let banner = message_banner(&s.message, s.tone, active);

        if importing {
            page = page.child(theme::intro(
                "导入许可证",
                "选择创作者发来的 license.json，或直接粘贴许可证内容、KV1 授权串。",
            ));
            if let Some(banner) = banner { page = page.child(banner); }
            let tools = theme::cluster(0)
                .child(theme::icon_button(icons::PASTE, "粘贴许可证", "offline-paste", active))
                .child(theme::icon_button(icons::FILE, "选择许可证文件", "offline-file", active));
            page = page.child(theme::card()
                .child(theme::card_header(icons::KEY, "许可证", Some(tools)))
                .child(gate(theme::field("粘贴 KV1 授权串或许可证 JSON", "license-input")
                    .on(ui::Event::Blur, "license-input").height(128)
                    .prop("default-value", &local.license_input), active))
                .child(theme::labeled("许可证对应的应用", products, None)));
            page = if ready.is_some() {
                // 设备码已经读到：许可证只能写回这台手环，不再给切换设备的入口。
                page.child(theme::card()
                    .child(theme::card_header(icons::WATCH, "写入到这台手环", None))
                    .child(theme::device_row(device_name.as_deref().unwrap_or("当前手环"), "已读取设备码", true)))
            } else {
                page.child(device_card(&s.devices, s.selected, &s.device_note, s.scanning, active))
            };
            let label = if phase == Some(Phase::Hello) { "正在连接手环…" } else if active { "正在写入…" } else { "导入并激活" };
            page = page
                .child(theme::primary(theme::filled_button(label, "offline-import"),
                    active || (ready.is_none() && s.selected.is_none())))
                .child(theme::centered(gate(theme::link("还没有许可证？返回申请", "offline-request"), active)))
                .child(ios_hint(s.ios_hint_open));
            return page;
        }

        if ready.is_some() {
            if s.order_no.is_empty() {
                if let Some(banner) = banner { page = page.child(banner); }
                return page.child(theme::intro("兑换授权", "复制设备码，在官网输入兑换码和设备码，兑换后返回这里导入授权串。"))
                    .child(theme::card().child(theme::label(product_name))
                        .child(theme::field("设备码", "request-text").height(96)
                            .prop("default-value", ready.unwrap()).prop("read-only", "true")))
                    .child(theme::primary(theme::filled_button("复制设备码", "offline-copy"), active))
                    .child(theme::centered(gate(theme::link("打开官网兑换页", "offline-redeem"), active)))
                    .child(theme::primary(theme::outlined_button("已兑换，去导入", "offline-next"), active));
            }
            page = page.child(theme::intro(
                "把申请发给创作者",
                "复制下面的申请，通过爱发电私信发给创作者。核对订单后，你会收到一份许可证。",
            ));
            if let Some(banner) = banner { page = page.child(banner); }
            match offline_request() {
                Ok(request) => {
                    let summary = match device_name {
                        Some(name) => format!("{product_name} · {name}"),
                        None => product_name.to_string(),
                    };
                    page = page
                        .child(theme::card()
                            .child(theme::card_header(icons::SEND, "激活申请",
                                Some(theme::icon_button(icons::COPY, "复制申请", "offline-copy", active))))
                            .child(theme::label(&summary))
                            .child(theme::field("激活申请", "request-text").height(120)
                                .prop("default-value", &request).prop("read-only", "true")))
                        .child(theme::primary(theme::filled_button("复制申请", "offline-copy"), active))
                        .child(theme::primary(theme::outlined_button("我已收到许可证，去导入", "offline-next"), active));
                }
                Err(error) => page = page.child(theme::banner(&error, theme::Tone::Error, None)),
            }
            return page;
        }

        page = page.child(theme::intro(
            "生成离线申请",
            "购买后联系创作者签发请填写订单号；持有兑换码时请留空，读取设备码后到官网兑换。",
        ));
        if let Some(banner) = banner { page = page.child(banner); }
        page = page
            .child(theme::card()
                .child(theme::card_header(icons::HASH, "购买信息", None))
                .child(theme::labeled("爱发电订单号（兑换码用户留空）", gate(theme::field("16～32 位数字", "order-input")
                    .on(ui::Event::Blur, "order-input").prop("default-value", &s.order_no), active), None))
                .child(theme::labeled("应用", products, None)))
            .child(device_card(&s.devices, s.selected, &s.device_note, s.scanning, active))
            .child(theme::primary(
                theme::filled_button(if active { "正在读取设备码…" } else { "读取设备码并生成申请" }, "offline-device"),
                active || s.selected.is_none(),
            ))
            .child(theme::centered(gate(theme::link("已经有许可证？直接导入", "offline-next"), active)))
            .child(ios_hint(s.ios_hint_open));
        page
    });
    ui::render(root, theme::shell().child(page).child(theme::footer(&[("爱发电", PURCHASE_EVENT), ("官方群", COMMUNITY_EVENT)])));
}

fn activation_model<'a>(reported: Option<&'a str>, addr: &str, devices: &[(String, String)]) -> Option<&'a str> {
    if let Some(name) = reported.and_then(usable_label).filter(|s| !rank::model::placeholder(s)) {
        return Some(name);
    }
    // 激活有明确的目标地址，只用该设备的名称匹配标准型号，不上报原始连接名。
    let (_, name) = devices.iter().find(|(item, _)| item == addr)?;
    rank::model::connected_model(name.strip_suffix(" · 历史").unwrap_or(name))
}

fn parse_offers(value: &Value) -> Result<Vec<Offer>, String> {
    let Some(items) = value.get("items").and_then(Value::as_array) else {
        return Err("查询结果异常，请重试".into());
    };
    if items.is_empty() || items.len() > 8 {
        return Err("查询结果异常，请重试".into());
    }
    let mut offers: Vec<Offer> = Vec::new();
    for item in items {
        let product_id = item.get("productId").and_then(Value::as_str).unwrap_or("");
        let product_name = item.get("productName").and_then(Value::as_str).unwrap_or("");
        let token = item.get("handoffToken").and_then(Value::as_str).unwrap_or("");
        let name = usable_label(product_name);
        if !valid_product_id(product_id) || name.is_none() || !is_hex(token) {
            return Err("查询结果不匹配，请重试".into());
        }
        if offers.iter().any(|offer| offer.product_id == product_id) {
            return Err("查询结果不匹配，请重试".into());
        }
        offers.push(Offer {
            product_id: product_id.to_string(),
            product_name: name.unwrap().to_owned(),
            route: Route::Order { handoff_token: token.to_string() },
            bound_device_id: item
                .get("boundDeviceId")
                .and_then(Value::as_str)
                .filter(|id| is_hex(id))
                .map(str::to_string),
        });
    }
    Ok(offers)
}

/// 账号维度查到的可激活商品：与订单查询结果同构，凭证换成已确认的爱发电账号。
/// 回执里的账号 ID 必须与请求一致，否则拿到的可能是别人的权益。
fn parse_account_products(value: &Value, afdian_user_id: &str) -> Result<Vec<Offer>, String> {
    if value.get("afdianUserId").and_then(Value::as_str) != Some(afdian_user_id) {
        return Err("账号查询结果不匹配，请重试".into());
    }
    let Some(items) = value.get("items").and_then(Value::as_array) else {
        return Err("账号查询结果异常，请重试".into());
    };
    if items.is_empty() || items.len() > 8 {
        return Err("该爱发电账号没有可激活的应用，请核对购买记录或改用订单号激活".into());
    }
    let mut offers: Vec<Offer> = Vec::new();
    for item in items {
        let product_id = item.get("productId").and_then(Value::as_str).unwrap_or("");
        let product_name = item.get("productName").and_then(Value::as_str).unwrap_or("");
        let name = usable_label(product_name);
        if !valid_product_id(product_id) || name.is_none() {
            return Err("账号查询结果不匹配，请重试".into());
        }
        if offers.iter().any(|offer| offer.product_id == product_id) {
            continue;
        }
        offers.push(Offer {
            product_id: product_id.to_string(),
            product_name: name.unwrap().to_owned(),
            route: Route::Account { afdian_user_id: afdian_user_id.to_string() },
            bound_device_id: item
                .get("boundDeviceId")
                .and_then(Value::as_str)
                .filter(|id| is_hex(id))
                .map(str::to_string),
        });
    }
    if offers.is_empty() {
        return Err("该爱发电账号没有可激活的应用，请核对购买记录或改用订单号激活".into());
    }
    Ok(offers)
}

fn busy() -> bool {
    STATE.with(|state| {
        let s = state.borrow();
        s.activation_queued
            || s.pending.as_ref().is_some_and(|p| !matches!(p.phase, Phase::AwaitingLicense | Phase::Retry | Phase::Complete))
    })
}
fn fail(message: impl Into<String>) {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.message = message.into();
        s.tone = theme::Tone::Error;
        if let Some(p) = s.pending.as_mut() {
            p.phase = Phase::Retry;
        }
    });
    render();
}
fn set_phase(id: &str, phase: Phase, message: &str) -> bool {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        if let Some(p) = s.pending.as_mut() {
            if p.id == id {
                p.phase = phase;
                s.message = message.into();
                s.tone = theme::Tone::Progress;
                return true;
            }
        }
        false
    })
}
fn gate(element: ui::Element, locked: bool) -> ui::Element {
    if locked { element.disabled() } else { element }
}

/// 绑定回执里的设备标识前缀，用来在卡片上区分设备。
/// 手环标识理应是十六进制串，但服务端给多短就显示多短，不在切片上 panic。
fn short_device_id(id: &str) -> String {
    id.chars().take(12).collect()
}

/// 绑定状态文案：查询结果里带设备标识就是已绑定。
fn binding_text(bound_device_id: Option<&str>) -> String {
    match bound_device_id {
        Some(id) => format!("已绑定 {}", short_device_id(id)),
        None => "尚未绑定".to_string(),
    }
}

/// 所选商品的绑定状态：订单查询结果里就有，不用再问服务端。
fn binding_note(offers: &[Offer], product_id: &str) -> String {
    binding_text(
        offers
            .iter()
            .find(|offer| offer.product_id == product_id)
            .and_then(|offer| offer.bound_device_id.as_deref()),
    )
}

/// 激活过程的四段动作，和 `Phase` 一一对应。
const ACTIVATION_STEPS: [&str; 4] = ["连接手环", "签发许可证", "写入手环", "同步激活结果"];

/// 激活已经走到第几段（0 起算，等于段数表示全部走完）。
fn activation_step(pending: Option<&Pending>) -> usize {
    match pending.map(|item| item.phase) {
        Some(Phase::Hello) => 0,
        Some(Phase::AwaitingLicense | Phase::Issuing) => 1,
        Some(Phase::Installing) => 2,
        Some(Phase::Reporting) => 3,
        // 重试只是回到最近失败的那一段，不能把没走过的段落标成已完成。
        Some(Phase::Retry) => {
            if pending.is_some_and(|item| item.ack.is_some() && !item.reported) {
                3 // 回执还没上报，重试会再上报一次
            } else if pending.is_some_and(|item| item.issued.is_some()) {
                2 // 许可证已拿到，重试是重发写入
            } else {
                0 // 还没连上设备，重试要从头握手
            }
        }
        Some(Phase::Complete) | None => ACTIVATION_STEPS.len(),
    }
}

/// 在线激活只有三屏：选验证方式 →（多个应用时挑一个）→ 写入手环。
/// 每屏只有一个主按钮；返回、离线激活、重新开始都在顶栏。
fn render() {
    if rank::visible() { return; }
    let Some(root) = STATE.with(|state| state.borrow().root.clone()) else { return };
    if STATE.with(|state| state.borrow().offline.is_some()) {
        render_offline(&root);
        return;
    }
    let working = busy() || STATE.with(|state| state.borrow().verifying);
    let page = STATE.with(|state| {
        let s = state.borrow();
        let phase = s.pending.as_ref().map(|item| item.phase);
        let complete = phase == Some(Phase::Complete);
        let failed = phase == Some(Phase::Retry);
        let active = phase.is_some_and(|phase| !matches!(phase, Phase::AwaitingLicense | Phase::Retry | Phase::Complete));
        let ui_locked = working;
        let choosing = s.offers.is_empty() && s.handoff.is_none() && s.pending.is_none();
        let back = if choosing || complete { None } else { Some(("返回", "cancel", ui_locked)) };
        let menu = theme::more_menu(&[("离线激活", "offline-activate"), ("重新开始", "cancel")], ui_locked);
        let mut page = theme::page()
            .child(theme::app_bar(back, "Kovela", vec![theme::service_badge(s.service_status), menu]))
            .child(theme::navigation(false, ui_locked));
        if !choosing && !complete {
            page = page.child(theme::stepper(&["验证购买", "写入手环"], 2));
        }
        if s.service_reason_visible {
            page = page.child(theme::service_reason(
                s.service_status, &s.service_reason, ui_locked, s.service_probe_running,
            ));
        }
        for notice in &s.notices {
            if notice.product.is_empty() || s.handoff.as_ref().is_some_and(|h| h.product_id == notice.product)
                || s.offers.iter().any(|offer| offer.product_id == notice.product) {
                let body = format!("{} · {}\n{}", notice.category, notice.title, notice.content.replace("**", ""));
                page = page.child(theme::banner(&body, theme::Tone::Info, None));
            }
        }
        let banner = message_banner(&s.message, s.tone, working);

        // 首页优先展示账号激活，订单号作为备用入口。
        if choosing {
            if let Some(banner) = banner { page = page.child(banner); }
            let account_busy = s.verifying && s.account_lookup;
            let order_busy = s.verifying && !s.account_lookup;
            return page
                .child(theme::featured_card()
                    .child(theme::card_header(icons::USER, "AstroBox 账号", Some(theme::accent_chip("推荐"))))
                    .child(theme::supporting("通过已绑定的爱发电账号查找已购应用。"))
                    .child(theme::primary(
                        theme::filled_button(if account_busy { "正在读取账号…" } else { "一键激活" }, "account"),
                        ui_locked,
                    )))
                .child(theme::card()
                    .child(theme::card_header(icons::HASH, "爱发电订单号", None))
                    .child(gate(theme::field("输入或粘贴 16～32 位订单号", "order-input").prop("default-value", &s.order_no), ui_locked))
                    .child(theme::primary(
                        theme::outlined_button(if order_busy { "查询中…" } else { "查询订单" }, "verify"),
                        ui_locked,
                    )));
        }

        // 订单或账号里有多个应用：整行可点，点哪个激活哪个。
        let Some(handoff) = s.handoff.as_ref() else {
            let by_order = s.offers.first().is_some_and(|offer| matches!(offer.route, Route::Order { .. }));
            let source = if by_order {
                format!("订单 {} 里有 {} 个应用，选择这次要激活的那个。", s.order_no, s.offers.len())
            } else {
                format!("这个账号买过 {} 个应用，选择这次要激活的那个。", s.offers.len())
            };
            page = page.child(theme::intro("选择要激活的应用", &source));
            if let Some(banner) = banner { page = page.child(banner); }
            for (index, offer) in s.offers.iter().enumerate() {
                page = page.child(theme::choice(
                    icons::KEY,
                    &offer.product_name,
                    &binding_text(offer.bound_device_id.as_deref()),
                    &format!("offer:{index}"),
                    ui_locked,
                ));
            }
            return page;
        };

        if complete {
            return success_screen(
                page,
                "激活完成",
                &format!("{} 已经可以在手环上使用了", handoff.product_name),
                &s.message,
                "cancel",
            );
        }

        // 写入手环：先选设备，点激活后同一张卡片换成进度时间线。
        let supporting = if failed {
            "这次没有完成。点重试会从失败的那一步继续，已完成的步骤不会重复。"
        } else if s.pending.is_some() {
            "请保持手环亮屏、应用打开，不要离开这个页面。"
        } else {
            "确认要写入的手环，然后点激活。手环上会自动打开对应的应用。"
        };
        page = page
            .child(theme::intro(&handoff.product_name, supporting))
            .child(theme::row(theme::space::TWO).child(theme::chip(&binding_note(&s.offers, &handoff.product_id))));
        if let Some(banner) = banner { page = page.child(banner); }
        let reached = activation_step(s.pending.as_ref());
        if s.pending.is_some() {
            let value = match phase {
                Some(Phase::Hello) => 15,
                Some(Phase::AwaitingLicense | Phase::Issuing) => 40,
                Some(Phase::Installing) => 65,
                Some(Phase::Reporting) => 90,
                _ => (reached as u32 * 25).max(5),
            };
            page = page.child(theme::card()
                .child(theme::card_header(icons::WATCH, "激活进度", None))
                .child(theme::progress(value, failed))
                .child(theme::timeline(&ACTIVATION_STEPS, reached, failed)));
        } else {
            page = page.child(device_card(&s.devices, s.selected, &s.device_note, s.scanning, ui_locked));
        }
        let action = if failed { "重试" } else if active || s.activation_queued { "激活中…" } else { "激活到手环" };
        page = page.child(theme::primary(theme::filled_button(action, "activate"), ui_locked || s.selected.is_none()));
        // 还没连上手环时（选设备、握手、或从握手重试）提示 iOS 的蓝牙冲突。
        if s.pending.is_none() || reached == 0 {
            page = page.child(ios_hint(s.ios_hint_open));
        }
        page
    });
    // 页脚与流程内容分开，不增加额外的容器边框。
    let shell = theme::shell().child(page).child(theme::footer(&[
        ("爱发电", PURCHASE_EVENT),
        ("Kovela 官网", WEBSITE_EVENT),
        ("官方群", COMMUNITY_EVENT),
    ]));
    ui::render(&root, shell);
}

// 宿主读取设备列表会先请求前端授权，可能失败或长时间不返回；
// 所以每次扫描都先排一个定时器，超时或空结果都会自动重扫。
async fn load_devices() {
    let (generation, tries) = STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.scan_gen = s.scan_gen.wrapping_add(1);
        s.scan_tries = s.scan_tries.saturating_add(1);
        s.scanning = true;
        (s.scan_gen, s.scan_tries)
    });
    render();
    if tries < 6 {
        host_timeout(2_500, &format!("scan:{generation}")).await;
    }
    let connected = device::get_connected_device_list()
        .await
        .into_iter()
        .map(|device| (device.addr, device.name))
        .collect::<Vec<_>>();
    let mut history = 0;
    let mut devices = connected.clone();
    if connected.is_empty() {
        let known = device::get_device_list()
            .await
            .into_iter()
            .map(|device| (device.addr, device.name))
            .collect::<Vec<_>>();
        history = known.len();
        // 已连接的设备优先；宿主没能标记为已连接时，历史记录仍可尝试，
        // 失败会在发送阶段给出明确提示。
        for (addr, name) in known {
            if devices.iter().any(|(item, _)| item == &addr) {
                continue;
            }
            let label = name.trim();
            devices.push((
                addr.clone(),
                if label.is_empty() {
                    format!("{addr} · 历史")
                } else {
                    format!("{label} · 历史")
                },
            ));
        }
    }
    let note = if !connected.is_empty() {
        format!("已连接 {} 台手环", connected.len())
    } else if history > 0 {
        format!("仅找到 {history} 台历史设备，当前没有已连接手环")
    } else {
        "未检测到已连接手环".into()
    };
    let applied = STATE.with(|state| {
        let mut s = state.borrow_mut();
        if s.scan_gen != generation {
            return false;
        }
        s.scanning = false;
        let replace = s
            .pending
            .as_ref()
            .is_none_or(|pending| matches!(pending.phase, Phase::Retry | Phase::Complete));
        if replace {
            let selected_addr = s.selected.and_then(|index| s.devices.get(index)).map(|(addr, _)| addr.clone());
            s.selected = selected_addr.and_then(|addr| devices.iter().position(|(item, _)| *item == addr))
                .or_else(|| if devices.is_empty() { None } else { Some(0) });
            s.devices = devices.clone();
            s.device_note = note;
        }
        true
    });
    if !applied { return; }
    render();
}

// 用户主动刷新或手动连接图片工具时重置扫描重试次数。
async fn begin_scan() { STATE.with(|state| state.borrow_mut().scan_tries = 0); load_devices().await; }

async fn scan_tick(id: &str) {
    let Some(generation) = id.parse::<u32>().ok() else { return; };
    let retry = STATE.with(|state| {
        let s = state.borrow();
        s.scan_gen == generation && s.devices.is_empty() && s.scan_tries < 6
    });
    if retry {
        load_devices().await;
    }
}

/// 探测和在线激活共用时限，避免弱网下探测比实际请求更早超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(20);

async fn post<T: serde::de::DeserializeOwned>(
    origin: &str,
    path: &str,
    body: Value,
) -> Result<T, String> {
    let body = serde_json::to_vec(&body).map_err(|_| "请求发送失败")?;
    let reply = net::send(
        waki::Method::Post,
        origin,
        path,
        Some(&body),
        CONNECT_TIMEOUT,
        TOTAL_TIMEOUT,
    )
    .await;
    let (status, result) = match reply {
        Ok(reply) => (reply.status, parse_response(reply.status, &reply.body)),
        Err(error) => {
            let message = match error {
                net::NetError::Connect => "无法连接服务器，请切换 Wi-Fi 或移动网络后重试",
                net::NetError::Timeout => "服务器响应超时，请切换 Wi-Fi 或移动网络后重试",
                net::NetError::Body => "服务器响应不完整，请重试",
            };
            update_service(Err(ServiceError::Network(error)));
            return Err(message.into());
        }
    };
    match &result {
        Ok(_) => {
            update_service(Ok(()));
        }
        Err(reason) if status >= 500 || (200..300).contains(&status) => {
            update_service(Err(ServiceError::Server(reason.clone())));
        }
        _ => {}
    }
    result
}

fn parse_response<T: serde::de::DeserializeOwned>(status: u16, bytes: &[u8]) -> Result<T, String> {
    if bytes.len() > 16_384 {
        return Err("服务器响应过长".into());
    }
    if !(200..300).contains(&status) {
        let value: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
        let message = value
            .pointer("/error/message")
            .and_then(Value::as_str)
            .filter(|message| !message.trim().is_empty() && message.len() < 512);
        return Err(match message {
            Some(message) => message.to_string(),
            None => format!("服务返回异常（HTTP {status}）"),
        });
    }
    serde_json::from_slice(bytes).map_err(|_| "服务器响应无法识别".into())
}

#[derive(Debug, Deserialize, PartialEq)]
struct Notice {
    title: String,
    content: String,
    product: String,
    category: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServiceConfig {
    verification_enabled: bool,
    #[serde(default)]
    notices: Vec<Notice>,
}

async fn check_service() -> Result<Vec<Notice>, ServiceError> {
    let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).expect("plugin manifest");
    let path = format!("/api/config?plugin={}", manifest["version"].as_str().unwrap_or_default());
    let reply = net::send(
        waki::Method::Get,
        server_origin(),
        &path,
        None,
        CONNECT_TIMEOUT,
        TOTAL_TIMEOUT,
    )
    .await
    .map_err(ServiceError::Network)?;
    parse_service_config(reply.status, &reply.body).map_err(ServiceError::Server)
}

fn parse_service_config(status: u16, bytes: &[u8]) -> Result<Vec<Notice>, String> {
    let config: ServiceConfig = parse_response(status, bytes)?;
    if !config.verification_enabled {
        return Err("购买验证尚未开放，请等待服务配置完成".into());
    }
    Ok(config.notices)
}

fn update_service(result: Result<(), ServiceError>) -> bool {
    let (status, reason) = match result {
        Ok(()) => (ServiceStatus::Healthy, String::new()),
        Err(ServiceError::Network(error)) => {
            let reason = match error {
                net::NetError::Connect => "暂时无法连接 Kovela",
                net::NetError::Timeout => "连接 Kovela 超时",
                net::NetError::Body => "响应未接收完整",
            };
            (ServiceStatus::Unstable, reason.into())
        }
        Err(ServiceError::Server(reason)) => (ServiceStatus::Unavailable, reason),
    };
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.service_revision = s.service_revision.wrapping_add(1);
        let changed = s.service_status != status || s.service_reason != reason;
        if s.service_status != status {
            // 网络不通不能证明服务故障；仅明确的服务错误自动展开一次。
            s.service_reason_visible = status == ServiceStatus::Unavailable && s.offline.is_none();
        }
        s.service_status = status;
        s.service_reason = reason;
        changed
    })
}

fn toggle_service_reason() {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        if matches!(s.service_status, ServiceStatus::Unstable | ServiceStatus::Unavailable) {
            s.service_reason_visible = !s.service_reason_visible;
        }
    });
    render();
}

fn status_shortcut(now: Instant) -> bool {
    let can_switch = !locked();
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        if !can_switch || s.offline.is_some() {
            s.status_clicks = 0;
            s.last_status_click = None;
            return false;
        }
        s.status_clicks = if s.last_status_click.is_some_and(|last| now.saturating_duration_since(last) <= Duration::from_millis(1_500)) {
            s.status_clicks + 1
        } else { 1 };
        s.last_status_click = Some(now);
        if s.status_clicks == 5 {
            s.status_clicks = 0;
            s.last_status_click = None;
            true
        } else { false }
    })
}

/// 服务检查只更新状态徽标，不能占住事件：交给后台任务跑，事件处理立即返回，
/// 检查期间「查询订单」「用 AstroBox 账号激活」照常响应。`reschedule` 只在
/// 定时链路上为真，手动重新检测或回到在线模式不再另起每分钟的检查链。
fn spawn_probe(reschedule: bool) {
    if reschedule {
        // 先排下一轮：本轮无论多慢、成败，每分钟复查都不会断。
        let _ = timer::set_timeout(SERVICE_CHECK_DELAY_MS, SERVICE_CHECK_PAYLOAD);
    }
    if !should_probe_service() { return; }
    if STATE.with(|state| std::mem::replace(&mut state.borrow_mut().service_probe_running, true)) {
        return;
    }
    let revision = STATE.with(|state| state.borrow().service_revision);
    if STATE.with(|state| state.borrow().service_reason_visible) { render(); }
    wit_bindgen::spawn(async move {
        let result = check_service().await;
        finish_probe(revision, result);
    });
}

fn finish_probe(revision: u32, result: Result<Vec<Notice>, ServiceError>) {
    let (current, visible) = STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.service_probe_running = false;
        (s.service_revision == revision, s.service_reason_visible)
    });
    let mut changed = false;
    let result = result.map(|notices| {
        STATE.with(|state| {
            let mut s = state.borrow_mut();
            changed = notices != s.notices;
            s.notices = notices;
        });
    });
    if current && should_probe_service() {
        changed |= update_service(result);
    }
    if changed || visible { render(); }
}

fn should_probe_service() -> bool {
    !STATE.with(|state| state.borrow().offline.is_some()) && !locked()
}
/// 显示一条错误。流程里绝大多数直接显示的消息都是失败原因。
fn show(message: impl Into<String>) {
    notify(message, theme::Tone::Error);
}
fn notify(message: impl Into<String>, tone: theme::Tone) {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.message = message.into();
        s.tone = tone;
    });
    render();
}

fn reset_order() {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.offers.clear();
        s.handoff = None;
        s.pending = None;
        s.selected = None;
        s.verifying = false;
        s.activation_queued = false;
        s.message.clear();
        if let Some(local) = s.offline.as_mut() { local.license_input.clear(); local.importing = false; }
    });
    render();
}
fn confirm_offer(index: usize) {
    if locked() {
        return;
    }
    let offer = STATE.with(|state| state.borrow().offers.get(index).cloned());
    let Some(offer) = offer else {
        return;
    };
    // 应用名已经是这一屏的标题，只有「已绑定」这种会改变操作的结论才值得一条横幅。
    let note = match offer.bound_device_id.as_deref() {
        Some(id) => format!(
            "这份购买已绑定设备 {}，只能重新写入那台手环",
            short_device_id(id)
        ),
        None => String::new(),
    };
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.pending = None;
        s.handoff = Some(Handoff {
            server_origin: server_origin().into(),
            route: offer.route,
            product_id: offer.product_id,
            product_name: offer.product_name,
        });
        s.message = note;
        s.tone = theme::Tone::Info;
    });
    render();
}
fn queue_lookup() {
    let order = STATE.with(|state| state.borrow().order_no.clone());
    match normalize_order(&order) {
        Ok(order) => STATE.with(|state| {
            let mut s = state.borrow_mut();
            s.order_no = order;
            s.verifying = true;
            s.account_lookup = false;
            s.message = "正在查询订单…".into();
            s.tone = theme::Tone::Progress;
        }),
        Err(error) => STATE.with(|state| {
            let mut s = state.borrow_mut();
            s.verifying = false;
            s.message = error;
            s.tone = theme::Tone::Error;
        }),
    }
}
async fn finish_lookup() {
    let order = STATE.with(|state| {
        let state = state.borrow();
        if state.verifying {
            Some(state.order_no.clone())
        } else {
            None
        }
    });
    let Some(order) = order else {
        render();
        return;
    };
    match post::<Value>(
        server_origin(),
        "/api/orders/lookup",
        json!({"orderNo": order}),
    )
    .await
    {
        Ok(value) => match parse_offers(&value) {
            Ok(mut offers) => {
                offers.retain(|offer| offer.product_id != "com.komoridev.watermelon");
                if offers.is_empty() {
                    STATE.with(|state| state.borrow_mut().verifying = false);
                    notify("合成大西瓜自定义图片已迁移，请使用「合成大西瓜自定义工具」插件并验证当前爱发电账号", theme::Tone::Info);
                    return;
                }
                // 订单号本身就决定了商品：只有一个就直接接管，多于一个才让用户挑。
                let single = offers.len() == 1;
                STATE.with(|state| {
                    let mut s = state.borrow_mut();
                    s.verifying = false;
                    s.pending = None;
                    s.handoff = None;
                    s.offers = offers;
                    // 多个应用时由选择页的标题说明，不再重复一条横幅。
                    s.message.clear();
                });
                if single {
                    confirm_offer(0);
                } else {
                    render();
                }
            }
            Err(error) => {
                STATE.with(|state| state.borrow_mut().verifying = false);
                show(error);
            }
        },
        Err(error) => {
            let error = if error.contains("接口不存在") {
                "查询暂不可用，请稍后再试".into()
            } else {
                error
            };
            STATE.with(|state| state.borrow_mut().verifying = false);
            show(error);
        }
    }
}

// 按账号激活：读宿主账号里已确认的爱发电绑定，再让服务端算出这个账号买了
// 哪些应用。购买判定只在服务端做，插件不解释权益、也不缓存绑定结论。
//
// 这一步要弹授权，而且宿主每次都会向服务器实时查询绑定（官方口径：单项最多
// 等 10 秒），所以它必须带代次与超时：宿主卡住时界面不能永远锁在「正在读取
// AstroBox 账号」。
fn queue_account_lookup() -> u32 {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.account_gen = s.account_gen.wrapping_add(1);
        s.verifying = true;
        s.account_lookup = true;
        s.message = "正在读取 AstroBox 账号…（首次会请求授权）".into();
        s.tone = theme::Tone::Progress;
        s.account_gen
    })
}

/// 宿主账号资料与安装标识共用一个截止时间；超时后丢弃 future，触发宿主调用取消。
async fn account_lookup_with_timeout(generation: u32) {
    account_lookup_with_timeout_after(generation, account_lookup_result(), ACCOUNT_TIMEOUT).await;
}

async fn account_lookup_with_timeout_after<F>(generation: u32, lookup: F, timeout: Duration)
where
    F: Future<Output = Result<Vec<Offer>, String>>,
{
    let result = account_lookup_with_deadline(lookup, timeout).await;
    finish_account_lookup(generation, result);
}

/// 在同一个任务里让查询与截止时间竞速。
///
/// 不能靠另排一个 timer 事件兜底：宿主按插件串行投递事件，账号接口卡住时
/// 排在后面的 timer 同样进不来，界面就会一直停在「正在读取 AstroBox 账号」。
/// 宿主 timer 是唯一的定时来源，而它恰好被堵住，所以这里用让出执行权轮询
/// 单调时钟：每轮 yield 都把控制权交回宿主，宿主那边的账号调用照常推进。
async fn account_lookup_with_deadline<F>(lookup: F, timeout: Duration) -> Result<Vec<Offer>, String>
where
    F: Future<Output = Result<Vec<Offer>, String>>,
{
    with_deadline(lookup, timeout).await.unwrap_or_else(|| {
        Err("读取 AstroBox 账号超时：请确认已授权并检查网络后重试，或改用订单号激活".into())
    })
}

/// 通用截止时间：到点仍未完成就返回 `None`。丢弃未完成的 future 时，
/// wit-bindgen 会取消对应的宿主子任务。
async fn with_deadline<F: Future>(work: F, timeout: Duration) -> Option<F::Output> {
    let deadline = async move {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            wit_bindgen::yield_async().await;
        }
    };
    futures_util::pin_mut!(work, deadline);
    match futures_util::future::select(work, deadline).await {
        futures_util::future::Either::Left((value, _)) => Some(value),
        futures_util::future::Either::Right(_) => None,
    }
}

/// 宿主安装标识：读一次缓存一次（同一份安装内不会变），失败不缓存、下次再试。
async fn host_install_id() -> Option<String> {
    if let Some(cached) = STATE.with(|state| state.borrow().host_id.clone()) {
        return Some(cached);
    }
    let value = identity::host_device_id().await;
    if let Some(id) = value.as_ref() {
        STATE.with(|state| state.borrow_mut().host_id = Some(id.clone()));
    }
    value
}

/// 签发时带的安装标识：只用于服务端限流，拿不到就不带。宿主卡住时不能把
/// 激活停在「签发许可证」，所以优先用缓存，并给宿主调用设一个短截止时间。
async fn host_install_id_bounded(timeout: Duration) -> Option<String> {
    with_deadline(host_install_id(), timeout).await.flatten()
}

async fn account_lookup_result() -> Result<Vec<Offer>, String> {
    match identity::afdian_user_id().await {
        Ok(id) => {
            // 宿主安装标识只用于服务端限流，不参与权益判定；两处账号请求都带上。
            let mut body = json!({"afdianUserId": id});
            if let Some(host) = host_install_id().await {
                body["hostId"] = Value::String(host);
            }
            post::<Value>(server_origin(), "/api/account/products", body)
                .await
                .and_then(|value| parse_account_products(&value, &id))
        }
        Err(error) => Err(error),
    }
}

fn finish_account_lookup(generation: u32, result: Result<Vec<Offer>, String>) {
    let current = STATE.with(|state| {
        let mut s = state.borrow_mut();
        if !s.verifying || s.account_gen != generation {
            // 已经被超时或新的尝试取代：丢掉这次结果，不覆盖界面。
            return false;
        }
        s.verifying = false;
        true
    });
    if !current {
        return;
    }
    match result {
        Ok(mut offers) => {
            // 西瓜自定义是插件内权益，手环许可证那条路不处理它。
            offers.retain(|offer| offer.product_id != "com.komoridev.watermelon");
            if offers.is_empty() {
                show("这个爱发电账号没有可激活的应用，请核对购买记录或改用订单号激活");
                return;
            }
            let single = offers.len() == 1;
            STATE.with(|state| {
                let mut s = state.borrow_mut();
                s.pending = None;
                s.handoff = None;
                s.offers = offers;
                s.message.clear();
            });
            if single {
                confirm_offer(0);
            } else {
                render();
            }
        }
        Err(error) => show(error),
    }
}

async fn send_install(pending: Pending) {
    let Some(issued) = pending.issued.as_ref() else {
        return;
    };
    if !set_phase(
        &pending.id,
        Phase::Installing,
        "许可证已签发，正在写入设备…",
    ) {
        return;
    }
    render();
    let data=json!({"v":1,"id":pending.id,"type":"install-license","licenseId":issued.license_id,"licenseToken":issued.license_token}).to_string();
    if let Err(error) = host_send(&pending.addr, &issued.product_id, &data).await {
        fail(with_detail("传输失败，请打开手环应用并保持连接后重试", Some(&error)));
        return;
    }
    // 宿主对快应用回包的路由可能只认最近一次注册（Daymatter 每次发送前都
    // 重新注册；回执是 install-license 之后的第二条入站消息），发送完补注
    // 册一次再等回执，手环端回执才不会因无路由被传输层拒收（202）。
    // 补注册失败不立即报错（重发轮次会再注册），但记下来，超时收场时带上。
    let registered = host_register_recv(&pending.addr, &issued.product_id).await;
    remember_host_error(&[&registered]);
    // 短窗口重发：手环收到重发的安装包且已激活时会同步立即回执——
    // "紧跟下行消息的发送"是实测唯一可靠的回执时机。
    host_timeout(12_000, &format!("install:{}", pending.id)).await;
}

async fn start_activation() {
    let needs_scan = STATE.with(|state| {
        let s = state.borrow();
        target(&s).is_some() && s.devices.is_empty()
    });
    if needs_scan {
        load_devices().await;
    }
    if busy() {
        return;
    }
    let previous = STATE.with(|state| state.borrow().pending.clone());
    if let Some(p) = previous {
        if p.phase == Phase::Complete {
            return;
        }
        if p.ack.is_some() && !p.reported {
            report(p).await;
            return;
        }
        if p.issued.is_some() {
            STATE.with(|state| {
                if let Some(p) = state.borrow_mut().pending.as_mut() {
                    p.ack = None;
                    p.reported = false;
                }
            });
            send_install(p).await;
            return;
        }
    }
    let selection = STATE.with(|state| {
        let mut s = state.borrow_mut();
        let (product_id, product_name) = target(&s)?;
        let is_offline = s.offline.is_some();
        let index = match s.selected {
            Some(index) if index < s.devices.len() => index,
            _ => 0,
        };
        let (addr, _) = s.devices.get(index)?.clone();
        let id = s
            .pending
            .as_ref()
            .map(|p| p.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        s.pending = Some(Pending {
            id: id.clone(),
            addr: addr.clone(),
            offline: is_offline,
            device_id: None,
            device_model: None,
            issued: None,
            ack: None,
            reported: false,
            phase: Phase::Hello,
            hello_tries: 0,
            install_retries: 0,
        });
        s.message = "正在获取设备信息…".into();
        s.host_error = None;
        Some((product_id, product_name, addr, id))
    });
    let Some((product_id, product_name, addr, id)) = selection else {
        fail("未检测到设备：请在 AstroBox 中连接手环，然后点「刷新设备」");
        return;
    };
    render();
    // 手环与手机上都先亮出「连接设备」，用户在插件里点完激活就能看到进度。
    if let Err(error) = open_app(&addr, &product_id).await {
        fail(error);
        return;
    }
    if let Err(error) = host_register_recv(&addr, &product_id).await {
        fail(with_detail("无法接收设备消息，请授予权限后重试", Some(&error)));
        return;
    }
    let message = json!({"v":1,"id":id,"type":"hello"}).to_string();
    if let Err(error) = host_send(&addr, &product_id, &message).await {
        fail(with_detail(
            &format!("无法连接{}，请在手环上打开应用", product_name),
            Some(&error),
        ));
        return;
    }
    host_timeout(2_000, &format!("tick:{id}")).await;
}

async fn report(pending: Pending) {
    let (Some(issued), Some(success)) = (pending.issued.as_ref(), pending.ack) else {
        return;
    };
    if pending.offline {
        if success {
            complete_offline(&pending.id);
        } else {
            fail("许可证未能写入，请查看手环提示后重试");
        }
        return;
    }
    let Some(receipt_token) = issued.receipt_token.as_deref() else {
        fail("激活回执凭证缺失，请重新查询订单");
        return;
    };
    if !set_phase(
        &pending.id,
        Phase::Reporting,
        if success {
            "手环已激活，正在同步结果…"
        } else {
            "激活未完成，正在记录结果…"
        },
    ) {
        return;
    }
    render();
    let origin = STATE.with(|state| {
        state
            .borrow()
            .handoff
            .as_ref()
            .map(|h| h.server_origin.clone())
    });
    let Some(origin) = origin else {
        return;
    };
    let result = post::<Value>(
        &origin,
        "/api/activation/report",
        {
            let mut payload = json!({"receiptToken":receipt_token,"requestId":pending.id,"licenseId":issued.license_id,"deviceId":issued.device_id,"result":if success{"activated"}else{"failed"}});
            if let Some(model) = pending.device_model {
                payload["deviceModel"] = Value::String(model);
            }
            payload
        },
    )
    .await;
    match result {
        Ok(value)
            if matches!(
                value.get("notification").and_then(Value::as_str),
                Some("sent" | "pending")
            ) =>
        {
            STATE.with(|state| {
                let mut s = state.borrow_mut();
                if let Some(p) = s.pending.as_mut() {
                    if p.id != pending.id {
                        return;
                    }
                    p.reported = true;
                    p.phase = if success {
                        Phase::Complete
                    } else {
                        Phase::Retry
                    };
                }
                s.message = if success {
                    "激活成功！感谢您的支持 ❤️"
                } else {
                    "激活未完成，请查看手环提示后重试"
                }
                .into();
                s.tone = if success { theme::Tone::Success } else { theme::Tone::Error };
            });
            render();
        }
        _ => fail(if success {
            "设备已激活，但结果未能同步，请保持页面打开并重试，无需重新购买"
        } else {
            "激活未完成，结果尚未提交，请重试"
        }),
    }
}

fn complete_offline(id: &str) {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        let Some(p) = s.pending.as_mut() else { return; };
        if !p.offline || p.id != id || p.ack != Some(true) { return; }
        p.phase = Phase::Complete;
        p.reported = true;
        s.message = "离线激活成功，许可证已保存在手环".into();
        s.tone = theme::Tone::Success;
    });
    render();
}

async fn on_device_message(raw: &str) {
    if raw.len() > 4096 {
        return;
    }
    let Ok(message) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    // 官方 connect.send 契约要求数据参数是对象；固件会把对象序列化后包进
    // payloadText 信封再传输（Daymatter 插件同款解包）。裸 JSON 载荷也兼容。
    let message = match message.get("payloadText").and_then(Value::as_str) {
        Some(inner) => match serde_json::from_str::<Value>(inner) {
            Ok(value) => value,
            Err(_) => return,
        },
        None => message,
    };
    let Some(pending) = STATE.with(|state| state.borrow().pending.clone()) else {
        return;
    };
    if message["v"] != 1 || message["id"] != pending.id {
        return;
    }
    if message["type"] == "device" && pending.phase == Phase::Hello {
        let Some(id) = message
            .get("deviceId")
            .and_then(Value::as_str)
            .filter(|id| is_hex(id))
        else {
            fail("设备未提供有效标识，请检查权限");
            return;
        };
        let expected = STATE.with(|state| target(&state.borrow()).map(|item| item.0));
        if message["productId"].as_str() != expected.as_deref() {
            fail("连接到的应用不匹配");
            return;
        }
        let (handoff, model) = STATE.with(|state| {
            let mut s = state.borrow_mut();
            let model = activation_model(message["deviceModel"].as_str(), &pending.addr, &s.devices);
            let current = s.pending.as_mut().unwrap();
            current.device_id = Some(id.into());
            current.device_model = model.map(str::to_owned);
            (s.handoff.clone(), model)
        });
        if pending.offline {
            set_phase(&pending.id, Phase::AwaitingLicense, "已读取手环设备码");
            STATE.with(|state| state.borrow_mut().tone = theme::Tone::Success);
            render();
            let has_license = STATE.with(|state| state.borrow().offline.as_ref().is_some_and(|local| local.importing && !local.license_input.trim().is_empty()));
            if has_license { import_offline_license().await; }
            return;
        }
        let Some(handoff) = handoff else {
            return;
        };
        if message["productId"] != handoff.product_id {
            fail("连接到的应用不匹配");
            return;
        }
        set_phase(
            &pending.id,
            Phase::Issuing,
            "正在为该设备签发许可证…",
        );
        render();
        // 两条路只在这一次请求上分叉：订单走 handoff 凭证；账号走宿主已确认
        // 的爱发电账号，服务端会现场复核付款状态后再签发。宿主安装标识只用于
        // 让创作者把同一份 AstroBox 安装上的激活串起来，拿不到就不带。
        let issuance = match &handoff.route {
            Route::Order { handoff_token } => post::<Issued>(
                &handoff.server_origin,
                "/api/activate",
                json!({"handoffToken":handoff_token,"productId":handoff.product_id,"deviceId":id,"requestId":pending.id}),
            )
            .await,
            Route::Account { afdian_user_id } => {
                let mut body = json!({
                    "afdianUserId": afdian_user_id,
                    "productId": handoff.product_id,
                    "deviceId": id,
                    "requestId": pending.id,
                });
                if let Some(host) = host_install_id_bounded(HOST_ID_TIMEOUT).await {
                    body["hostId"] = Value::String(host);
                }
                if let Some(model) = model {
                    body["deviceModel"] = Value::String(model.to_owned());
                }
                post::<Issued>(&handoff.server_origin, "/api/account/activate", body).await
            }
        };
        match issuance {
            Ok(issued)
                if issued.product_id == handoff.product_id
                    && issued.device_id == id
                    && issued.receipt_token.as_deref().is_some_and(is_hex)
                    && issued.license_token.len() <= 2048
                    && issued.license_token.starts_with("KV1.")
                    && (16..=80).contains(&issued.license_id.len()) =>
            {
                let updated = STATE.with(|state| {
                    let mut s = state.borrow_mut();
                    let p = s.pending.as_mut()?;
                    if p.id != pending.id {
                        return None;
                    }
                    p.issued = Some(issued);
                    Some(p.clone())
                });
                if let Some(p) = updated {
                    send_install(p).await;
                }
            }
            Ok(_) => fail("许可证与所选设备不匹配"),
            Err(error) => fail(error),
        }
    } else if message["type"] == "activation-result"
        && matches!(pending.phase, Phase::Installing | Phase::Retry)
    {
        let Some(issued) = pending.issued.as_ref() else {
            return;
        };
        if message["licenseId"] != issued.license_id || message["deviceId"] != issued.device_id {
            return;
        }
        let Some(success) = message["success"].as_bool() else {
            return;
        };
        if !success {
            // NOT_READY 不是失败：手环还没读到指纹，或上一条安装包正在落盘。
            // 插件每 12 秒重发一次安装包，等下一轮回执即可。当成失败会把手环
            // 与应用都写成失败，还多给买家发一条失败私信，用户只能手动重试。
            match message["error"].as_str() {
                Some("NOT_READY") => return,
                // 离线流程没有服务端重试通道，就地给出结论。
                Some("INVALID_LICENSE") if pending.offline => {
                    fail("许可证与本机不匹配：请确认设备码与所选应用");
                    return;
                }
                Some("STORAGE_FAILED") if pending.offline => {
                    fail("手环未能保存许可证，请重试");
                    return;
                }
                _ if pending.offline => {
                    fail("离线激活未完成，请查看手环提示后重试");
                    return;
                }
                // 在线流程的失败如实上报（下面按 ack=false 走 report）。
                _ => {}
            }
        }
        let updated = STATE.with(|state| {
            let mut s = state.borrow_mut();
            let p = s.pending.as_mut()?;
            if p.ack == Some(true) {
                return None;
            }
            p.ack = Some(success);
            p.reported = false;
            Some(p.clone())
        });
        if let Some(p) = updated {
            report(p).await;
        }
    }
}

async fn dispatch_event(kind: EventType, payload: String) {
    match kind {
        EventType::InterconnectMessage => {
            if !rank::on_watch_message(&payload).await {
                on_device_message(&payload).await;
            }
        }
        EventType::DeviceAction => rank::device_changed(),
        EventType::Timer => {
            let body = timer_body(&payload);
            if let Some(action) = body.strip_prefix("rank:") {
                rank::on_timer(action).await;
            } else if body == LOOKUP_PAYLOAD {
                // 查询结果决定下一步：商品由订单号带出来，顺手把设备列表也
                // 读出来，下一步就能直接点激活。
                finish_lookup().await;
                if STATE.with(|state| state.borrow().handoff.is_some()) {
                    begin_scan().await;
                }
            } else if body == ACTIVATE_PAYLOAD {
                STATE.with(|state| state.borrow_mut().activation_queued = false);
                start_activation().await;
            } else if let Some(generation) = body.strip_prefix("account:") {
                if let Ok(generation) = generation.parse::<u32>() {
                    account_lookup_with_timeout(generation).await;
                    if STATE.with(|state| state.borrow().handoff.is_some()) {
                        begin_scan().await;
                    }
                }
            } else if body == SERVICE_CHECK_PAYLOAD {
                spawn_probe(true);
            } else if let Some(id) = body.strip_prefix("tick:") {
                match hello_tick(id) {
                Some(Some((addr, package))) => {
                    // 每次重发 hello 前补注册：宿主对回包的路由若只认最近
                    // 一次注册，前一条回复会把路由消耗掉。
                    let registered = host_register_recv(&addr, &package).await;
                    let message = json!({"v":1,"id":id,"type":"hello"}).to_string();
                    let sent = host_send(&addr, &package, &message).await;
                    remember_host_error(&[&registered, &sent]);
                    host_timeout(2_000, &format!("tick:{id}")).await;
                }
                    Some(None) => fail(with_detail(
                        "连接超时，请在手环应用里点重试，或重新打开应用后再试",
                        host_error().as_deref(),
                    )),
                    None => {}
                }
            } else if let Some(id) = body.strip_prefix("scan:") {
                scan_tick(id).await;
            } else if let Some(pending) = STATE.with(|state| {
                let mut s = state.borrow_mut();
                let p = s.pending.as_mut()?;
                if p.phase != Phase::Installing || body != format!("install:{}", p.id) {
                    return None;
                }
                if p.install_retries >= 4 {
                    return None;
                }
                p.install_retries += 1;
                Some(p.clone())
            }) {
                // 回执丢一次先自动重发安装包（发送后会补注册路由），
                // 手环端收到重发会立即同步回执。手环落盘前要读指纹、写存储，
                // 叠加系统服务拥堵，窗口不能太窄：放宽到 4 轮（约 60 秒）。
                send_install(pending).await;
            } else {
                let waiting = STATE.with(|state| {
                    let s = state.borrow();
                    s.pending.as_ref().is_some_and(|p| {
                        p.phase == Phase::Installing && body == format!("install:{}", p.id)
                    })
                });
                if waiting {
                    fail(with_detail(
                        "等待设备响应超时，请保持应用打开后重试，本次尚未激活成功",
                        host_error().as_deref(),
                    ));
                }
            }
        }
        _ => {}
    }
}
enum UiFollow {
    None,
    Lookup,
    Account,
    Refresh,
    Scan,
    Activate,
    Probe,
    OfflineCopy,
    OfflinePaste,
    OfflineFile,
    OfflineImport,
}
fn dispatch_ui(id: &str, event: ui::Event, payload: &str) -> UiFollow {
    if id == SERVICE_STATUS_EVENT {
        if matches!(event, ui::Event::Click) {
            if status_shortcut(Instant::now()) {
                enter_offline();
                return UiFollow::Refresh;
            }
            toggle_service_reason();
        }
        return UiFollow::None;
    }
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.status_clicks = 0;
        s.last_status_click = None;
    });
    if matches!(
        event,
        ui::Event::Input | ui::Event::Change | ui::Event::Blur
    ) {
        if id == "license-input" {
            if !locked() { remember_license(payload); }
            return UiFollow::None;
        }
        if id == "device-code" || id == "request-text" { return UiFollow::None; }
        if id == "device-select" {
            if locked() { return UiFollow::None; }
            let changed = event_text(payload).parse::<usize>().ok().is_some_and(|index| {
                STATE.with(|state| {
                    let mut s = state.borrow_mut();
                    if index >= s.devices.len() || (s.offline.is_none() && s.pending.is_some()) { return false; }
                    s.selected = Some(index);
                    if s.offline.is_some() { s.pending = None; }
                    true
                })
            });
            if changed {
                render();
            }
            return UiFollow::None;
        }
        if id == "offline-product" {
            let product_id = event_text(payload);
            if !locked() && offline::product_name(&product_id).is_some() {
                STATE.with(|state| {
                    let mut s = state.borrow_mut();
                    if let Some(local) = s.offline.as_mut() {
                        local.product_id = product_id;
                        local.license_input.clear();
                        s.pending = None;
                        s.message.clear();
                    }
                });
                render();
            }
            return UiFollow::None;
        }
        if STATE.with(|state| state.borrow().offline.is_some()) {
            if id == "order-input" && !locked() {
                remember_order(payload);
                if matches!(event, ui::Event::Blur) { render(); }
            }
            return UiFollow::None;
        }
        remember_order(payload);
        // 渲染时不做设备调用；用户开始输入订单号时顺带读一次设备列表，
        // 省得必须去点「刷新设备」。
        let unscanned = STATE.with(|state| {
            let s = state.borrow();
            s.scan_tries == 0 && s.device_note.is_empty() && !s.scanning
        });
        return if unscanned {
            UiFollow::Scan
        } else {
            UiFollow::None
        };
    }
    // 页脚链接和订单流程无关，锁定时也要能点。
    if matches!(event, ui::Event::Click) {
        let url = match id {
            PURCHASE_EVENT => Some(PURCHASE_URL),
            WEBSITE_EVENT => Some(server_origin()),
            COMMUNITY_EVENT => Some(COMMUNITY_URL),
            _ => None,
        };
        if let Some(url) = url {
            dialog::open_url(url);
            return UiFollow::None;
        }
        // 说明展开与否只影响版面，激活进行中也能点。
        if id == IOS_HINT_EVENT {
            STATE.with(|state| {
                let mut s = state.borrow_mut();
                s.ios_hint_open = !s.ios_hint_open;
            });
            render();
            return UiFollow::None;
        }
    }
    if !matches!(event, ui::Event::Click) || locked() {
        return UiFollow::None;
    }
    if id == "offline-activate" {
        enter_offline();
        return UiFollow::Refresh;
    }
    if id == "return-online" {
        return_online();
        return UiFollow::Probe;
    }
    if STATE.with(|state| state.borrow().offline.is_some()) {
        match id {
            "cancel" => { reset_order(); return UiFollow::Refresh; },
            "refresh" => return UiFollow::Refresh,
            "offline-copy" => return UiFollow::OfflineCopy,
            "offline-redeem" => {
                dialog::open_url(&format!("{}/redeem", server_origin()));
                return UiFollow::None;
            }
            "offline-paste" => return UiFollow::OfflinePaste,
            "offline-file" => return UiFollow::OfflineFile,
            "offline-import" => return UiFollow::OfflineImport,
            "offline-next" | "offline-request" => {
                STATE.with(|state| {
                    let mut s = state.borrow_mut();
                    if let Some(local) = s.offline.as_mut() { local.importing = id == "offline-next"; }
                    s.message.clear();
                });
                render();
                return UiFollow::None;
            }
            "offline-device" => {
                STATE.with(|state| state.borrow_mut().pending = None);
                return UiFollow::Activate;
            },
            _ => return UiFollow::None,
        }
    }
    if id == "service-recheck" {
        return UiFollow::Probe;
    }
    if id == "cancel" {
        reset_order();
        return UiFollow::None;
    }
    remember_order(payload);
    let first_step = STATE.with(|state| {
        let state = state.borrow();
        state.offers.is_empty() && state.handoff.is_none()
    });
    let known = id == "verify"
        || id == "cancel"
        || id == "refresh"
        || id == "activate"
        || id == "account"
        || id.starts_with("offer:");
    if id == "verify" || id == "查询订单" || (first_step && !known) {
        queue_lookup();
        // 查询要同步走网络，先渲染「查询中…」再交给定时事件：宿主在导出
        // 返回后才绘制，就地查询会让界面定格在点击前，用户以为卡住了。
        render();
        return if STATE.with(|state| state.borrow().verifying) {
            UiFollow::Lookup
        } else {
            UiFollow::None
        };
    }
    if id == "account" {
        // 与查询订单同一套：先渲染「正在读取 AstroBox 账号…」，读取动作
        // 交给定时事件（要弹授权、单项最多等 10 秒）。
        queue_account_lookup();
        render();
        return UiFollow::Account;
    }
    if id == "refresh" {
        return UiFollow::Refresh;
    }
    if id == "activate" {
        // 定时事件真正开跑之前也算忙：两次快点击会起两条握手与两条 tick 链。
        STATE.with(|state| state.borrow_mut().activation_queued = true);
        return UiFollow::Activate;
    }
    if let Some(index) = id
        .strip_prefix("offer:")
        .and_then(|value| value.parse::<usize>().ok())
    {
        confirm_offer(index);
        return UiFollow::Refresh;
    }
    if first_step {
        queue_lookup();
        render();
        return if STATE.with(|state| state.borrow().verifying) {
            UiFollow::Lookup
        } else {
            UiFollow::None
        };
    }
    STATE.with(|state| {
        state.borrow_mut().message = format!("收到点击，但没有对应操作：{id}");
    });
    render();
    UiFollow::None
}
async fn bind_root(id: String) {
    if rank::visible() {
        STATE.with(|state| state.borrow_mut().root = Some(id.clone()));
        rank::open(id);
        return;
    }
    let first_render = STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.root = Some(id);
        let first_render = !s.service_check_started;
        s.service_check_started = true;
        first_render
    });
    render();
    if first_render {
        host_timeout(1, SERVICE_CHECK_PAYLOAD).await;
    }
}
impl lifecycle::Guest for Kovela {
    async fn on_load() { rank::init(); }
}
impl event::Guest for Kovela {
    async fn on_event(kind: EventType, payload: String) -> String {
        dispatch_event(kind, payload).await;
        String::new()
    }
    async fn on_ui_event(id: String, event: ui::Event, payload: String) -> String {
        if rank::visible() {
            if id == "rank-back" && matches!(event, ui::Event::Click) {
                rank::close();
                render();
            } else {
                rank::on_ui(&id, event, &payload).await;
            }
            return String::new();
        }
        if id == "rank-open" && matches!(event, ui::Event::Click) {
            if !busy() && !STATE.with(|state| state.borrow().verifying) {
                if let Some(root) = STATE.with(|state| state.borrow().root.clone()) {
                    rank::open(root);
                }
            }
            return String::new();
        }
        match dispatch_ui(&id, event, &payload) {
            UiFollow::Lookup => host_timeout(1, LOOKUP_PAYLOAD).await,
            UiFollow::Account => {
                // 代次在点击时就已经发放（点击即锁界面）。超时兜底在查询任务内部
                // 竞速完成（见 account_lookup_with_deadline），不再另排 timer：
                // 宿主账号接口卡住时，排在后面的 timer 事件同样送不进来。
                let generation = STATE.with(|state| state.borrow().account_gen);
                host_timeout(1, &format!("{ACCOUNT_PAYLOAD}:{generation}")).await;
            }
            UiFollow::Refresh => begin_scan().await,
            UiFollow::Scan => load_devices().await,
            // 打开手环应用与握手都是主机调用（一到数秒），先让宿主画完
            // 「连接设备」再执行。
            UiFollow::Activate => host_timeout(1, ACTIVATE_PAYLOAD).await,
            UiFollow::Probe => spawn_probe(false),
            UiFollow::OfflineCopy => copy_offline_request().await,
            UiFollow::OfflinePaste => paste_offline_license().await,
            UiFollow::OfflineFile => load_offline_license().await,
            UiFollow::OfflineImport => import_offline_license().await,
            UiFollow::None => {}
        }
        String::new()
    }
    // 服务探测交给定时事件；设备读取仍由用户动作触发。
    async fn on_ui_render(id: String) {
        bind_root(id).await;
    }
    async fn on_card_render(_id: String) {}
}
export!(Kovela);

#[cfg(test)]
mod tests {
    use super::{normalize_order, parse_offers, remember_order};
    use serde_json::json;

    #[test]
    fn reads_products_returned_for_an_order() {
        let offers = parse_offers(&json!({"items":[{"productId":"com.komoridev.billiard","productName":"口袋台球","handoffToken":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","boundDeviceId":null}]})).unwrap();
        assert_eq!(offers[0].product_name, "口袋台球");
        assert!(offers[0].bound_device_id.is_none());
    }

    #[test]
    fn rejects_a_lookup_without_products() {
        assert!(parse_offers(&json!({"items":[]})).is_err());
    }

    #[test]
    fn host_error_text_is_appended_on_one_short_line() {
        assert_eq!(super::with_detail("传输失败", None), "传输失败");
        assert_eq!(super::with_detail("传输失败", Some("  \n ")), "传输失败");
        assert_eq!(
            super::with_detail("传输失败", Some("device\n  not found")),
            "传输失败（详情：device not found）"
        );
        let long = "错".repeat(super::HOST_ERROR_LIMIT + 5);
        let text = super::with_detail("传输失败", Some(&long));
        assert!(text.ends_with(&format!("{}…）", "错".repeat(super::HOST_ERROR_LIMIT))));
    }

    #[test]
    fn swallowed_host_errors_keep_the_first_failure_until_a_clean_round() {
        super::STATE.with(|state| *state.borrow_mut() = super::State::default());
        let ok: Result<(), String> = Ok(());
        let no_route: Result<(), String> = Err("no route".into());
        let timeout: Result<(), String> = Err("timeout".into());
        super::remember_host_error(&[&no_route, &timeout]);
        assert_eq!(super::host_error().as_deref(), Some("no route"));
        super::remember_host_error(&[&ok, &timeout]);
        assert_eq!(super::host_error().as_deref(), Some("timeout"));
        super::remember_host_error(&[&ok, &ok]);
        assert_eq!(super::host_error(), None);
    }

    #[test]
    fn device_selection_keeps_order_and_cannot_interrupt_installing() {
        super::STATE.with(|state| *state.borrow_mut() = super::State {
            order_no: "0000000000000001".into(),
            devices: vec![("first".into(), "First".into()), ("second".into(), "Second".into())],
            selected: Some(0),
            ..Default::default()
        });
        super::dispatch_ui("device-select", super::ui::Event::Change, r#"{"value":"1"}"#);
        super::STATE.with(|state| {
            let s = state.borrow();
            assert_eq!(s.selected, Some(1));
            assert_eq!(s.order_no, "0000000000000001");
        });
        super::dispatch_ui("device-select", super::ui::Event::Change, r#"{"value":"99"}"#);
        assert_eq!(super::STATE.with(|state| state.borrow().selected), Some(1));
        super::STATE.with(|state| {
            let mut s = state.borrow_mut();
            s.offline = Some(super::OfflineState::default());
            s.pending = Some(pending_at(super::Phase::Installing, None, false));
        });
        super::dispatch_ui("device-select", super::ui::Event::Change, r#"{"value":"0"}"#);
        super::STATE.with(|state| {
            let s = state.borrow();
            assert_eq!(s.selected, Some(1));
            assert!(s.pending.as_ref().unwrap().phase == super::Phase::Installing);
        });
        super::STATE.with(|state| state.borrow_mut().pending.as_mut().unwrap().phase = super::Phase::AwaitingLicense);
        super::dispatch_ui("device-select", super::ui::Event::Change, r#"{"value":"0"}"#);
        super::STATE.with(|state| {
            let s = state.borrow();
            assert_eq!(s.selected, Some(0));
            assert!(s.pending.is_none());
        });
    }

    #[test]
    fn offline_navigation_retains_license_until_reset() {
        super::STATE.with(|state| *state.borrow_mut() = super::State {
            offline: Some(super::OfflineState { license_input: "KV1.saved".into(), importing: true, ..Default::default() }),
            ..Default::default()
        });
        super::dispatch_ui("offline-request", super::ui::Event::Click, "{}");
        super::STATE.with(|state| {
            let s = state.borrow();
            let local = s.offline.as_ref().unwrap();
            assert!(!local.importing);
            assert_eq!(local.license_input, "KV1.saved");
        });
        super::dispatch_ui("offline-next", super::ui::Event::Click, "{}");
        assert!(super::STATE.with(|state| state.borrow().offline.as_ref().unwrap().importing));
        super::reset_order();
        super::STATE.with(|state| {
            let s = state.borrow();
            let local = s.offline.as_ref().unwrap();
            assert!(!local.importing && local.license_input.is_empty());
        });
    }
    #[test]
    fn keeps_an_order_number_embedded_in_an_input_event() {
        remember_order(r#"{"value":"订单 202609131234567890123456789"}"#);
        let stored = super::STATE.with(|state| state.borrow().order_no.clone());
        assert_eq!(stored, "202609131234567890123456789");
    }

    #[test]
    fn normalizes_an_order_number() {
        assert_eq!(
            normalize_order(" 202609131234567890123456789 ").unwrap(),
            "202609131234567890123456789"
        );
        assert!(normalize_order("123").is_err());
    }

    #[test]
    fn retries_hello_ten_times_before_giving_up() {
        super::STATE.with(|state| {
            let mut s = state.borrow_mut();
            s.handoff = Some(super::Handoff {
                server_origin: "https://kovela.komoridevs.icu".into(),
                route: super::Route::Order { handoff_token: "a".repeat(64) },
                product_id: "com.komoridev.billiard".into(),
                product_name: "口袋台球".into(),
            });
            s.pending = Some(super::Pending {
                id: "tick-target".into(),
                addr: "AA:BB:CC:DD".into(),
                offline: false,
                device_id: None,
                device_model: None,
                issued: None,
                ack: None,
                reported: false,
                phase: super::Phase::Hello,
                hello_tries: 0,
                install_retries: 0,
            });
        });
        assert!(super::hello_tick("other-pending").is_none());
        for _ in 0..10 {
            let plan = super::hello_tick("tick-target");
            assert!(matches!(plan, Some(Some(_))));
        }
        assert!(matches!(super::hello_tick("tick-target"), Some(None)));
        super::STATE.with(|state| {
            state.borrow_mut().pending.as_mut().unwrap().phase = super::Phase::Complete;
        });
        assert!(super::hello_tick("tick-target").is_none());
    }

    #[test]
    fn order_lookup_is_deferred_so_the_ui_can_paint_first() {
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                order_no: "202609131234567890123456789".into(),
                ..Default::default()
            };
        });
        // 查询要同步走网络（数秒），点击处理器只能把它交给定时事件，
        // 否则宿主画到的还是点击前的画面，用户以为卡住了。
        let follow = super::dispatch_ui("verify", super::ui::Event::Click, "");
        assert!(matches!(follow, super::UiFollow::Lookup));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(s.verifying);
            assert_eq!(s.message, "正在查询订单…");
        });

        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                order_no: "123".into(),
                ..Default::default()
            };
        });
        assert!(matches!(
            super::dispatch_ui("verify", super::ui::Event::Click, ""),
            super::UiFollow::None
        ));
        assert!(!super::STATE.with(|state| state.borrow().verifying));
    }

    #[test]
    fn activated_device_still_gets_a_new_license_for_edition_upgrades() {
        // 型号升级：手环已激活普通版，hello 回执带 activated:true 和当前型号。
        // 插件不能据此判定「已激活、无事可做」，必须照常签发并下发新的
        // 联机版许可证（服务端按升级规则把关）。设备回执的处理（on_device_message
        // 的 device 分支）从不读取 activated / edition；在线与离线只在记下设备码
        // 之后才分叉（在线去签发，离线等导入）。测试环境发不了网络请求（waki
        // 在本机目标上直接中止），所以用离线分支验证这段共用的判定。
        let mut pending = pending_at(super::Phase::Hello, None, false);
        pending.issued = None;
        pending.offline = true;
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                order_no: "0000000000000001".into(),
                offline: Some(super::OfflineState {
                    product_id: "com.komoridev.landlord".into(),
                    ..Default::default()
                }),
                pending: Some(pending),
                ..Default::default()
            };
        });
        let device = "a".repeat(64);
        let reply = json!({
            "v": 1,
            "id": "pending",
            "type": "device",
            "productId": "com.komoridev.landlord",
            "deviceId": device,
            "activated": true,
            "edition": "standard",
        })
        .to_string();
        let mut future = std::pin::pin!(super::on_device_message(&reply));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(matches!(Future::poll(future.as_mut(), &mut context), std::task::Poll::Ready(())));
        super::STATE.with(|state| {
            let s = state.borrow();
            let p = s.pending.as_ref().unwrap();
            assert_eq!(p.device_id.as_deref(), Some(device.as_str()));
            // 继续等待安装新许可证，而不是直接判定完成。
            assert!(p.phase == super::Phase::AwaitingLicense, "{}", s.message);
            assert!(p.ack.is_none());
        });
    }

    #[test]
    fn online_not_ready_receipt_keeps_waiting_instead_of_reporting_failure() {
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                handoff: Some(super::Handoff {
                    server_origin: "https://kovela.example.com".into(),
                    route: super::Route::Order { handoff_token: "c".repeat(64) },
                    product_id: "com.komoridev.billiard".into(),
                    product_name: "口袋台球".into(),
                }),
                pending: Some(pending_at(super::Phase::Installing, None, false)),
                ..Default::default()
            };
        });
        let receipt = json!({
            "v": 1,
            "id": "pending",
            "type": "activation-result",
            "licenseId": "license",
            "deviceId": "0816d5a8023c11",
            "success": false,
            "error": "NOT_READY",
        })
        .to_string();
        let mut future = std::pin::pin!(super::on_device_message(&receipt));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(matches!(
            Future::poll(future.as_mut(), &mut context),
            std::task::Poll::Ready(())
        ));
        // 手环说「还没准备好」只是还没轮到：插件按 12 秒一轮重发安装包。
        // 这既不能算成功，也不能算失败——算失败会联网上报并把用户推进
        // 「激活未完成」的重试步骤。
        super::STATE.with(|state| {
            let s = state.borrow();
            let p = s.pending.as_ref().unwrap();
            assert_eq!(p.ack, None);
            assert!(p.phase == super::Phase::Installing);
        });
    }

    #[test]
    fn account_click_starts_the_account_route_not_an_order_lookup() {
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                order_no: "202609131234567890123456789".into(),
                ..Default::default()
            };
        });
        // 「用 AstroBox 账号激活」不是回车查询：必须走账号路由。
        let follow = super::dispatch_ui("account", super::ui::Event::Click, "");
        assert!(matches!(follow, super::UiFollow::Account));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(s.verifying);
            assert_eq!(s.message, "正在读取 AstroBox 账号…（首次会请求授权）");
        });
    }

    /// 测试用的最小执行器：反复轮询直到完成（deadline 靠 yield 自唤醒推进）。
    fn block_on<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        loop {
            if let std::task::Poll::Ready(value) = Future::poll(future.as_mut(), &mut context) {
                return value;
            }
        }
    }

    #[test]
    fn account_lookup_deadline_unlocks_a_hung_host_call() {
        // 宿主账号接口永远不返回：截止时间一到就收场，而不是把界面锁死。
        let started = std::time::Instant::now();
        let result = block_on(super::account_lookup_with_deadline(
            std::future::pending(),
            std::time::Duration::from_millis(30),
        ));
        assert!(started.elapsed() >= std::time::Duration::from_millis(30));
        let error = result.err().expect("hung lookup must time out");
        assert!(error.contains("超时"), "{error}");

        // 正常返回的结果原样透传，不等截止时间。
        let started = std::time::Instant::now();
        let result = block_on(super::account_lookup_with_deadline(
            async { Err("账号服务暂时不可用".to_string()) },
            std::time::Duration::from_secs(20),
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert_eq!(result.err().as_deref(), Some("账号服务暂时不可用"));
    }

    #[test]
    fn issuance_host_id_prefers_the_cache_and_never_blocks_activation() {
        // 宿主调用卡住：截止时间一到就放弃，签发不带安装标识照常进行。
        assert_eq!(
            block_on(super::with_deadline(std::future::pending::<u8>(), std::time::Duration::from_millis(10))),
            None,
        );
        // 账号查询时已缓存过：直接用缓存，不再碰宿主。
        let host = format!("ab-install-{}", "1".repeat(32));
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State { host_id: Some(host.clone()), ..Default::default() };
        });
        assert_eq!(
            block_on(super::host_install_id_bounded(std::time::Duration::from_secs(3))),
            Some(host),
        );
        // 没有缓存且宿主拿不到：不带标识。
        super::STATE.with(|state| *state.borrow_mut() = super::State::default());
        assert_eq!(block_on(super::host_install_id_bounded(std::time::Duration::from_secs(3))), None);
    }

    #[test]
    fn account_lookup_timeout_unlocks_the_pending_attempt_and_drops_late_results() {
        super::STATE.with(|state| *state.borrow_mut() = super::State::default());
        let stale = super::queue_account_lookup();
        let generation = super::queue_account_lookup();
        // 上一代迟到的结果不影响这次尝试。
        super::finish_account_lookup(stale, Err("旧结果".into()));
        assert!(super::STATE.with(|state| state.borrow().verifying));
        // 当前这一代超时：解锁并给出能照做的提示。
        block_on(super::account_lookup_with_timeout_after(
            generation,
            std::future::pending(),
            std::time::Duration::from_millis(10),
        ));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(!s.verifying);
            assert!(s.message.contains("超时"), "{}", s.message);
        });
        // 超时之后同一代的迟到结果直接丢掉，不覆盖界面。
        super::finish_account_lookup(generation, Err("账号服务暂时不可用".into()));
        assert!(super::STATE.with(|state| state.borrow().message.contains("超时")));
        let next = super::queue_account_lookup();
        super::finish_account_lookup(next, Err("账号服务暂时不可用".into()));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(!s.verifying);
            assert_eq!(s.message, "账号服务暂时不可用");
        });
    }

    #[test]
    fn account_lookup_requires_the_same_user_and_a_usable_product() {
        let user = "a".repeat(32);
        let value = json!({
            "afdianUserId": user,
            "items": [{"productId":"com.komoridev.billiard","productName":"口袋台球","boundDeviceId":null}]
        });
        let offers = super::parse_account_products(&value, &user).unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].product_name, "口袋台球");
        assert!(matches!(offers[0].route, super::Route::Account { .. }));
        assert!(offers[0].bound_device_id.is_none());

        // 回执里的账号必须是请求的那个，否则可能是别人的权益。
        assert!(super::parse_account_products(&value, &"b".repeat(32)).is_err());
        // 空列表、非法商品 ID、重复商品都按异常处理。
        for items in [
            json!([]),
            json!([{"productId":"Bad","productName":"口袋台球"}]),
            json!([{"productId":"com.komoridev.billiard","productName":""}]),
        ] {
            let value = json!({"afdianUserId": user, "items": items});
            assert!(super::parse_account_products(&value, &user).is_err());
        }
        let duplicated = json!({
            "afdianUserId": user,
            "items": [
                {"productId":"com.komoridev.billiard","productName":"口袋台球"},
                {"productId":"com.komoridev.billiard","productName":"口袋台球"},
            ]
        });
        assert_eq!(super::parse_account_products(&duplicated, &user).unwrap().len(), 1);
    }

    fn pending_at(phase: super::Phase, ack: Option<bool>, reported: bool) -> super::Pending {
        super::Pending {
            id: "pending".into(),
            addr: "addr".into(),
            offline: false,
            device_id: None,
            device_model: None,
            issued: Some(super::Issued {
                license_id: "license".into(),
                license_token: "KV1.token".into(),
                receipt_token: Some("b".repeat(64)),
                product_id: "com.komoridev.billiard".into(),
                device_id: "0816d5a8023c11".into(),
            }),
            ack,
            reported,
            phase,
            hello_tries: 0,
            install_retries: 0,
        }
    }

    #[test]
    fn shows_the_binding_state_of_the_chosen_product() {
        let bound = super::Offer {
            product_id: "com.komoridev.billiard".into(),
            product_name: "口袋台球".into(),
            route: super::Route::Order { handoff_token: "token".into() },
            bound_device_id: Some("0816d5a8023c11".into()),
        };
        let unbound = super::Offer {
            bound_device_id: None,
            ..bound.clone()
        };
        // 商品由订单号带出，绑定状态也一并来自查询结果。
        assert_eq!(
            super::binding_note(std::slice::from_ref(&bound), "com.komoridev.billiard"),
            "已绑定 0816d5a8023c"
        );
        assert_eq!(
            super::binding_note(std::slice::from_ref(&unbound), "com.komoridev.billiard"),
            "尚未绑定"
        );
        assert_eq!(
            super::binding_note(std::slice::from_ref(&bound), "com.komoridev.other"),
            "尚未绑定"
        );
    }

    #[test]
    fn activation_steps_follow_the_phase() {
        let phases = [
            (super::Phase::Hello, 0),
            (super::Phase::Issuing, 1),
            (super::Phase::Installing, 2),
            (super::Phase::Reporting, 3),
            (super::Phase::Complete, 4),
        ];
        for (phase, expected) in phases {
            let pending = pending_at(phase, None, false);
            assert_eq!(super::activation_step(Some(&pending)), expected);
        }
        assert_eq!(super::activation_step(None), 4);
        // 重试回到最近失败的那一段：回执还没上报就重试上报，否则重发写入，
        // 许可证都没拿到时要从头握手，不能把没走过的段落标成已完成。
        let retry_report = pending_at(super::Phase::Retry, Some(true), false);
        assert_eq!(super::activation_step(Some(&retry_report)), 3);
        let retry_install = pending_at(super::Phase::Retry, Some(false), true);
        assert_eq!(super::activation_step(Some(&retry_install)), 2);
        let retry_connect = super::Pending {
            issued: None,
            ..pending_at(super::Phase::Retry, None, false)
        };
        assert_eq!(super::activation_step(Some(&retry_connect)), 0);
    }

    #[test]
    fn single_timeout_does_not_announce_an_outage() {
        super::STATE.with(|state| *state.borrow_mut() = super::State::default());
        super::update_service(Err(super::ServiceError::Network(super::net::NetError::Timeout)));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert_eq!(s.service_status, super::ServiceStatus::Unstable);
            assert!(!s.service_reason_visible);
        });
    }

    #[test]
    fn late_probe_timeout_cannot_override_successful_online_request() {
        super::STATE.with(|state| *state.borrow_mut() = super::State::default());
        super::update_service(Ok(()));
        let revision = super::STATE.with(|state| state.borrow().service_revision);
        super::update_service(Ok(()));
        super::finish_probe(revision, Err(super::ServiceError::Network(super::net::NetError::Timeout)));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert_eq!(s.service_status, super::ServiceStatus::Healthy);
            assert!(!s.service_reason_visible);
        });
    }

    #[test]
    fn service_probe_distinguishes_readiness_from_a_valid_http_response() {
        super::parse_service_config(200, br#"{"verificationEnabled":true}"#).unwrap();
        assert!(super::parse_service_config(200, br#"{"verificationEnabled":false}"#).is_err());
        assert!(super::parse_service_config(200, br#"{}"#).is_err());
        assert!(super::parse_service_config(200, b"<html>maintenance</html>").is_err());
    }

    #[test]
    fn service_probe_preserves_server_errors_and_reports_http_failures() {
        let body = serde_json::to_vec(&json!({
            "error": { "message": "商品目录配置不正确，请联系创作者。" }
        }))
        .unwrap();
        assert_eq!(
            super::parse_service_config(503, &body).unwrap_err(),
            "商品目录配置不正确，请联系创作者。".to_string()
        );
        assert_eq!(
            super::parse_service_config(502, b"Bad Gateway").unwrap_err(),
            "服务返回异常（HTTP 502）".to_string()
        );
        assert!(super::parse_service_config(200, &vec![b' '; 16_385]).is_err());
    }

    #[test]
    fn service_reason_can_toggle_while_busy_and_is_cleared_on_recovery() {
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                order_no: "202609131234567890123456789".into(),
                verifying: true,
                ..Default::default()
            };
        });
        super::update_service(Err(super::ServiceError::Server("爱发电服务暂时不可用".into())));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert_eq!(s.service_status, super::ServiceStatus::Unavailable);
            assert!(s.service_reason_visible);
            assert_eq!(s.service_reason, "爱发电服务暂时不可用");
            assert_eq!(s.order_no, "202609131234567890123456789");
            assert!(s.verifying);
        });
        super::dispatch_ui(super::SERVICE_STATUS_EVENT, super::ui::Event::Click, "");
        assert!(!super::STATE.with(|state| state.borrow().service_reason_visible));
        super::dispatch_ui(super::SERVICE_STATUS_EVENT, super::ui::Event::Click, "");
        assert!(super::STATE.with(|state| state.borrow().service_reason_visible));
        assert!(!super::update_service(Err(super::ServiceError::Server("爱发电服务暂时不可用".into()))));
        assert!(super::STATE.with(|state| state.borrow().service_reason_visible));
        super::update_service(Ok(()));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert_eq!(s.service_status, super::ServiceStatus::Healthy);
            assert!(s.service_reason.is_empty());
            assert!(!s.service_reason_visible);
        });
        super::dispatch_ui(super::SERVICE_STATUS_EVENT, super::ui::Event::Click, "");
        assert!(!super::STATE.with(|state| state.borrow().service_reason_visible));
    }

    #[test]
    fn offline_wait_does_not_probe_and_hello_uses_selected_product() {
        let pending = super::Pending {
            offline: true,
            issued: None,
            phase: super::Phase::Hello,
            ..pending_at(super::Phase::Hello, None, false)
        };
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                offline: Some(super::OfflineState { product_id: "com.komoridev.tankturmoil".into(), ..Default::default() }),
                pending: Some(pending),
                ..Default::default()
            };
        });
        assert_eq!(super::hello_tick("pending"), Some(Some(("addr".into(), "com.komoridev.tankturmoil".into()))));
        super::STATE.with(|state| state.borrow_mut().pending.as_mut().unwrap().phase = super::Phase::AwaitingLicense);
        assert!(!super::locked());
        assert!(!super::should_probe_service());
        assert!(super::hello_tick("pending").is_none());
    }

    #[test]
    fn offline_completion_requires_successful_matching_install_receipt() {
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                offline: Some(super::OfflineState::default()),
                pending: Some(super::Pending { offline: true, ..pending_at(super::Phase::Installing, None, false) }),
                ..Default::default()
            };
        });
        super::complete_offline("pending");
        assert!(super::STATE.with(|state| state.borrow().pending.as_ref().unwrap().phase == super::Phase::Installing));
        super::STATE.with(|state| state.borrow_mut().pending.as_mut().unwrap().ack = Some(true));
        super::complete_offline("another-request");
        assert!(super::STATE.with(|state| state.borrow().pending.as_ref().unwrap().phase == super::Phase::Installing));
        super::complete_offline("pending");
        assert!(super::STATE.with(|state| state.borrow().pending.as_ref().unwrap().phase == super::Phase::Complete));
    }

    #[test]
    fn activation_resolves_placeholder_from_target_only() {
        use futures_util::FutureExt;
        for (reported, name, expected) in [
            (Some("Vela ap"), "Xiaomi Smart Band 9 F4A5", Some("Xiaomi Smart Band 9")),
            (Some("Dev Product"), "小米手环9 NFC版 · 历史", Some("Xiaomi Smart Band 9 NFC")),
            (None, "小米手环9 陶瓷特别版", Some("Xiaomi Smart Band 9")),
            (Some("Vela AP"), "Alice 的手环", None),
            (Some("Band 11"), "小米手环9", Some("Band 11")),
        ] {
            let mut pending = pending_at(super::Phase::Hello, None, false);
            pending.offline = true;
            pending.issued = None;
            super::STATE.with(|state| *state.borrow_mut() = super::State {
                order_no: "0000000000000001".into(),
                offline: Some(super::OfflineState::default()),
                devices: vec![("other".into(), "小米手环10".into()), ("addr".into(), name.into())],
                pending: Some(pending),
                ..Default::default()
            });
            let reply = json!({"v":1,"id":"pending","type":"device","productId":"com.komoridev.billiard",
                "deviceId":"a".repeat(64),"deviceModel":reported}).to_string();
            super::on_device_message(&reply).now_or_never().unwrap();
            let request: serde_json::Value = serde_json::from_str(&super::offline_request().unwrap()).unwrap();
            assert_eq!(request["deviceModel"].as_str(), expected, "{reported:?} / {name}");
        }
    }

    #[test]
    fn offline_device_and_install_receipts_run_without_server_calls() {
        let mut pending = pending_at(super::Phase::Hello, None, false);
        pending.offline = true;
        pending.device_id = None;
        pending.issued = None;
        super::STATE.with(|state| {
            *state.borrow_mut() = super::State {
                order_no: "0000000000000001".into(),
                offline: Some(super::OfflineState::default()),
                pending: Some(pending),
                ..Default::default()
            };
        });
        let replay = |raw: &str| {
            let mut future = std::pin::pin!(super::on_device_message(raw));
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(matches!(Future::poll(future.as_mut(), &mut context), std::task::Poll::Ready(())));
        };
        let device = "a".repeat(64);
        replay(&json!({"v":1,"id":"pending","type":"device","productId":"com.komoridev.billiard","deviceId":device}).to_string());
        assert!(super::STATE.with(|state| state.borrow().pending.as_ref().unwrap().phase == super::Phase::AwaitingLicense));
        let request: serde_json::Value = serde_json::from_str(&super::offline_request().unwrap()).unwrap();
        assert_eq!(request["deviceId"], device);
        super::STATE.with(|state| state.borrow_mut().order_no.clear());
        assert_eq!(super::offline_request().unwrap(), device);
        super::STATE.with(|state| {
            let mut s = state.borrow_mut();
            let p = s.pending.as_mut().unwrap();
            p.phase = super::Phase::Installing;
            p.issued = Some(super::Issued { license_id: "offline-license-0001".into(), license_token: "KV1.token".into(), receipt_token: None, product_id: "com.komoridev.billiard".into(), device_id: device.clone() });
        });
        let mut reply = json!({"v":1,"id":"pending","type":"activation-result","licenseId":"offline-license-0001","deviceId":"b".repeat(64),"success":true});
        replay(&reply.to_string());
        assert!(super::STATE.with(|state| state.borrow().pending.as_ref().unwrap().phase == super::Phase::Installing));
        reply["deviceId"] = device.into();
        replay(&reply.to_string());
        assert!(super::STATE.with(|state| state.borrow().pending.as_ref().unwrap().phase == super::Phase::Complete));
    }

    #[test]
    fn service_failure_shows_details_and_keeps_them_collapsed_until_recovery() {
        super::STATE.with(|state| *state.borrow_mut() = super::State::default());
        super::update_service(Err(super::ServiceError::Server("maintenance".into())));
        assert!(super::STATE.with(|state| state.borrow().service_reason_visible));
        super::toggle_service_reason();
        super::update_service(Err(super::ServiceError::Server("still unavailable".into())));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(!s.service_reason_visible);
            assert_eq!(s.service_reason, "still unavailable");
        });
        super::update_service(Ok(()));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(!s.service_reason_visible);
            assert_eq!(s.service_reason, "");
            assert_eq!(s.service_status, super::ServiceStatus::Healthy);
        });
        super::update_service(Err(super::ServiceError::Server("new outage".into())));
        assert!(super::STATE.with(|state| state.borrow().service_reason_visible));
        super::dispatch_ui("offline-activate", super::ui::Event::Click, "");
        assert!(super::STATE.with(|state| state.borrow().offline.is_some()));
        assert!(!super::should_probe_service());
    }

    #[test]
    fn offline_menu_never_interrupts_license_installation() {
        super::STATE.with(|state| *state.borrow_mut() = super::State {
            pending: Some(pending_at(super::Phase::Installing, None, false)),
            ..Default::default()
        });
        super::update_service(Err(super::ServiceError::Network(super::net::NetError::Connect)));
        super::dispatch_ui("offline-activate", super::ui::Event::Click, "");
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(s.offline.is_none());
            assert!(s.pending.as_ref().unwrap().phase == super::Phase::Installing);
        });
    }

    #[test]
    fn offline_transition_preserves_order_product_and_handshake() {
        let mut pending = pending_at(super::Phase::Retry, None, false);
        pending.device_id = Some("a".repeat(64));
        pending.issued = None;
        super::STATE.with(|state| *state.borrow_mut() = super::State {
            order_no: "0000000000000001".into(),
            handoff: Some(super::Handoff { server_origin: "https://kovela.example.com".into(), route: super::Route::Order { handoff_token: "c".repeat(64) }, product_id: "com.komoridev.tankturmoil".into(), product_name: "Tank Turmoil".into() }),
            pending: Some(pending), selected: Some(0),
            ..Default::default()
        });
        super::enter_offline();
        let request: serde_json::Value = serde_json::from_str(&super::offline_request().unwrap()).unwrap();
        assert_eq!(request["orderNo"], "0000000000000001");
        assert_eq!(request["productId"], "com.komoridev.tankturmoil");
        assert_eq!(request["deviceId"], "a".repeat(64));
        super::STATE.with(|state| {
            let s = state.borrow();
            let p = s.pending.as_ref().unwrap();
            assert!(p.offline && p.phase == super::Phase::AwaitingLicense);
            assert_eq!(s.selected, Some(0));
        });
    }

    #[test]
    fn offline_transition_keeps_confirmed_license_complete_without_receipt_token() {
        let mut pending = pending_at(super::Phase::Retry, Some(true), false);
        pending.device_id = Some("a".repeat(64));
        super::STATE.with(|state| *state.borrow_mut() = super::State { pending: Some(pending), ..Default::default() });
        super::enter_offline();
        super::STATE.with(|state| {
            let s = state.borrow();
            let p = s.pending.as_ref().unwrap();
            assert!(p.offline && p.phase == super::Phase::Complete && p.reported);
            assert!(p.issued.as_ref().unwrap().receipt_token.is_none());
            assert_eq!(s.offline.as_ref().unwrap().license_input, p.issued.as_ref().unwrap().license_token);
        });
    }

    #[test]
    fn ios_hint_toggles_while_busy_and_never_starts_a_lookup() {
        super::STATE.with(|state| *state.borrow_mut() = super::State {
            order_no: "202609131234567890123456789".into(),
            ..Default::default()
        });
        // 第一屏上未知的点击会被当成回车查询：说明开关必须在那之前拦下。
        let follow = super::dispatch_ui(super::IOS_HINT_EVENT, super::ui::Event::Click, "");
        assert!(matches!(follow, super::UiFollow::None));
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(s.ios_hint_open && !s.verifying);
        });
        super::STATE.with(|state| state.borrow_mut().pending = Some(pending_at(super::Phase::Installing, None, false)));
        super::dispatch_ui(super::IOS_HINT_EVENT, super::ui::Event::Click, "");
        super::STATE.with(|state| {
            let s = state.borrow();
            assert!(!s.ios_hint_open);
            assert!(s.pending.as_ref().unwrap().phase == super::Phase::Installing);
        });
    }

    #[test]
    fn going_back_clears_the_previous_screen_message() {
        super::STATE.with(|state| *state.borrow_mut() = super::State::default());
        super::fail("连接超时");
        assert_eq!(super::STATE.with(|state| state.borrow().tone), super::theme::Tone::Error);
        super::dispatch_ui("cancel", super::ui::Event::Click, "");
        assert!(super::STATE.with(|state| state.borrow().message.is_empty()));
    }

    #[test]
    fn device_labels_separate_history_devices() {
        assert_eq!(super::device_label("AA", "Band 9"), ("Band 9".to_string(), true));
        assert_eq!(super::device_label("AA", "Band 9 · 历史"), ("Band 9".to_string(), false));
        assert_eq!(super::device_label("AA", "  "), ("AA".to_string(), true));
    }

    #[test]
    fn progress_tone_only_spins_while_work_is_running() {
        use super::theme::Tone;
        assert_eq!(super::banner_tone(Tone::Progress, false), Tone::Info);
        assert_eq!(super::banner_tone(Tone::Progress, true), Tone::Progress);
        assert_eq!(super::banner_tone(Tone::Error, false), Tone::Error);
    }

    #[test]
    fn five_badge_clicks_require_continuity_and_never_interrupt_installing() {
        let start = std::time::Instant::now();
        super::STATE.with(|state| *state.borrow_mut() = super::State::default());
        for index in 0..4 { assert!(!super::status_shortcut(start + std::time::Duration::from_millis(index * 100))); }
        assert!(!super::STATE.with(|state| state.borrow().offline.is_some()));
        assert!(super::status_shortcut(start + std::time::Duration::from_millis(400)));
        assert!(!super::status_shortcut(start + std::time::Duration::from_secs(3)));
        for index in 1..4 { assert!(!super::status_shortcut(start + std::time::Duration::from_secs(3) + std::time::Duration::from_millis(index * 100))); }
        super::dispatch_ui("order-input", super::ui::Event::Input, "0000000000000001");
        assert!(!super::status_shortcut(start + std::time::Duration::from_millis(3400)));
        super::STATE.with(|state| state.borrow_mut().pending = Some(pending_at(super::Phase::Installing, None, false)));
        for index in 0..5 { assert!(!super::status_shortcut(start + std::time::Duration::from_secs(4) + std::time::Duration::from_millis(index * 100))); }
        assert!(!super::STATE.with(|state| state.borrow().offline.is_some()));
    }
}
