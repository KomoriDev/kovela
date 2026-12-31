use super::{normalize_order, parse_offers, request, snapshot, jobs};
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
    request("devices.select", json!({"index":1,"scanId":0})).unwrap();
    super::STATE.with(|state| {
        let s = state.borrow();
        assert_eq!(s.selected, Some(1));
        assert_eq!(s.order_no, "0000000000000001");
    });
    assert!(request("devices.select", json!({"index":99,"scanId":0})).is_err());
    assert!(request("devices.select", json!({"index":0,"scanId":4})).is_err());
    assert_eq!(super::STATE.with(|state| state.borrow().selected), Some(1));
    super::STATE.with(|state| {
        let mut s = state.borrow_mut();
        s.offline = Some(super::OfflineState::default());
        s.pending = Some(pending_at(super::Phase::Installing, None, false));
    });
    assert!(request("devices.select", json!({"index":0,"scanId":0})).is_err());
    super::STATE.with(|state| {
        let s = state.borrow();
        assert_eq!(s.selected, Some(1));
        assert!(s.pending.as_ref().unwrap().phase == super::Phase::Installing);
    });
    super::STATE.with(|state| state.borrow_mut().pending.as_mut().unwrap().phase = super::Phase::AwaitingLicense);
    request("devices.select", json!({"index":0,"scanId":0})).unwrap();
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
    request("offline.back", json!(null)).unwrap();
    super::STATE.with(|state| {
        let s = state.borrow();
        let local = s.offline.as_ref().unwrap();
        assert!(!local.importing);
        assert_eq!(local.license_input, "KV1.saved");
    });
    request("offline.next", json!(null)).unwrap();
    assert!(super::STATE.with(|state| state.borrow().offline.as_ref().unwrap().importing));
    super::reset_order();
    super::STATE.with(|state| {
        let s = state.borrow();
        let local = s.offline.as_ref().unwrap();
        assert!(!local.importing && local.license_input.is_empty());
    });
}

#[test]
fn accepts_pasted_order_text() {
    assert_eq!(super::order_input("订单 202609131234567890123456789").unwrap(), "202609131234567890123456789");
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
fn order_lookup_is_deferred_and_cannot_be_replayed() {
    super::STATE.with(|state| *state.borrow_mut() = super::State::default());
    assert!(request("activation.lookupOrder", json!({"orderNo":"123"})).is_err());
    assert!(!super::locked());
    let id = jobs::prepare(jobs::Job::Order);
    let queued = snapshot();
    assert_eq!(queued["task"]["status"], "queued");
    assert_eq!(queued["task"]["method"], "activation.lookupOrder");
    assert_eq!(queued["message"], "正在查询订单…");
    assert!(request("activation.lookupAccount", json!(null)).is_err());
    assert!(jobs::claim("stale").is_none());
    assert!(matches!(jobs::claim(&id), Some(jobs::Job::Order)));
    assert!(jobs::claim(&id).is_none());
    assert!(request("activation.reset", json!(null)).is_err());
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
    let mut future = std::pin::pin!(super::on_device_message("addr", "com.komoridev.landlord", &reply));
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
    let mut future = std::pin::pin!(super::on_device_message("addr", "com.komoridev.billiard", &receipt));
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
    let generation = jobs::prepare(jobs::Job::Account);
    assert_eq!(snapshot()["task"]["method"], "activation.lookupAccount");
    assert!(matches!(jobs::claim(&generation), Some(jobs::Job::Account)));
    super::finish_lookup("stale", Err("旧结果".into()));
    assert_eq!(snapshot()["message"], "正在读取 AstroBox 账号…（首次会请求授权）");
    let result = block_on(super::account_lookup_with_deadline(
        std::future::pending(), std::time::Duration::from_millis(10),
    ));
    super::finish_lookup(&generation, result);
    jobs::settle();
    assert!(!super::locked());
    assert_eq!(snapshot()["task"]["status"], "failed");
    super::finish_lookup(&generation, Err("账号服务暂时不可用".into()));
    assert!(super::STATE.with(|state| state.borrow().message.contains("超时")));
    let next = jobs::prepare(jobs::Job::Account);
    jobs::claim(&next).unwrap();
    super::finish_lookup(&next, Err("账号服务暂时不可用".into()));
    jobs::settle();
    assert!(!super::locked());
    assert_eq!(snapshot()["message"], "账号服务暂时不可用");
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
fn snapshot_shows_binding_and_relevant_announcements_but_never_credentials() {
    let mut offers = parse_offers(&json!({"items":[
        {"productId":"com.komoridev.billiard","productName":"口袋台球","handoffToken":"c".repeat(64),"boundDeviceId":"a".repeat(64)},
        {"productId":"com.komoridev.landlord","productName":"斗地主","handoffToken":"d".repeat(64)},
    ]})).unwrap();
    offers[1].route = super::Route::Account { afdian_user_id: "private-user".into() };
    super::STATE.with(|state| *state.borrow_mut() = super::State {
        host_id: Some("private-install".into()),
        offers,
        notices: ["", "com.komoridev.landlord", "other"].into_iter().map(|product| super::Notice {
            product: product.into(), title: "公告".into(), category: "提醒".into(), content: "内容".into(),
        }).collect(),
        pending: Some(pending_at(super::Phase::Installing, None, false)),
        ..Default::default()
    });
    let online = snapshot();
    assert_eq!(online["offers"][0]["binding"], "已绑定 aaaaaaaaaaaa");
    assert_eq!(online["offers"][1]["binding"], "尚未绑定");
    assert_eq!(online["service"]["notices"].as_array().unwrap().len(), 2);
    assert_eq!(online["service"]["notices"][1]["product"], "com.komoridev.landlord");
    let wire = online.to_string();
    for secret in ["private-user", "private-install", "KV1.token", &"a".repeat(64), &"b".repeat(64), &"c".repeat(64)] {
        assert!(!wire.contains(secret));
    }
    super::STATE.with(|state| *state.borrow_mut() = super::State {
        offline: Some(super::OfflineState { license_input: "KV1.secret".into(), ..Default::default() }),
        ..Default::default()
    });
    let local = snapshot();
    assert_eq!(local["offline"]["hasLicense"], true);
    assert!(!local.to_string().contains("KV1.secret"));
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
            ..Default::default()
        };
    });
    jobs::prepare(jobs::Job::Order);
    super::update_service(Err(super::ServiceError::Server("爱发电服务暂时不可用".into())));
    super::STATE.with(|state| {
        let s = state.borrow();
        assert_eq!(s.service_status, super::ServiceStatus::Unavailable);
        assert!(s.service_reason_visible);
        assert_eq!(s.service_reason, "爱发电服务暂时不可用");
        assert_eq!(s.order_no, "202609131234567890123456789");
        assert!(s.locked());
    });
    request("service.toggle", json!(null)).unwrap();
    assert!(!super::STATE.with(|state| state.borrow().service_reason_visible));
    request("service.toggle", json!(null)).unwrap();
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
    request("service.toggle", json!(null)).unwrap();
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
        super::on_device_message("addr", "com.komoridev.billiard", &reply).now_or_never().unwrap();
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
        let mut future = std::pin::pin!(super::on_device_message("addr", "com.komoridev.billiard", raw));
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
    let text = reply.to_string();
    block_on(super::on_device_message("other", "com.komoridev.billiard", &text));
    block_on(super::on_device_message("addr", "com.komoridev.landlord", &text));
    assert_eq!(snapshot()["phase"], "installing");
    replay(&text);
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
    super::enter_offline();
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
    assert!(request("offline.enter", json!(null)).is_err());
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
fn going_back_clears_the_previous_screen_message() {
    super::STATE.with(|state| *state.borrow_mut() = super::State::default());
    super::fail("连接超时");
    assert_eq!(super::STATE.with(|state| state.borrow().tone), super::Tone::Error);
    request("activation.reset", json!(null)).unwrap();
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
    super::STATE.with(|state| *state.borrow_mut() = super::State {
        tone: super::Tone::Progress,
        ..Default::default()
    });
    assert_eq!(snapshot()["tone"], "info");
    jobs::prepare(jobs::Job::Account);
    assert_eq!(snapshot()["tone"], "progress");
    super::show("请求失败");
    assert_eq!(snapshot()["tone"], "error");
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
    request("activation.reset", json!(null)).unwrap();
    assert!(!super::status_shortcut(start + std::time::Duration::from_millis(3400)));
    super::STATE.with(|state| state.borrow_mut().pending = Some(pending_at(super::Phase::Installing, None, false)));
    for index in 0..5 { assert!(!super::status_shortcut(start + std::time::Duration::from_secs(4) + std::time::Duration::from_millis(index * 100))); }
    assert!(!super::STATE.with(|state| state.borrow().offline.is_some()));
}
