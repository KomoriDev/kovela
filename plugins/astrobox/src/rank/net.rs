//! 不阻塞插件实例的 HTTP 请求（wasi:http 0.2，用 waki 带的绑定）。
//!
//! waki 的 `send()` 等网络时调用同步的 `pollable.block()`，期间整个插件实例
//! 都被占住，宿主送不进点击和互联消息。这里改成轮询 `ready()`，没就绪就
//! `yield` 把执行权交还宿主，并给整次请求一个总截止时间。

use std::time::{Duration, Instant};
use waki::bindings::wasi::{
    http::{
        outgoing_handler,
        types::{Fields, Method, OutgoingBody, OutgoingRequest, RequestOptions, Scheme},
    },
    io::{poll::Pollable, streams::StreamError},
};

/// 响应体上限：业务 JSON 与 96 像素头像都远小于它。
const MAX_BODY: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

#[derive(Debug, PartialEq)]
pub enum NetError {
    /// 地址不合法。
    BadUrl,
    /// 没连上，或宿主拒绝了请求。
    Connect,
    /// 总截止时间到了还没收完。
    Timeout,
    /// 连上了但响应没读完整，或超过上限。
    Body,
}

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// 服务地址拆成 (是否 https, authority, 路径前缀)。
/// `https://rank.example.com/v1/` → (true, "rank.example.com", "/v1")
pub fn split_base(base: &str) -> Option<(bool, String, String)> {
    let base = base.trim();
    let (https, rest) = if let Some(rest) = base.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = base.strip_prefix("http://") {
        (false, rest)
    } else {
        return None;
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, ""),
    };
    if authority.is_empty()
        || authority.contains(['@', '?', '#', ' '])
        || path.contains(['?', '#', ' '])
    {
        return None;
    }
    Some((https, authority.to_string(), path.trim_end_matches('/').to_string()))
}

async fn ready(pollable: &Pollable, deadline: Instant) -> Result<(), NetError> {
    while !pollable.ready() {
        if Instant::now() >= deadline {
            return Err(NetError::Timeout);
        }
        wit_bindgen::yield_async().await;
    }
    Ok(())
}

/// 发一个请求。`path` 以 `/` 开头，可以带查询串，会拼在服务地址的路径前缀后面。
pub async fn send(
    verb: Verb,
    base: &str,
    path: &str,
    headers: &[(&str, String)],
    body: Option<&[u8]>,
    total_timeout: Duration,
) -> Result<Reply, NetError> {
    let deadline = Instant::now() + total_timeout;
    let (https, authority, prefix) = split_base(base).ok_or(NetError::BadUrl)?;
    let mut list: Vec<(String, Vec<u8>)> = headers
        .iter()
        .map(|(name, value)| (name.to_string(), value.as_bytes().to_vec()))
        .collect();
    list.push(("User-Agent".into(), concat!("KovelaRank-Plugin/", env!("CARGO_PKG_VERSION")).as_bytes().to_vec()));
    if body.is_some() {
        list.push(("Content-Type".into(), b"application/json".to_vec()));
    }
    let fields = Fields::from_list(&list).map_err(|_| NetError::Connect)?;
    let request = OutgoingRequest::new(fields);
    let method = match verb {
        Verb::Get => Method::Get,
        Verb::Post => Method::Post,
        Verb::Put => Method::Put,
        Verb::Patch => Method::Patch,
        Verb::Delete => Method::Delete,
    };
    request.set_method(&method).map_err(|()| NetError::Connect)?;
    let scheme = if https { Scheme::Https } else { Scheme::Http };
    request.set_scheme(Some(&scheme)).map_err(|()| NetError::Connect)?;
    request.set_authority(Some(&authority)).map_err(|()| NetError::Connect)?;
    request
        .set_path_with_query(Some(&format!("{prefix}{path}")))
        .map_err(|()| NetError::BadUrl)?;
    let outgoing = request.body().map_err(|()| NetError::Connect)?;

    let options = RequestOptions::new();
    let nanos = |value: Duration| value.as_nanos().min(u64::MAX as u128) as u64;
    // 宿主不支持某个超时项时会返回错误：忽略即可，总截止时间兜底。
    let _ = options.set_connect_timeout(Some(nanos(Duration::from_secs(8).min(total_timeout))));
    let _ = options.set_first_byte_timeout(Some(nanos(total_timeout)));
    let _ = options.set_between_bytes_timeout(Some(nanos(total_timeout)));
    let pending = outgoing_handler::handle(request, Some(options)).map_err(|_| NetError::Connect)?;

    if let Some(mut data) = body {
        let stream = outgoing.write().map_err(|()| NetError::Connect)?;
        {
            let pollable = stream.subscribe();
            while !data.is_empty() {
                ready(&pollable, deadline).await?;
                let permit = stream.check_write().map_err(|_| NetError::Connect)? as usize;
                if permit == 0 {
                    continue;
                }
                let (chunk, rest) = data.split_at(permit.min(data.len()));
                stream.write(chunk).map_err(|_| NetError::Connect)?;
                data = rest;
            }
            stream.flush().map_err(|_| NetError::Connect)?;
            ready(&pollable, deadline).await?;
            stream.check_write().map_err(|_| NetError::Connect)?;
        }
        drop(stream);
    }
    OutgoingBody::finish(outgoing, None).map_err(|_| NetError::Connect)?;

    {
        let pollable = pending.subscribe();
        ready(&pollable, deadline).await?;
    }
    let response = match pending.get() {
        Some(Ok(Ok(response))) => response,
        _ => return Err(NetError::Connect),
    };
    drop(pending);
    let status = response.status();
    let incoming = response.consume().map_err(|()| NetError::Body)?;
    let mut bytes = Vec::new();
    {
        let stream = incoming.stream().map_err(|()| NetError::Body)?;
        {
            let pollable = stream.subscribe();
            loop {
                match stream.read(16 * 1024) {
                    Ok(chunk) if chunk.is_empty() => ready(&pollable, deadline).await?,
                    Ok(chunk) => {
                        bytes.extend_from_slice(&chunk);
                        let limit = if prefix.is_empty() { 2 * 1024 * 1024 } else { MAX_BODY };
                        if bytes.len() > limit {
                            return Err(NetError::Body);
                        }
                    }
                    Err(StreamError::Closed) => break,
                    Err(_) => return Err(NetError::Body),
                }
            }
        }
        drop(stream);
    }
    drop(incoming);
    drop(response);
    Ok(Reply { status, body: bytes })
}

#[cfg(test)]
mod tests {
    use super::split_base;

    #[test]
    fn splits_service_addresses() {
        assert_eq!(
            split_base("https://rank.example.com/v1/"),
            Some((true, "rank.example.com".into(), "/v1".into()))
        );
        assert_eq!(
            split_base("http://127.0.0.1:8787"),
            Some((false, "127.0.0.1:8787".into(), String::new()))
        );
        assert!(split_base("ftp://host").is_none());
        assert!(split_base("https://").is_none());
        assert!(split_base("https://user@host/v1").is_none());
        assert!(split_base("https://host/v1?x=1").is_none());
    }
}
