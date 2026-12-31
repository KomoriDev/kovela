//! AstroBox 宿主标识与账号资料（`astrobox:psys-host-v4/account`、`/os`）。
//!
//! 绑定信息用于查找订单或展示徽章，不作为管理权限凭据。仅明确的未绑定状态允许清除关联。
//!
//! 宿主导入在宿主目标上不存在，所以单元测试里这些函数是空操作。

/// 宿主导入在宿主目标上不存在：单元测试里换成下面的空实现。
#[cfg(not(test))]
mod host {
    use crate::astrobox::psys_host_v4::{account, os};
    use super::afdian_binding;

    /// 宿主已登录账号里绑定的爱发电账号 ID（32 位十六进制，小写）。
    ///
    /// 未登录、未绑定、绑定查询失败都给明确原因：绑定查询失败时宿主把该项标成
    /// `unavailable`，此时不能退回「未绑定」的结论，否则用户会被引导去做无用的重绑。
    pub(crate) async fn afdian_user_id() -> Result<String, String> {
        let profile = account::get_current()
            .await?
            .ok_or("请先登录 AstroBox，并在账号设置中绑定爱发电")?;
        afdian_binding(profile.bindings)?.ok_or_else(|| "请在 AstroBox 账号设置中绑定爱发电账号".into())
    }

    /// 运行 AstroBox 的这一份安装的标识（`ab-install-<32 位十六进制>`）。
    ///
    /// 不是硬件序列号，也不从 MAC、IMEI 派生；只用来把激活记录归到同一份安装，
    /// 供创作者排查同一安装反复激活不同账号这类情况。拿不到或格式异常就不上报。
    pub(crate) async fn host_device_id() -> Option<String> {
        let value = os::device_id().await.ok()?;
        let value = value.trim().to_ascii_lowercase();
        let hex = value.strip_prefix("ab-install-")?;
        if hex.len() != 32 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        Some(value)
    }
}

#[cfg(not(test))]
pub(crate) use host::{afdian_user_id, host_device_id};

pub(crate) fn afdian_binding(bindings: Vec<crate::astrobox::psys_host_v4::account::Binding>) -> Result<Option<String>, String> {
    use crate::astrobox::psys_host_v4::account::BindingStatus;
    let binding = bindings.into_iter().find(|b| b.provider == "afdian")
        .ok_or("账号没有爱发电绑定资料")?;
    let id = match binding.status {
        BindingStatus::Linked => binding.id.ok_or("爱发电绑定资料缺少账号 ID")?,
        BindingStatus::Unlinked => return Ok(None),
        BindingStatus::Unavailable => return Err("暂时无法确认爱发电绑定，请检查网络后重试".into()),
    };
    if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("爱发电账号 ID 格式无效".into());
    }
    Ok(Some(id.to_ascii_lowercase()))
}

/// 单元测试里不碰宿主导入：返回一个明确的未配置结论即可。
#[cfg(test)]
pub(crate) async fn afdian_user_id() -> Result<String, String> {
    Err("账号资料接口不可用".into())
}

#[cfg(test)]
pub(crate) async fn host_device_id() -> Option<String> {
    None
}
