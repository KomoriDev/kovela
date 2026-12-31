//! 页面只得到渲染所需的字段，不能指定任意包名、设备地址或网址。
use super::*;
use jobs::Job;

fn banner_tone(tone: Tone, working: bool) -> Tone {
    if tone == Tone::Progress && !working { Tone::Info } else { tone }
}

fn offline_snapshot(s: &State, local: &OfflineState) -> Value {
    let products: Vec<_> = offline::PRODUCTS.iter().map(|(id, name)| {
        json!({"productId": id, "productName": name})
    }).collect();
    let device_name = s.pending.as_ref()
        .and_then(|p| s.devices.iter().find(|(addr, _)| *addr == p.addr))
        .map(|(_, name)| device_label("当前手环", name).0);
    json!({
        "productId": local.product_id,
        "products": products,
        "importing": local.importing,
        "hasLicense": !local.license_input.trim().is_empty(),
        "request": offline_request().ok(),
        "deviceName": device_name,
    })
}

pub(crate) fn snapshot() -> Value {
    STATE.with(|state| {
        let s = state.borrow();
        let locked = s.locked();
        let notices: Vec<_> = s.notices.iter().filter(|notice| {
            notice.product.is_empty() || s.offers.iter().any(|item| item.product_id == notice.product)
        }).collect();
        let devices: Vec<_> = s.devices.iter().map(|(_, name)| {
            let (label, connected) = device_label("未命名手环", name);
            json!({"name": label, "history": !connected})
        }).collect();
        let source = s.offers.first().map(|offer| match offer.route {
            Route::Order { .. } => "order",
            Route::Account { .. } => "account",
        });
        let offers: Vec<_> = s.offers.iter().map(|offer| json!({
            "productId": offer.product_id,
            "productName": offer.product_name,
            "binding": binding_text(offer.bound_device_id.as_deref()),
        })).collect();
        json!({
            "locked": locked,
            "task": s.task,
            "orderNo": s.order_no,
            "message": s.message,
            "tone": banner_tone(s.tone, locked),
            "service": {
                "status": s.service_status,
                "checking": s.probe_queued || s.service_probe_running,
                "probeId": s.probe_id,
                "reason": s.service_reason,
                "visible": s.service_reason_visible,
                "notices": notices,
            },
            "devices": devices,
            "selected": s.selected,
            "scanId": s.scan_gen,
            "scanning": s.scanning,
            "deviceNote": s.device_note,
            "source": source,
            "offers": offers,
            "productId": s.handoff.as_ref().map(|offer| &offer.product_id),
            "phase": s.pending.as_ref().map(|p| p.phase),
            "step": activation_step(s.pending.as_ref()),
            "offline": s.offline.as_ref().map(|local| offline_snapshot(&s, local)),
        })
    })
}

fn open_link(target: &str) -> Result<(), String> {
    match target {
        "purchase" => dialog::open_url("https://afdian.com/a/komoridev"),
        "community" => dialog::open_url("https://qm.qq.com/q/JQRdtQcPIc"),
        "website" => dialog::open_url(server_origin()),
        "redeem" => dialog::open_url(&format!("{}/redeem", server_origin())),
        _ => return Err("不支持的链接".into()),
    }
    Ok(())
}

fn select_device(payload: &Value) -> Result<(), String> {
    let index = payload["index"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("请选择手环")?;
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        if s.scanning || payload["scanId"].as_u64() != Some(u64::from(s.scan_gen)) || index >= s.devices.len() {
            return Err("设备列表已更新，请重新选择".into());
        }
        if s.offline.is_none() && s.pending.is_some() { return Err("请先重新开始激活".into()); }
        if s.selected != Some(index) {
            s.selected = Some(index);
            s.pending = None;
            s.message.clear();
        }
        Ok(())
    })
}

fn require_device() -> Result<(), String> {
    STATE.with(|state| {
        let s = state.borrow();
        if s.pending.is_some() { return Ok(()); }
        if s.scanning { return Err("正在读取设备，请稍后再试".into()); }
        if !s.selected.and_then(|i| s.devices.get(i)).is_some_and(|(addr, name)| device_label(addr, name).1) {
            return Err("请先在 AstroBox 中连接并选择手环".into());
        }
        Ok(())
    })
}

fn offline_order(value: &Value) -> Result<String, String> {
    let text = value.as_str().ok_or("请填写订单号，兑换码用户请留空")?;
    if text.trim().is_empty() { return Ok(String::new()); }
    order_input(text)
}

fn online_request(method: &str, payload: &Value) -> Result<Value, String> {
    let choosing = STATE.with(|state| state.borrow().offers.is_empty());
    match method {
        "service.check" => {
            return Ok(json!({"probeId": jobs::check_soon(), "checking": true}));
        }
        "activation.lookupOrder" if choosing => {
            let order = order_input(payload["orderNo"].as_str().ok_or("请输入订单号")?)?;
            STATE.with(|state| state.borrow_mut().order_no = order);
            return Ok(jobs::queue(Job::Order));
        }
        "activation.lookupAccount" if choosing => return Ok(jobs::queue(Job::Account)),
        "activation.select" => {
            let index = STATE.with(|state| {
                let s = state.borrow();
                if s.handoff.is_some() { return None; }
                s.offers.iter().position(|offer| payload["productId"] == offer.product_id)
            }).ok_or("请从查询结果中选择应用")?;
            confirm_offer(index);
            jobs::begin_scan();
        }
        "activation.start" => {
            if !STATE.with(|state| {
                let s = state.borrow();
                s.handoff.is_some() && s.pending.as_ref().is_none_or(|p| p.phase == Phase::Retry)
            }) { return Err("请先验证购买并选择应用".into()); }
            require_device()?;
            return Ok(jobs::queue(Job::Activate));
        }
        "offline.enter" => {
            if let Some(value) = payload.get("orderNo") {
                let order = offline_order(value)?;
                STATE.with(|state| state.borrow_mut().order_no = order);
            }
            enter_offline();
            jobs::begin_scan();
        }
        _ => return Err("当前不能执行此操作".into()),
    }
    Ok(Value::Null)
}

fn offline_request_action(method: &str, payload: &Value) -> Result<Value, String> {
    let importing = STATE.with(|state| state.borrow().offline.as_ref().is_some_and(|local| local.importing));
    match method {
        "offline.leave" => {
            return_online();
            jobs::check_soon();
        }
        "offline.select" => {
            let product = payload["productId"].as_str().filter(|id| offline::product_name(id).is_some()).ok_or("请选择应用")?;
            STATE.with(|state| {
                let mut s = state.borrow_mut();
                let local = s.offline.as_mut().unwrap();
                if local.product_id != product {
                    local.product_id = product.to_owned();
                    local.license_input.clear();
                    s.pending = None;
                    s.message.clear();
                }
            });
        }
        "offline.next" | "offline.back" => STATE.with(|state| {
            let mut s = state.borrow_mut();
            s.offline.as_mut().unwrap().importing = method == "offline.next";
            s.message.clear();
        }),
        "offline.generate" if !importing => {
            let order = offline_order(&payload["orderNo"])?;
            if STATE.with(|state| state.borrow().pending.as_ref().is_some_and(|p| p.device_id.is_some())) {
                return Err("已读取设备码，如需更换手环请重新开始".into());
            }
            require_device()?;
            STATE.with(|state| {
                let mut s = state.borrow_mut();
                s.pending = None;
                s.order_no = order;
            });
            return Ok(jobs::queue(Job::Generate));
        }
        "offline.copy" => {
            offline_request()?;
            return Ok(jobs::queue(Job::Copy));
        }
        "offline.paste" if importing => return Ok(jobs::queue(Job::Paste)),
        "offline.file" if importing => return Ok(jobs::queue(Job::File)),
        "offline.import" if importing => {
            require_device()?;
            let license = payload.get("license").map(|v| v.as_str().ok_or("请粘贴许可证内容")).transpose()?.unwrap_or("");
            if license.len() > 8192 { return Err("许可证内容过长".into()); }
            STATE.with(|state| {
                let mut s = state.borrow_mut();
                let local = s.offline.as_mut().unwrap();
                if !license.is_empty() { local.license_input = license.to_owned(); }
                if local.license_input.trim().is_empty() { return Err("请先载入或粘贴许可证"); }
                Ok(())
            })?;
            return Ok(jobs::queue(Job::Import));
        }
        _ => return Err("当前不能执行此操作".into()),
    }
    Ok(Value::Null)
}

pub(crate) fn request(method: &str, payload: Value) -> Result<Value, String> {
    if method == "service.toggle" {
        if status_shortcut(Instant::now()) {
            enter_offline();
            jobs::begin_scan();
        } else {
            toggle_service_reason();
        }
        progress();
        return Ok(Value::Null);
    }
    STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.status_clicks = 0;
        s.last_status_click = None;
    });
    if method == "activation.openLink" {
        open_link(payload["target"].as_str().ok_or("请选择链接")?)?;
        return Ok(Value::Null);
    }
    if locked() { return Err("操作进行中，请稍候".into()); }
    let offline = STATE.with(|state| state.borrow().offline.is_some());
    let result = match method {
        "activation.reset" => {
            reset_order();
            if offline { jobs::begin_scan(); }
            Value::Null
        }
        "devices.list" => {
            STATE.with(|state| {
                let mut s = state.borrow_mut();
                if s.scanning { return Err("正在读取设备，请稍后再试"); }
                if let Some(p) = &s.pending {
                    if !p.offline || p.phase != Phase::Retry || p.device_id.is_some() {
                        return Err("请在设备选择页刷新手环");
                    }
                    // 离线握手失败、尚未绑定目标时，仍允许刷新并改选设备。
                    s.pending = None;
                    s.message.clear();
                }
                Ok(())
            })?;
            jobs::begin_scan();
            STATE.with(|state| json!({"scanId": state.borrow().scan_gen, "status": "queued"}))
        }
        "devices.select" => { select_device(&payload)?; Value::Null }
        "offline.leave" if offline => offline_request_action(method, &payload)?,
        _ if offline && STATE.with(|state| state.borrow().pending.as_ref().is_some_and(|p| p.phase == Phase::Complete)) => {
            return Err("已完成激活，若需再次激活请重新开始".into());
        }
        _ if offline => offline_request_action(method, &payload)?,
        _ => online_request(method, &payload)?,
    };
    progress();
    Ok(result)
}
