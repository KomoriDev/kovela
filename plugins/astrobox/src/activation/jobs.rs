//! RPC 只登记任务。任务号隔离重试轮次，手环/服务器的 requestId 则跨重试保留。
use super::*;

#[derive(Clone, Copy, PartialEq, Serialize)]
pub(super) enum Job {
    #[serde(rename = "activation.lookupOrder")]
    Order,
    #[serde(rename = "activation.lookupAccount")]
    Account,
    #[serde(rename = "activation.start")]
    Activate,
    #[serde(rename = "offline.generate")]
    Generate,
    #[serde(rename = "offline.copy")]
    Copy,
    #[serde(rename = "offline.paste")]
    Paste,
    #[serde(rename = "offline.file")]
    File,
    #[serde(rename = "offline.import")]
    Import,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Status { Queued, Running, Succeeded, Failed }

#[derive(Serialize)]
pub(super) struct Task {
    id: String,
    method: Job,
    status: Status,
}

impl Task {
    pub(super) fn active(&self) -> bool {
        matches!(self.status, Status::Queued | Status::Running)
    }

    pub(super) fn running(&self, id: &str) -> bool {
        self.id == id && self.status == Status::Running
    }
}

pub(super) fn prepare(method: Job) -> String {
    let id = Uuid::new_v4().to_string();
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.task = Some(Task { id: id.clone(), method, status: Status::Queued });
        s.message = match method {
            Job::Order => "正在查询订单…",
            Job::Account => "正在读取 AstroBox 账号…（首次会请求授权）",
            Job::Activate | Job::Generate => "正在连接手环…",
            Job::Import => "正在导入许可证…",
            Job::Copy => "正在复制…",
            Job::Paste => "正在读取剪贴板…",
            Job::File => "请选择许可证文件…",
        }.into();
        s.tone = Tone::Progress;
    });
    id
}

pub(super) fn queue(method: Job) -> Value {
    let id = prepare(method);
    timer::set_timeout(1, &format!("task:{id}"));
    json!({"taskId": id, "status": "queued"})
}

pub(super) fn claim(id: &str) -> Option<Job> {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        let task = s.task.as_mut()?;
        if task.id != id || task.status != Status::Queued { return None; }
        task.status = Status::Running;
        Some(task.method)
    })
}

// 发送成功不是激活成功：只在无需再等手环回包时收尾。
pub(super) fn settle() {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        let phase = s.pending.as_ref().map(|p| p.phase);
        if matches!(phase, Some(Phase::Hello | Phase::Issuing | Phase::Installing | Phase::Reporting)) { return; }
        let failed = s.tone == Tone::Error;
        if let Some(task) = s.task.as_mut() {
            if task.status == Status::Running || (task.status == Status::Failed && phase == Some(Phase::Complete)) {
                task.status = if failed { Status::Failed } else { Status::Succeeded };
            }
        }
    });
    progress();
}

async fn run(id: &str, method: Job) {
    match method {
        Job::Order => finish_lookup(id, order_lookup_result().await),
        Job::Account => finish_lookup(id, account_lookup_with_deadline(account_lookup_result(), ACCOUNT_TIMEOUT).await),
        Job::Activate | Job::Generate => start_activation().await,
        Job::Import => import_offline_license().await,
        Job::Copy => copy_offline_request().await,
        Job::Paste => paste_offline_license().await,
        Job::File => load_offline_license().await,
    }
}

pub(super) fn arm_retry(kind: &str, delay: u64, attempt: u32) {
    STATE.with(|state| {
        if let Some(task) = &state.borrow().task {
            timer::set_timeout(delay, &format!("{kind}:{}:{attempt}", task.id));
        }
    });
}

async fn retry_hello(id: &str, attempt: u32) {
    match hello_tick(id) {
        Some(Some((addr, package))) => {
            let registered = host_register_recv(&addr, &package).await;
            let message = json!({"v":1,"id":id,"type":"hello"}).to_string();
            let sent = host_send(&addr, &package, &message).await;
            remember_host_error(&[&registered, &sent]);
            arm_retry("hello", 2_000, attempt + 1);
        }
        Some(None) => fail(with_detail("连接超时，请在手环应用里点重试，或重新打开应用后再试", host_error().as_deref())),
        None => {}
    }
}

async fn retry(kind: &str, body: &str) -> bool {
    let Some((task_id, count)) = body.split_once(':') else { return false; };
    let Ok(count) = count.parse::<u32>() else { return false; };
    let Some(pending) = STATE.with(|state| {
        let mut s = state.borrow_mut();
        if !s.task.as_ref()?.running(task_id) { return None; }
        let p = s.pending.as_mut()?;
        match (kind, p.phase) {
            ("hello", Phase::Hello) if count == p.hello_tries => {}
            ("install", Phase::Installing) if count == p.install_retries => p.install_retries += 1,
            _ => return None,
        }
        Some(p.clone())
    }) else { return false; };
    if kind == "hello" {
        retry_hello(&pending.id, count).await;
    } else if count < 4 {
        // 手环在落盘前还要读指纹，给它 4 次重发、共约 60 秒的回执窗口。
        send_install(pending).await;
    } else {
        fail(with_detail("等待设备响应超时，请保持应用打开后重试，本次尚未激活成功", host_error().as_deref()));
    }
    true
}

const SERVICE_CHECK: &str = "service-check";

pub(crate) fn init() {
    timer::set_interval(60_000, SERVICE_CHECK);
    check_soon();
}

pub(super) fn check_soon() -> u32 {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        if !s.probe_queued && !s.service_probe_running {
            s.probe_id = s.probe_id.wrapping_add(1);
            s.probe_queued = true;
            timer::set_timeout(1, &format!("probe:{}", s.probe_id));
        }
        s.probe_id
    })
}

fn probe(id: u32) {
    let Some(revision) = STATE.with(|state| {
        let mut s = state.borrow_mut();
        if !s.probe_queued || s.probe_id != id { return None; }
        s.probe_queued = false;
        if s.offline.is_some() || s.locked() { return None; }
        s.service_probe_running = true;
        Some(s.service_revision)
    }) else { return; };
    // 服务检测不能堵住账号和订单查询。
    drop(wit_bindgen::spawn_local(async move { finish_probe(revision, check_service().await); }));
}

async fn execute(id: &str, method: Job) {
    let limit = if method == Job::File { 180 } else { 30 };
    if with_deadline(run(id, method), Duration::from_secs(limit)).await.is_none() {
        if matches!(method, Job::Generate | Job::Activate | Job::Import) {
            fail("设备处理超时，请保持应用打开并重试");
        } else {
            show("操作超时，请检查授权和连接后重试");
        }
    }
    settle();
}

pub(crate) async fn on_timer(body: &str) {
    if body == SERVICE_CHECK {
        if should_probe_service() { check_soon(); progress(); }
        return;
    }
    let Some((kind, rest)) = body.split_once(':') else { return; };
    match kind {
        "probe" => {
            if let Ok(id) = rest.parse() { probe(id); }
        }
        "task" => {
            let Some(method) = claim(rest) else { return; };
            progress();
            // 文件选择和账号授权可能耗时很久。手环命令则保持事件顺序，
            // 避免注册与发送之间先处理到回包或断开事件。
            if matches!(method, Job::Generate | Job::Activate | Job::Import) {
                execute(rest, method).await;
            } else {
                let id = rest.to_owned();
                drop(wit_bindgen::spawn_local(async move { execute(&id, method).await; }));
            }
        }
        "hello" | "install" => {
            match with_deadline(retry(kind, rest), Duration::from_secs(20)).await {
                Some(false) => return,
                Some(true) => {}
                None => fail("设备通信超时，请保持手环连接并重试"),
            }
            settle();
        }
        "scan" => {
            if let Ok(generation) = rest.parse::<u32>() { scan(generation).await; }
        }
        _ => {}
    }
}

// 只在用户进入需要设备的步骤后请求权限；扫描独立于激活任务。
pub(super) fn begin_scan() {
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        if s.pending.is_some() { return; }
        s.scan_tries = 0;
        schedule_scan(&mut s, 1);
    });
}

fn schedule_scan(s: &mut State, delay: u64) {
    s.scan_gen = s.scan_gen.wrapping_add(1);
    s.scanning = true;
    timer::set_timeout(delay, &format!("scan:{}", s.scan_gen));
}

async fn read_devices() -> (Vec<(String, String)>, String) {
    let mut devices: Vec<_> = device::get_connected_device_list().await.into_iter()
        .map(|item| (item.addr, item.name)).collect();
    if !devices.is_empty() {
        let note = format!("已连接 {} 台手环", devices.len());
        return (devices, note);
    }
    for item in device::get_device_list().await {
        if devices.iter().any(|(addr, _)| addr == &item.addr) { continue; }
        let name = if item.name.trim().is_empty() { "未命名手环" } else { item.name.trim() };
        let label = format!("{name} · 历史");
        devices.push((item.addr, label));
    }
    let note = if devices.is_empty() {
        "未检测到已连接手环，请检查连接和设备授权".into()
    } else {
        format!("仅找到 {} 台历史设备，当前没有已连接手环", devices.len())
    };
    (devices, note)
}

async fn scan(generation: u32) {
    let current = STATE.with(|state| {
        let mut s = state.borrow_mut();
        if s.scan_gen != generation || !s.scanning { return false; }
        s.scan_tries += 1;
        true
    });
    if !current { return; }
    let (devices, note) = with_deadline(read_devices(), Duration::from_secs(12)).await
        .unwrap_or_else(|| (Vec::new(), "读取设备超时，请确认设备访问授权".into()));
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        if s.scan_gen != generation { return; }
        s.scanning = false;
        if s.pending.is_some() { return; }
        s.selected = s.selected.and_then(|index| s.devices.get(index))
            .and_then(|(addr, _)| devices.iter().position(|(candidate, _)| candidate == addr))
            .or_else(|| (!devices.is_empty()).then_some(0));
        s.devices = devices;
        s.device_note = note;
        if s.devices.is_empty() && s.scan_tries < 6 { schedule_scan(&mut s, 2_500); }
    });
    progress();
}

pub(crate) fn device_changed(addr: &str, connected: bool) {
    let disconnected = STATE.with(|state| {
        let s = state.borrow();
        !connected && s.pending.as_ref().is_some_and(|p| crate::device::same_address(&p.addr, addr) && matches!(p.phase, Phase::Hello | Phase::Installing))
    });
    if disconnected {
        fail("手环已断开连接，请重新连接后重试");
        settle();
    } else if STATE.with(|state| {
        let s = state.borrow();
        !s.locked() && s.pending.is_none() && (s.offline.is_some() || s.handoff.is_some() || !s.offers.is_empty())
    }) {
        begin_scan();
        progress();
    }
}
