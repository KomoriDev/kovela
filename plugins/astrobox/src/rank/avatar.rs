//! Only send a re-encoded thumbnail, never the account's original URL or metadata.
use super::net::{self, Verb};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use image::{ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder, imageops::FilterType};
use std::{io::Cursor, time::Duration};
use url::{Host, Url};

fn source(raw: &str) -> Option<(String, String)> {
    let url = Url::parse(raw).ok()?;
    let Host::Domain(host) = url.host()? else { return None };
    if url.scheme() != "https" || url.port().is_some() || !url.username().is_empty()
        || url.password().is_some() || !host.contains('.') || host.ends_with(".local")
        || host.ends_with(".localhost") || raw.len() > 4096 {
        return None;
    }
    let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
    Some((format!("https://{host}"), path.into()))
}

fn thumbnail(bytes: &[u8]) -> Option<String> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    if !matches!(reader.format(), Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let rgb = reader.decode().ok()?.resize_to_fill(96, 96, FilterType::Triangle).to_rgb8();
    for quality in [85, 65, 45] {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, quality).encode_image(&rgb).ok()?;
        if jpeg.len() <= 10 * 1024 { return Some(STANDARD.encode(jpeg)); }
    }
    None
}

pub(super) async fn fetch(raw: &str) -> Option<String> {
    let (origin, path) = source(raw)?;
    let result = net::send(Verb::Get, &origin, &path, &[], None, Duration::from_secs(5)).await.ok()?;
    if result.status != 200 { return None; }
    thumbnail(&result.body)
}

// AstroBox 的 Image 读取 content。缩略图走插件网络层，不依赖 WebView 访问外链。
#[derive(Default)]
pub(super) struct Portraits(BTreeMap<String, String>);

impl Portraits {
    pub fn get(&self, hash: &str) -> Option<&str> {
        self.0.get(hash).map(String::as_str)
    }

    pub fn clear(&mut self) { self.0.clear(); }

    pub fn insert(&mut self, hash: &str, jpeg: &[u8]) -> bool {
        if jpeg.len() > 10 * 1024 || !jpeg.starts_with(&[0xff, 0xd8, 0xff])
            || format!("{:x}", Sha256::digest(jpeg)) != hash {
            return false;
        }
        if self.0.len() >= 96 && !self.0.contains_key(hash) {
            self.0.pop_first();
        }
        self.0.insert(hash.into(), format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)));
        true
    }
}

pub(super) fn is_portrait(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())
}

pub(super) async fn download(base: &str, hash: &str) -> Option<Vec<u8>> {
    if !is_portrait(hash) { return None; }
    let path = format!("/avatars/{hash}.jpg");
    let result = net::send(Verb::Get, base, &path, &[], None, Duration::from_secs(5)).await.ok()?;
    (result.status == 200).then_some(result.body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extracts_https_path_without_fragment() {
        assert_eq!(source("https://img.example.org/user.png?w=200#x"), Some(("https://img.example.org".into(), "/user.png?w=200".into())));
        for link in ["http://img.example.org", "https://127.0.0.1/x", "https://localhost/x", "https://user@cdn.example.org/a"] {
            assert!(source(link).is_none());
        }
    }
    #[test]
    fn thumbnail_is_square_and_size_limited() {
        let mut buf = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(200, 120).write_to(&mut buf, ImageFormat::Png).unwrap();
        let jpeg = STANDARD.decode(thumbnail(buf.get_ref()).unwrap()).unwrap();
        assert!(jpeg.len() <= 10 * 1024);
        assert_eq!(image::guess_format(&jpeg).unwrap(), ImageFormat::Jpeg);
        let img = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (96,96));
        assert!(thumbnail(b"not an image").is_none());
        let hash = format!("{:x}", Sha256::digest(&jpeg));
        let mut cache = Portraits::default();
        assert!(is_portrait(&hash));
        assert!(!is_portrait(&hash[..8]));
        assert!(!cache.insert(&"0".repeat(64), &jpeg));
        assert!(cache.insert(&hash, &jpeg));
        assert_eq!(cache.get(&hash).unwrap(), format!("data:image/jpeg;base64,{}", STANDARD.encode(&jpeg)));
        assert!(cache.get(&"0".repeat(64)).is_none());
        cache.clear();
        assert!(cache.get(&hash).is_none());
    }
}
