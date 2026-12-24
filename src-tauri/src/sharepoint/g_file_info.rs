use std::sync::LazyLock;

use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use url::Url;

static PLACEHOLDER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{[.\w]+\}").expect("static regex is valid"));
static TRANSFORM_PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"/transform/.*$").expect("static regex is valid"));

pub fn apply_manifest_params(url_obj: &mut Url, clean_manifest: bool) {
    let mut pairs: Vec<(String, String)> = url_obj
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    if clean_manifest {
        pairs.retain(|(k, _)| {
            !matches!(
                k.to_ascii_lowercase().as_str(),
                "action" | "usescf" | "pretranscode" | "transcodeahead" | "part" | "format"
            )
        });
        pairs.push(("part".to_string(), "index".to_string()));
        pairs.push(("format".to_string(), "dash".to_string()));
    } else {
        let updates = [
            ("action", "Access"),
            ("part", "Index"),
            ("format", "dash"),
            ("useScf", "True"),
            ("pretranscode", "0"),
            ("transcodeahead", "0"),
        ];

        for (key, val) in updates {
            if let Some(existing) = pairs.iter_mut().find(|(k, _)| k == key) {
                existing.1 = val.to_string();
            } else {
                pairs.push((key.to_string(), val.to_string()));
            }
        }
    }

    url_obj.query_pairs_mut().clear().extend_pairs(pairs);
}

pub fn has_auth_token_in_url(url_obj: &Url) -> bool {
    const AUTH_PARAMS: [&str; 5] = ["access_token", "tempauth", "token", "sig", "P4"];

    let has_top = url_obj
        .query_pairs()
        .any(|(k, v)| AUTH_PARAMS.contains(&k.as_ref()) && !v.is_empty());

    if has_top {
        return true;
    }

    let Some((_, docid)) = url_obj.query_pairs().find(|(k, _)| k == "docid") else {
        return false;
    };

    let Ok(doc_url) = Url::parse(docid.as_ref()) else {
        return false;
    };

    doc_url
        .query_pairs()
        .any(|(k, v)| AUTH_PARAMS.contains(&k.as_ref()) && !v.is_empty())
}

pub fn make_manifest_url_from_transform_url(
    transform_url: &str,
    clean_manifest: bool,
) -> Option<Url> {
    if transform_url.is_empty() || PLACEHOLDER_RE.is_match(transform_url) {
        return None;
    }

    let mut url_obj = Url::parse(transform_url).ok()?;
    if url_obj.scheme() != "https" && url_obj.scheme() != "http" {
        return None;
    }

    let path = url_obj.path().to_string();
    if !TRANSFORM_PATH_RE.is_match(&path) {
        return None;
    }

    if !has_auth_token_in_url(&url_obj) {
        return None;
    }

    let new_path = TRANSFORM_PATH_RE.replace(&path, "/transform/videomanifest");
    url_obj.set_path(&new_path);
    apply_manifest_params(&mut url_obj, clean_manifest);

    Some(url_obj)
}

fn rewrite_transform_path(transform_url: &str, target_endpoint: &str) -> Option<Url> {
    if transform_url.is_empty() || PLACEHOLDER_RE.is_match(transform_url) {
        return None;
    }

    let mut url_obj = Url::parse(transform_url).ok()?;
    if url_obj.scheme() != "https" && url_obj.scheme() != "http" {
        return None;
    }

    let path = url_obj.path().to_string();
    if !TRANSFORM_PATH_RE.is_match(&path) {
        return None;
    }

    let new_path = TRANSFORM_PATH_RE.replace(&path, target_endpoint);
    url_obj.set_path(&new_path);

    let pairs: Vec<(String, String)> = url_obj
        .query_pairs()
        .filter(|(k, _)| {
            !matches!(
                k.to_ascii_lowercase().as_str(),
                "action"
                    | "usescf"
                    | "pretranscode"
                    | "transcodeahead"
                    | "part"
                    | "format"
                    | "width"
                    | "height"
            )
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    url_obj.query_pairs_mut().clear().extend_pairs(pairs);

    Some(url_obj)
}

pub fn make_passthrough_pdf_url(transform_url: &str) -> Option<Url> {
    let url_obj = rewrite_transform_path(transform_url, "/transform/passthrough")?;
    if !has_auth_token_in_url(&url_obj) {
        return None;
    }
    Some(url_obj)
}

pub fn make_passthrough_pdf_url_with_sp_item(
    transform_url: &str,
    sp_item_url: &str,
    drive_access_token: &str,
) -> Option<Url> {
    let clean_sp = sanitize_http_url(sp_item_url)?;
    let token = drive_access_token
        .trim()
        .strip_prefix("access_token=")
        .unwrap_or(drive_access_token.trim());
    if token.is_empty() {
        return None;
    }

    let mut url_obj = rewrite_transform_path(transform_url, "/transform/passthrough")?;
    let mut pairs: Vec<(String, String)> = url_obj
        .query_pairs()
        .filter(|(k, _)| k != "docid" && k != "access_token")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    pairs.push(("docid".to_string(), clean_sp));
    pairs.push(("access_token".to_string(), token.to_string()));
    url_obj.query_pairs_mut().clear().extend_pairs(pairs);
    Some(url_obj)
}

pub fn make_pdf_transform_url(transform_url: &str) -> Option<Url> {
    let url_obj = rewrite_transform_path(transform_url, "/transform/pdf")?;
    if !has_auth_token_in_url(&url_obj) {
        return None;
    }
    Some(url_obj)
}

pub fn is_pdf_transform_url(transform_url: &str) -> bool {
    Url::parse(transform_url).ok().is_some_and(|u| {
        u.query_pairs()
            .any(|(k, v)| k.eq_ignore_ascii_case("inputformat") && v.eq_ignore_ascii_case("pdf"))
    })
}

pub fn make_drive_content_url(item_url: &str) -> Option<String> {
    let cleaned = sanitize_http_url(item_url)?;
    let mut parsed = Url::parse(&cleaned).ok()?;
    let path = parsed.path().trim_end_matches('/').to_string();
    if !path.contains("/items/") {
        return None;
    }
    if !path.ends_with("/content") {
        parsed.set_path(&format!("{path}/content"));
    }
    Some(parsed.to_string())
}

pub fn has_pdf_magic(bytes: &[u8]) -> bool {
    let prefix = &bytes[..bytes.len().min(1024)];
    prefix.windows(5).any(|w| w == b"%PDF-")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfProbeHit {
    pub filename: Option<String>,
}

pub fn is_placeholder_title(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.is_empty() || (trimmed.starts_with('<') && trimmed.ends_with('>'))
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_content_disposition_filename(header: &str) -> Option<String> {
    let mut plain_name: Option<String> = None;
    for part in header.split(';').map(str::trim) {
        if let Some((key, val)) = part.split_once('=') {
            let key_lower = key.trim().to_ascii_lowercase();
            let raw_val = val.trim().trim_matches('"').trim();
            if key_lower == "filename*" {
                let encoded = raw_val
                    .split_once("''")
                    .map(|(_, rest)| rest)
                    .unwrap_or(raw_val);
                let decoded = percent_decode_utf8(encoded).trim().to_string();
                if !decoded.is_empty() && !is_placeholder_title(&decoded) {
                    return Some(decoded);
                }
            } else if key_lower == "filename" && !raw_val.is_empty() {
                let decoded = percent_decode_utf8(raw_val).trim().to_string();
                if !decoded.is_empty() && !is_placeholder_title(&decoded) {
                    plain_name = Some(decoded);
                }
            }
        }
    }
    plain_name
}

pub fn extract_pdf_filename_from_url(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k.eq_ignore_ascii_case("id") || k.eq_ignore_ascii_case("file") {
            let leaf = v.rsplit('/').next().unwrap_or_default().trim();
            let decoded = percent_decode_utf8(leaf).trim().to_string();
            if decoded.to_ascii_lowercase().ends_with(".pdf") && !is_placeholder_title(&decoded) {
                return Some(decoded);
            }
        }
    }
    if let Some(mut segments) = parsed.path_segments()
        && let Some(last) = segments.rfind(|s| !s.is_empty())
    {
        let decoded = percent_decode_utf8(last).trim().to_string();
        if decoded.to_ascii_lowercase().ends_with(".pdf") && !is_placeholder_title(&decoded) {
            return Some(decoded);
        }
    }
    None
}

pub async fn probe_pdf_url(
    client: &Client,
    url: &str,
    headers: &[(String, String)],
) -> Option<PdfProbeHit> {
    let mut req = client
        .get(url)
        .header("Accept", "application/pdf, application/octet-stream, */*");
    for (name, value) in headers {
        req = req.header(name.as_str(), value.as_str());
    }

    let mut resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(ct) = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("text/html") || lower.contains("application/xhtml") {
            return None;
        }
    }

    let filename = resp
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_disposition_filename);

    let mut head = Vec::with_capacity(1024);
    while head.len() < 1024 {
        let Ok(Some(chunk)) = resp.chunk().await else {
            break;
        };
        let remaining = 1024 - head.len();
        let take = chunk.len().min(remaining);
        head.extend_from_slice(&chunk[..take]);
        if has_pdf_magic(&head) {
            return Some(PdfProbeHit { filename });
        }
    }
    has_pdf_magic(&head).then_some(PdfProbeHit { filename })
}

pub fn is_throttle_url(url: &str) -> bool {
    url.to_ascii_lowercase().contains("throttle.htm")
}

pub fn is_blocked_or_auth_redirect(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("accessdenied.aspx")
        || lower.contains("throttle.htm")
        || lower.contains("login.microsoftonline.com")
        || lower.contains("login.live.com")
}

pub async fn probe_direct_media_url(
    client: &Client,
    url: &str,
    cookie_header: Option<&str>,
) -> bool {
    let mut req = client
        .get(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .header("Range", "bytes=0-0");
    if let Some(cookie) = cookie_header.map(str::trim).filter(|c| !c.is_empty()) {
        req = req.header("Cookie", cookie);
    }
    let Ok(resp) = req.send().await else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    if is_blocked_or_auth_redirect(resp.url().as_str()) {
        return false;
    }
    if let Some(ct) = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("text/html") || lower.contains("application/xhtml") {
            return false;
        }
    }
    true
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveItemMeta {
    pub name: String,
    pub download_url: Option<String>,
}

pub fn sanitize_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || PLACEHOLDER_RE.is_match(trimmed) {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return None;
    }
    Some(parsed.to_string())
}

fn resolve_docid_target(url_obj: &Url) -> Option<String> {
    let docid_url = url_obj
        .query_pairs()
        .find(|(k, _)| k == "docid")
        .map(|(_, v)| v.into_owned())?;
    let tok = url_obj
        .query_pairs()
        .find(|(k, _)| k == "access_token")
        .map(|(_, v)| v.into_owned());

    if let Some(token) = tok.filter(|t| !t.is_empty()) {
        let sep = if docid_url.contains('?') { '&' } else { '?' };
        return Some(format!("{docid_url}{sep}access_token={token}"));
    }

    let parsed = Url::parse(&docid_url).ok()?;
    let has_doc_auth = parsed
        .query_pairs()
        .any(|(k, _)| k == "tempauth" || k == "access_token");
    if has_doc_auth { Some(docid_url) } else { None }
}

pub fn docid_target_from_transform_url(transform_url: &str) -> Option<String> {
    let cleaned = sanitize_http_url(transform_url)?;
    let parsed = Url::parse(&cleaned).ok()?;
    resolve_docid_target(&parsed)
}

pub fn parse_drive_item_meta(val: &Value) -> DriveItemMeta {
    let name = val
        .get("name")
        .and_then(|n| n.as_str())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let download_url = val
        .get("@content.downloadUrl")
        .or_else(|| val.get("@microsoft.graph.downloadUrl"))
        .and_then(|u| u.as_str())
        .and_then(sanitize_http_url);
    DriveItemMeta { name, download_url }
}

pub async fn fetch_drive_item_meta(
    client: &Client,
    target: &str,
    cookie_header: Option<&str>,
) -> Option<DriveItemMeta> {
    let mut req = client.get(target).header("Accept", "application/json");
    if let Some(cookie) = cookie_header.filter(|c| !c.trim().is_empty()) {
        req = req.header("Cookie", cookie);
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val = resp.json::<Value>().await.ok()?;
    Some(parse_drive_item_meta(&val))
}

pub async fn fetch_filename_from_docid(client: &Client, manifest_url: &Url) -> String {
    let Some(target) = resolve_docid_target(manifest_url) else {
        return String::new();
    };
    fetch_drive_item_meta(client, &target, None)
        .await
        .map(|m| m.name)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_drive_item_meta_should_extract_name_and_download_url() {
        let json = serde_json::json!({
            "name": "Lecture 01.mp4",
            "@content.downloadUrl": "https://tenant.sharepoint.com/sites/lms/_layouts/15/download.aspx?tempauth=abc"
        });
        let meta = parse_drive_item_meta(&json);
        assert_eq!(meta.name, "Lecture 01.mp4");
        assert_eq!(
            meta.download_url.as_deref(),
            Some("https://tenant.sharepoint.com/sites/lms/_layouts/15/download.aspx?tempauth=abc")
        );
    }

    #[test]
    fn docid_target_from_transform_url_should_extract_tokenized_drive_item() {
        let raw = "https://germanywestcentral1-mediap.svc.ms/transform/thumbnail?provider=spo&docid=https%3A%2F%2Ftenant.sharepoint.com%2Fsites%2FA%2F_api%2Fv2.0%2Fdrives%2Fd1%2Fitems%2Fi1%3Ftempauth%3Dv1.tok";
        let target = docid_target_from_transform_url(raw).expect("docid target");
        assert!(target.contains("tempauth=v1.tok"));
    }

    #[test]
    fn make_manifest_url_should_reject_unresolved_placeholders() {
        let raw = "https://media.svc.ms/transform/thumbnail?cs={.callerStack}&access_token=tok";
        assert!(make_manifest_url_from_transform_url(raw, true).is_none());
    }

    #[test]
    fn make_manifest_url_should_reject_missing_auth_token() {
        let raw =
            "https://media.svc.ms/transform/thumbnail?docid=https%3A%2F%2Ft.sharepoint.com%2Fitem";
        assert!(make_manifest_url_from_transform_url(raw, true).is_none());
    }

    #[test]
    fn make_manifest_url_should_reject_non_transform_paths() {
        let raw = "https://media.svc.ms/other/path?access_token=tok";
        assert!(make_manifest_url_from_transform_url(raw, true).is_none());
    }

    #[test]
    fn make_manifest_url_should_rewrite_path_and_params_for_nested_tempauth() {
        let raw = "https://germanywestcentral1-mediap.svc.ms/transform/thumbnail?provider=spo&inputFormat=mp4&pretranscode=0&transcodeahead=0&docid=https%3A%2F%2Fcontoso.sharepoint.com%2Fsites%2FLMS%2F_api%2Fv2.0%2Fdrives%2Fb1%2Fitems%2F01%3Ftempauth%3Dv1.abc%26version%3DPublished";
        let out = make_manifest_url_from_transform_url(raw, true).expect("valid transformUrl");
        assert_eq!(out.path(), "/transform/videomanifest");
        assert_eq!(
            out.query_pairs()
                .find(|(k, _)| k == "format")
                .map(|(_, v)| v.into_owned()),
            Some("dash".to_string())
        );
        assert_eq!(
            out.query_pairs()
                .find(|(k, _)| k == "part")
                .map(|(_, v)| v.into_owned()),
            Some("index".to_string())
        );
        assert!(
            !out.query_pairs()
                .any(|(k, _)| k == "pretranscode" || k == "transcodeahead")
        );
    }

    #[test]
    fn make_manifest_url_should_preserve_legacy_params_when_clean_manifest_disabled() {
        let raw = "https://germanywestcentral1-mediap.svc.ms/transform/thumbnail?provider=spo&inputFormat=mp4&docid=https%3A%2F%2Fcontoso.sharepoint.com%2Fsites%2FLMS%2F_api%2Fv2.0%2Fdrives%2Fb1%2Fitems%2F01%3Ftempauth%3Dv1.abc";
        let out = make_manifest_url_from_transform_url(raw, false).expect("valid transformUrl");
        assert!(
            out.query_pairs()
                .any(|(k, v)| k == "pretranscode" && v == "0")
        );
        assert!(
            out.query_pairs()
                .any(|(k, v)| k == "transcodeahead" && v == "0")
        );
        assert!(out.query_pairs().any(|(k, v)| k == "part" && v == "Index"));
    }

    #[test]
    fn make_manifest_url_should_preserve_cdn_signature_params() {
        let raw = "https://germanywestcentral1-mediap.svc.ms/transform/thumbnail?provider=spo&inputFormat=mp4&docid=https%3A%2F%2Fcontoso.sharepoint.com%2Fsites%2FLMS%2F_api%2Fv2.0%2Fdrives%2Fb1%2Fitems%2F01%3Ftempauth%3Dv1.abc&P1=1797536283&P2=1531151894&P3=1&P4=sigval";
        let out = make_manifest_url_from_transform_url(raw, false).expect("valid cdn transformUrl");
        assert!(
            out.query_pairs()
                .any(|(k, v)| k == "P1" && v == "1797536283")
        );
        assert!(out.query_pairs().any(|(k, v)| k == "P4" && v == "sigval"));
        assert!(out.query_pairs().any(|(k, v)| k == "useScf" && v == "True"));
    }

    #[test]
    fn make_pdf_transform_url_should_rewrite_thumbnail_and_strip_dimensions() {
        let raw = "https://germanywestcentral1-mediap.svc.ms/transform/thumbnail?provider=spo&inputFormat=pdf&width=800&height=600&docid=https%3A%2F%2Fcontoso.sharepoint.com%2Fsites%2FLMS%2F_api%2Fv2.0%2Fdrives%2Fb1%2Fitems%2F01%3Ftempauth%3Dv1.abc";
        let out = make_pdf_transform_url(raw).expect("pdf transform url");
        assert_eq!(out.path(), "/transform/pdf");
        assert!(
            !out.query_pairs()
                .any(|(k, _)| k == "width" || k == "height")
        );
        assert!(is_pdf_transform_url(raw));

        let pass = make_passthrough_pdf_url(raw).expect("passthrough url");
        assert_eq!(pass.path(), "/transform/passthrough");

        let pass_sp = make_passthrough_pdf_url_with_sp_item(
            raw,
            "https://contoso.sharepoint.com:443/sites/LMS/_api/v2.0/drives/b1/items/01?version=Published",
            "v1.tok",
        )
        .expect("passthrough with spItemUrl");
        assert_eq!(pass_sp.path(), "/transform/passthrough");
        assert!(
            pass_sp
                .query_pairs()
                .any(|(k, v)| k == "access_token" && v == "v1.tok")
        );
    }

    #[test]
    fn make_drive_content_url_should_append_content_preserving_query() {
        let raw = "https://contoso.sharepoint.com/sites/A/_api/v2.0/drives/b1/items/i1?tempauth=v1.tok&version=Published";
        let out = make_drive_content_url(raw).expect("drive content url");
        assert_eq!(
            out,
            "https://contoso.sharepoint.com/sites/A/_api/v2.0/drives/b1/items/i1/content?tempauth=v1.tok&version=Published"
        );
    }

    #[test]
    fn has_pdf_magic_should_detect_pdf_header() {
        assert!(has_pdf_magic(b"%PDF-1.7\n"));
        assert!(!has_pdf_magic(b"<!DOCTYPE html><html>"));
    }

    #[test]
    fn parse_content_disposition_and_placeholder_checks() {
        assert!(is_placeholder_title("<Topic Name>"));
        assert!(!is_placeholder_title("Week_01 Reading Material.pdf"));
        assert_eq!(
            parse_content_disposition_filename(
                "attachment; filename=\"fallback.pdf\"; filename*=UTF-8''Week_01%20Reading%20Material.pdf"
            ),
            Some("Week_01 Reading Material.pdf".to_string())
        );
        assert_eq!(
            extract_pdf_filename_from_url(
                "https://contoso.sharepoint.com/sites/A/_layouts/15/AllItems.aspx?id=%2Fsites%2FA%2FDocs%2FUnit%2002.pdf"
            ),
            Some("Unit 02.pdf".to_string())
        );
    }

    #[test]
    fn is_blocked_or_auth_redirect_detects_access_denied_and_login_urls() {
        assert!(is_blocked_or_auth_redirect(
            "https://contoso.sharepoint.com/sites/A/_layouts/15/AccessDenied.aspx?Source=foo"
        ));
        assert!(super::is_throttle_url(
            "https://contoso.sharepoint.com/sites/A/_layouts/15/Throttle.htm"
        ));
        assert!(is_blocked_or_auth_redirect(
            "https://contoso.sharepoint.com/sites/A/_layouts/15/Throttle.htm"
        ));
        assert!(is_blocked_or_auth_redirect(
            "https://login.microsoftonline.com/common/oauth2/authorize"
        ));
        assert!(!is_blocked_or_auth_redirect(
            "https://contoso.sharepoint.com/sites/A/_layouts/15/download.aspx?UniqueId=123"
        ));
    }
}
