//! 激活流程由后端独占。页面可以随时关闭或重连，凭证不随快照离开这里。
use crate::astrobox::psys_host_v4::{clipboard, device, dialog, thirdpartyapp, timer};
use crate::device::{register as host_register_recv, send as host_send};
use crate::{identity, net, offline, rank, web};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cell::RefCell, time::{Duration, Instant}};
use uuid::Uuid;

mod rpc;
mod jobs;
#[cfg(test)]
mod tests;

pub(crate) use rpc::{request, snapshot};
pub(crate) use jobs::{device_changed, init, on_timer};
use jobs::Task;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Tone {
    #[default]
    Info,
    Progress,
    Success,
    Error,
}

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
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issued {
    license_id: String,
    license_token: String,
    receipt_token: Option<String>,
    product_id: String,
    device_id: String,
}
#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Hello,
    AwaitingLicense,
    Issuing,
    Installing,
    Reporting,
    Retry,
    Complete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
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
    task: Option<Task>,
    order_no: String,
    offers: Vec<Offer>,
    handoff: Option<Handoff>,
    offline: Option<OfflineState>,
    devices: Vec<(String, String)>,
    selected: Option<usize>,
    pending: Option<Pending>,
    message: String,
    /// 横幅语气：错误、进行中、成功或普通提示。
    tone: Tone,
    device_note: String,
    scan_gen: u32,
    scan_tries: u32,
    scanning: bool,
    /// 宿主安装标识读一次就够（它属于同一份安装），避免每次重试都再要一次权限。
    host_id: Option<String>,
    service_status: ServiceStatus,
    notices: Vec<Notice>,
    service_reason: String,
    /// 服务探测独立运行，不锁住订单流程。排队和执行中的探测共享一个代次。
    probe_id: u32,
    probe_queued: bool,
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
/// 账号查询的总等待上限。它必须在同一个异步任务内竞速，不能另排一个 timer
/// 事件——宿主账号接口卡住时，后续事件也可能暂时进不来。
const ACCOUNT_TIMEOUT: Duration = Duration::from_secs(20);
/// 签发前读宿主安装标识的等待上限：它只用于限流，等不到就不带，别拖住激活。
const HOST_ID_TIMEOUT: Duration = Duration::from_secs(3);

/// 宿主错误原文附在提示后面的最大字数：卡片放得下，截图反馈也够定位。
const HOST_ERROR_LIMIT: usize = 80;

/// 宿主接口返回 `result<_, string>`：把原文压成一行、截断后附在面向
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
pub(crate) fn server_origin() -> &'static str {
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

// 允许把含「订单号：」等前后缀的购买信息直接粘贴进来。
fn order_input(input: &str) -> Result<String, String> {
    if input.len() > 4096 { return Err("订单内容过长".into()); }
    let digits: String = input.chars().filter(char::is_ascii_digit).collect();
    if (16..=32).contains(&digits.len()) { return Ok(digits); }
    normalize_order(input)
}

fn progress() {
    web::changed("activation.progress");
}

impl State {
    fn locked(&self) -> bool {
        self.task.as_ref().is_some_and(Task::active) || self.pending.as_ref().is_some_and(|p| {
            !matches!(p.phase, Phase::AwaitingLicense | Phase::Retry | Phase::Complete)
        })
    }

    fn package(&self) -> Option<&str> {
        if let Some(local) = &self.offline { return Some(&local.product_id); }
        self.handoff.as_ref().map(|item| item.product_id.as_str())
    }
}

fn locked() -> bool {
    STATE.with(|state| state.borrow().locked())
}

// 设备端快应用可能还在启动，hello 每条 tick 重发一次，约 20 秒后放弃。
fn hello_tick(id: &str) -> Option<Option<(String, String)>> {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        let p = s.pending.as_mut()?;
        if p.phase != Phase::Hello || p.id != id {
            return None;
        }
        if p.hello_tries >= 10 {
            return Some(None);
        }
        p.hello_tries += 1;
        let addr = p.addr.clone();
        let package = s.package()?.to_owned();
        Some(Some((addr, package)))
    })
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
        let keep_device = s.handoff.as_ref().is_none_or(|h| h.product_id == product_id);
        s.handoff = None;
        s.offers.clear();
        if let Some(p) = s.pending.as_mut().filter(|p| keep_device && p.device_id.is_some()) {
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
        s.task = None;
        let importing = !license_input.trim().is_empty();
        s.offline = Some(OfflineState { product_id, license_input, importing });
        s.status_clicks = 0;
        s.last_status_click = None;
        s.service_reason_visible = false;
        s.message = if s.pending.as_ref().is_some_and(|p| p.phase == Phase::Complete) {
            "激活成功，许可证已保存在手环".into()
        } else { String::new() };
        s.tone = Tone::Success;
    });
}

fn return_online() {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.offline = None;
        s.task = None;
        s.pending = None;
        s.handoff = None;
        s.offers.clear();
        s.message.clear();
        s.service_reason_visible = s.service_status == ServiceStatus::Unavailable;
    });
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
        Ok(()) if device_only => notify("设备码已复制，请到官网兑换授权", Tone::Success),
        Ok(()) => notify("申请已复制，粘贴到爱发电私信发给创作者即可", Tone::Success),
        Err(error) => show(with_detail("复制失败，请手动复制", Some(&error))),
    }
}

// 剪贴板和文件只进入本次任务的后端状态，不把内容推送给网页。
fn accept_license(text: String) {
    if let Err(error) = offline::parse_license(&text) {
        show(error);
        return;
    }
    STATE.with(|state| {
        if let Some(local) = state.borrow_mut().offline.as_mut() {
            local.license_input = text;
        }
    });
    notify("已载入许可证，请确认应用和设备后导入", Tone::Success);
}

async fn paste_offline_license() {
    match clipboard::read_text().await {
        Ok(text) => accept_license(text),
        Err(error) => show(with_detail("无法读取剪贴板，请手动粘贴许可证", Some(&error))),
    }
}

async fn load_offline_license() {
    let config = dialog::PickConfig { read: true, copy_to: None };
    let filter = dialog::FilterConfig { multiple: false, extensions: vec!["json".into(), "txt".into()], default_directory: String::new(), default_file_name: String::new() };
    accept_license_file(dialog::pick_file(config, filter).await);
}

fn accept_license_file(result: Result<dialog::PickResult, String>) {
    match result {
        Ok(file) if file.name.is_empty() => notify("已取消选择文件", Tone::Info),
        Ok(file) if file.data.is_empty() => show("许可证文件为空"),
        Ok(file) if file.data.len() > 8192 => show("许可证文件过长"),
        Ok(file) => match String::from_utf8(file.data) {
            Ok(text) => accept_license(text),
            Err(_) => show("许可证文件不是 UTF-8 文本"),
        },
        Err(error) => show(with_detail("无法读取许可证文件", Some(&error))),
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
fn device_label(fallback: &str, name: &str) -> (String, bool) {
    let label = if name.trim().is_empty() { fallback } else { name };
    match label.strip_suffix(" · 历史") {
        Some(base) => (base.to_string(), false),
        None => (label.to_string(), true),
    }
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

fn fail(message: impl Into<String>) {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.message = message.into();
        s.tone = Tone::Error;
        if let Some(p) = s.pending.as_mut() {
            p.phase = Phase::Retry;
        }
    });
}
fn set_phase(id: &str, phase: Phase, message: &str) -> bool {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        if let Some(p) = s.pending.as_mut() {
            if p.id == id {
                p.phase = phase;
                s.message = message.into();
                s.tone = Tone::Progress;
                return true;
            }
        }
        false
    })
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

/// 激活过程的四段动作，和 `Phase` 一一对应。
const ACTIVATION_STEPS: usize = 4;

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
        Some(Phase::Complete) | None => ACTIVATION_STEPS,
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

#[derive(Debug, Deserialize, PartialEq, Serialize)]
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
    const PATH: &str = concat!("/api/config?plugin=", env!("CARGO_PKG_VERSION"));
    let reply = net::send(
        waki::Method::Get,
        server_origin(),
        PATH,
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

fn finish_probe(revision: u32, result: Result<Vec<Notice>, ServiceError>) {
    let current = STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.service_probe_running = false;
        s.service_revision == revision
    });
    let result = result.map(|notices| STATE.with(|state| state.borrow_mut().notices = notices));
    if current && should_probe_service() {
        update_service(result);
    }
    progress();
}

fn should_probe_service() -> bool {
    !STATE.with(|state| state.borrow().offline.is_some()) && !locked()
}
/// 显示一条错误。流程里绝大多数直接显示的消息都是失败原因。
fn show(message: impl Into<String>) {
    notify(message, Tone::Error);
}
fn notify(message: impl Into<String>, tone: Tone) {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.message = message.into();
        s.tone = tone;
    });
}

fn reset_order() {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.offers.clear();
        s.handoff = None;
        s.pending = None;
        s.selected = None;
        s.task = None;
        s.message.clear();
        if let Some(local) = s.offline.as_mut() { local.license_input.clear(); local.importing = false; }
    });
}
fn confirm_offer(index: usize) {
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
        s.tone = Tone::Info;
    });
}

async fn order_lookup_result() -> Result<Vec<Offer>, String> {
    let body = STATE.with(|state| json!({"orderNo": state.borrow().order_no}));
    let value = post::<Value>(server_origin(), "/api/orders/lookup", body)
        .await
        .map_err(|error| if error.contains("接口不存在") { "查询暂不可用，请稍后再试".into() } else { error })?;
    parse_offers(&value)
}

// 只有当前任务能接管流程；订单查询与账号查询共用商品选择和设备扫描。
fn finish_lookup(id: &str, result: Result<Vec<Offer>, String>) {
    let current = STATE.with(|state| state.borrow().task.as_ref().is_some_and(|task| task.running(id)));
    if !current { return; }
    let mut offers = match result {
        Ok(offers) => offers,
        Err(error) => { show(error); return; }
    };
    // 西瓜自定义是插件内权益，手环许可证那条路不处理它。
    let order = offers.first().is_some_and(|item| matches!(item.route, Route::Order { .. }));
    offers.retain(|offer| offer.product_id != "com.komoridev.watermelon");
    if offers.is_empty() {
        if order {
            notify("合成大西瓜自定义图片已迁移，请使用「合成大西瓜自定义工具」插件并验证当前爱发电账号", Tone::Info);
        } else {
            show("这个爱发电账号没有可激活的应用，请核对购买记录或改用订单号激活");
        }
        return;
    }
    let single = offers.len() == 1;
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.offers = offers;
        s.message.clear();
    });
    if single { confirm_offer(0); }
    jobs::begin_scan();
}

/// 让授权与截止时间在同一任务里竞速，超时后取消原调用，不再应用迟到结果。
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
pub(crate) async fn with_deadline<F: Future>(work: F, timeout: Duration) -> Option<F::Output> {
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
pub(crate) async fn host_install_id_bounded(timeout: Duration) -> Option<String> {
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
    progress();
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
    jobs::arm_retry("install", 12_000, pending.install_retries);
}

async fn start_activation() {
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
            let mut retry = p;
            retry.ack = None;
            retry.reported = false;
            retry.install_retries = 0;
            STATE.with(|state| state.borrow_mut().pending = Some(retry.clone()));
            send_install(retry).await;
            return;
        }
    }
    let selection = STATE.with(|state| {
        let mut s = state.borrow_mut();
        let (product_id, product_name) = target(&s)?;
        let is_offline = s.offline.is_some();
        let addr = s.devices.get(s.selected?)?.0.clone();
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
        s.tone = Tone::Progress;
        s.host_error = None;
        Some((product_id, product_name, addr, id))
    });
    let Some((product_id, product_name, addr, id)) = selection else {
        fail("未检测到设备：请在 AstroBox 中连接手环，然后点「刷新设备」");
        return;
    };
    progress();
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
    jobs::arm_retry("hello", 2_000, 0);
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
    progress();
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
                    "激活成功！感谢您的支持"
                } else {
                    "激活未完成，请查看手环提示后重试"
                }
                .into();
                s.tone = if success { Tone::Success } else { Tone::Error };
            });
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
        s.tone = Tone::Success;
    });
}

pub(crate) async fn on_device_message(addr: &str, package: &str, raw: &str) {
    if raw.len() > 4096 { return; }
    let Ok(message) = serde_json::from_str::<Value>(raw) else { return; };
    if message["v"] != 1 || message.get("ar").is_some() { return; }
    let Some(pending) = STATE.with(|state| {
        let s = state.borrow();
        let p = s.pending.as_ref()?;
        if !crate::device::same_address(&p.addr, addr) || s.package() != Some(package) || message["id"] != p.id { return None; }
        match (message["type"].as_str(), p.phase) {
            (Some("device"), Phase::Hello) => {}
            (Some("activation-result"), Phase::Installing | Phase::Retry) => {
                let issued = p.issued.as_ref()?;
                if message["licenseId"] != issued.license_id || message["deviceId"] != issued.device_id {
                    return None;
                }
                // 不重复上报相同回执；延迟到达的成功回执仍可以纠正先前的失败。
                if p.ack == Some(true) || (p.ack == Some(false) && message["success"] != true) {
                    return None;
                }
                if p.phase == Phase::Retry && s.locked() { return None; }
            }
            _ => return None,
        }
        Some(p.clone())
    }) else { return; };
    if with_deadline(handle_message(pending, message), Duration::from_secs(45)).await.is_none() {
        fail("设备处理超时，请保持手环连接并重试");
    }
    jobs::settle();
}

async fn handle_message(pending: Pending, message: Value) {
    if pending.phase == Phase::Hello {
        let Some(id) = message
            .get("deviceId")
            .and_then(Value::as_str)
            .filter(|id| is_hex(id))
        else {
            fail("设备未提供有效标识，请检查权限");
            return;
        };
        if !STATE.with(|state| state.borrow().package() == message["productId"].as_str()) {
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
            STATE.with(|state| state.borrow_mut().tone = Tone::Success);
            let has_license = STATE.with(|state| state.borrow().offline.as_ref().is_some_and(|local| local.importing && !local.license_input.trim().is_empty()));
            if has_license { import_offline_license().await; }
            return;
        }
        let Some(handoff) = handoff else {
            return;
        };
        set_phase(
            &pending.id,
            Phase::Issuing,
            "正在为该设备签发许可证…",
        );
        progress();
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
    } else {
        let Some(success) = message["success"].as_bool() else { return; };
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
            p.ack = Some(success);
            p.reported = false;
            Some(p.clone())
        });
        if let Some(p) = updated {
            report(p).await;
        }
    }
}

