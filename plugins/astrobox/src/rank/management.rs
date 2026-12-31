//! Only the account-scoped management key is portable. Never export the seed,
//! session token, account id, or the installation identifier.
use super::{Backend, SessionMode, Tone, api, backend, confirm, dialog, notify, session, store, with};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Backup {
    version: u8,
    scope: String,
    player: String,
    owner_key: String,
}

fn decode(bytes: &[u8], scope: &str, player: &str) -> Result<String, String> {
    if bytes.len() > 1024 { return Err("不是有效的排行榜备份".into()); }
    let item: Backup = serde_json::from_slice(bytes).map_err(|_| "无法读取排行榜备份")?;
    if item.version != 1 || item.scope != scope || item.player != player {
        return Err("备份与当前账号、玩家或服务地址不匹配".into());
    }
    if item.owner_key.len() != 64 || !item.owner_key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("管理凭据格式不正确".into());
    }
    Ok(item.owner_key)
}

fn filter() -> dialog::FilterConfig {
    dialog::FilterConfig {
        multiple: false,
        extensions: vec!["json".into()],
        default_directory: String::new(),
        default_file_name: "Kovela-rank-backup.json".into(),
    }
}

async fn save(backup: Backup) -> Result<(), String> {
    let data = serde_json::to_vec(&backup).map_err(|_| "无法生成备份")?;
    let file = dialog::save_file_start(filter()).await.map_err(|_| "未选择备份位置")?;
    if dialog::save_file_write_chunk(file.session_id, data).await.is_err() {
        dialog::save_file_abort(file.session_id).await;
        return Err("备份写入失败".into());
    }
    dialog::save_file_finish(file.session_id).await.map_err(|_| "备份保存失败".into())
}

async fn run(export: bool) -> Result<(), String> {
    let service = backend();
    let Backend::Remote(base) = &service else { return Err("本地模式无需备份管理凭据".into()) };
    let active = session(None, SessionMode::Reuse).await.map_err(|e| e.message)?;
    let profile = with(|s| s.profile.clone()).ok_or("请先登录 AstroBox")?;
    if active.server != *base || active.account != store::account_key(&profile.source, &profile.id) {
        return Err("账号或服务已切换，请重试".into());
    }
    let scope = store::scope(base, &profile.source, &profile.id);
    let key = if export {
        if !active.can_manage { return Err("请从管理终端备份".into()); }
        store::owner_key(base, &profile.source, &profile.id).ok_or("未找到管理凭据")?
    } else {
        let config = dialog::PickConfig { read: true, copy_to: None };
        let file = dialog::pick_file(config, filter()).await.map_err(|_| "未选取备份文件")?;
        if file.data.is_empty() { return Ok(()); }
        decode(&file.data, &scope, &active.player.id)?
    };
    service.verify_key(&active.token, &profile, &key).await.map_err(|e| e.message)?;
    if !with(|s| s.settings.consent && s.settings.server == *base && s.settings.session.as_ref() == Some(&active)) {
        return Err("账号或服务已切换，请重试".into());
    }
    if export {
        save(Backup {version: 1, scope, player: active.player.id, owner_key: key}).await?;
        notify("管理凭据已备份，请妥善保管，切勿分享", Tone::Success);
    } else {
        if !store::save_restored_key(&scope, &key) { return Err("无法保存管理凭据".into()); }
        with(|s| s.settings.session = None);
        let restored = session(None, SessionMode::Renew).await.map_err(|e| e.message)?;
        if !restored.can_manage || restored.player.id != active.player.id { return Err("未能恢复管理权限".into()); }
        notify("已恢复本账号的排行榜管理权限", Tone::Success);
        super::enqueue(super::Job::Board);
    }
    Ok(())
}

pub(super) async fn handle(export: bool) {
    if export && !confirm("备份排行榜管理凭据", "此文件包含未加密的管理密钥，可用于修改资料、读取云进度或删除成绩。请保存到私人安全位置，不要发送给他人。", "选择位置").await { return; }
    if let Err(message) = run(export).await { notify(message, Tone::Error); }
}

pub(super) enum Pairing { Request, Approve, Reset }

fn pairing_code(input: &str) -> Result<String, String> {
    let code: String = input.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    if code.len() != 10 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("请输入新设备显示的 10 位配对码".into());
    }
    Ok(code.to_ascii_uppercase())
}

fn pairing_error(error: api::ApiError) -> String {
    match error.status {
        404 => "服务暂不支持配对，请使用管理凭据备份文件".into(),
        401 => "登录已失效，请刷新排行榜后重试".into(),
        _ => error.message,
    }
}

async fn run_pairing(action: Pairing) -> Result<(), String> {
    let player = with(|s| s.settings.session.as_ref().map(|v| v.player.id.clone())).ok_or("请刷新排行榜")?;
    let request = matches!(action, Pairing::Request);
    let code = match action {
        Pairing::Request => None,
        Pairing::Approve => {
            let input = dialog::show_dialog(dialog::DialogType::Input, dialog::DialogStyle::Website, dialog::DialogInfo {
                title: "授权新设备".into(),
                content: "只输入你自己新设备上显示的配对码。不要输入他人发来的码。".into(),
                buttons: vec![
                    dialog::DialogButton { id: "cancel".into(), primary: false, content: "取消".into() },
                    dialog::DialogButton { id: "next".into(), primary: true, content: "下一步".into() },
                ],
            }).await;
            if input.clicked_btn_id != "next" { return Ok(()); }
            let code = pairing_code(&input.input_result)?;
            let warning = format!("请核对新设备上的配对码：{} {}。授权后，对方可以读取云进度、修改资料和删除全部排行榜数据。", &code[..5], &code[5..]);
            if !confirm("确认是你的设备？", &warning, "确认授权").await { return Ok(()); }
            Some(code)
        }
        Pairing::Reset => {
            if !confirm("撤销全部配对？", "已配对设备及其凭据备份将失去管理权限，待确认的配对码也会失效。原管理凭据和云端数据不受影响。", "撤销配对").await { return Ok(()); }
            None
        }
    };
    // The account can change while either native dialog is open. A requesting
    // device needs a fresh session so even a pre-pairing install has key proof.
    let mode = if request { SessionMode::Refresh } else { SessionMode::Reuse };
    let saved = session(None, mode).await.map_err(|e| e.message)?;
    if saved.server != store::OFFICIAL_SERVER || saved.player.id != player {
        return Err("账号或服务已切换，请刷新后重试".into());
    }
    if request {
        if saved.can_manage {
            notify("本机已获得管理权限", Tone::Success);
            return Ok(());
        }
        let code = pairing_code(&api::pairing_code(&saved.token).await.map_err(pairing_error)?)?;
        with(|s| s.pairing_code = Some((code, super::now_ms() + 300_000)));
        notify("请在原管理设备上输入下方配对码", Tone::Info);
        return Ok(());
    }
    if !saved.can_manage || saved.paired { return Err("请使用原管理设备".into()); }
    let profile = with(|s| s.profile.clone()).ok_or("请先登录 AstroBox")?;
    let key = store::owner_key(&saved.server, &profile.source, &profile.id).ok_or("未找到管理凭据")?;
    api::authorize_device(&saved.token, &profile, &key, code.as_deref()).await.map_err(pairing_error)?;
    notify(if code.is_some() { "授权成功，请在新设备上刷新管理权限" } else { "已撤销全部配对" }, Tone::Success);
    Ok(())
}

pub(super) async fn pair(action: Pairing) {
    if let Err(message) = run_pairing(action).await { notify(message, Tone::Error); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accept_grouped_codes_but_never_truncate_or_substitute_characters() {
        assert_eq!(pairing_code(" 0a12b-34C5D ").unwrap(), "0A12B34C5D");
        for bad in ["", "01 234", "01234567890", "O123456789", "01234567中", "<0123456789>"] {
            assert!(pairing_code(bad).is_err());
        }
    }

    #[test]
    fn backup_must_match_server_account_and_player() {
        let scope = store::scope("https://rank.example", "host", "1");
        let key = "e".repeat(64);
        let file = serde_json::to_vec(&Backup {version:1,scope:scope.clone(), player:"player".into(), owner_key:key.clone()}).unwrap();
        assert_eq!(decode(&file,&scope,"player").unwrap(),key);
        assert!(decode(&file,&scope,"different").is_err());
        assert!(decode(&file,&store::scope("https://other", "host", "1"),"player").is_err());
        assert!(decode(&file,&store::scope("https://rank.example", "host", "2"),"player").is_err());
        assert!(decode(b"{}",&scope,"player").is_err());
    }
}
