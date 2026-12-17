use std::sync::LazyLock;

use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::error::AppError;
use crate::sharepoint::chromium::{BrowserTab, ChromiumSession};
use crate::sharepoint::g_file_info::sanitize_http_url;

static DRIVE_ITEM_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(.*?)/_api/v[0-9.]+/drives/([^/]+)/items/([^/?]+)")
        .expect("static regex is valid")
});

static VTT_ARROW_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d{1,2}:)?\d{2}:\d{2}[.,]\d{3}\s+-->\s+(\d{1,2}:)?\d{2}:\d{2}[.,]\d{3}")
        .expect("static regex is valid")
});

static VTT_VOICE_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^<v\s+([^>]+)>(.*)$").expect("static regex is valid"));

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptMeta {
    pub temporary_download_url: String,
    pub display_name: Option<String>,
    pub language_tag: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptPayload {
    pub raw_json: Option<String>,
    pub raw_vtt: Option<String>,
    pub display_name: Option<String>,
    pub language_tag: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TranscriptRenderOptions {
    pub speaker_names: bool,
    pub grouped_timestamps: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptCue {
    pub start_secs: f64,
    pub end_secs: f64,
    pub speaker: String,
    pub text: String,
}

/// Parses `(origin, site_path, drive_id, item_id)` from a SharePoint `.spItemUrl` or `docid` URL.
pub fn parse_drive_item_identity(raw_url: &str) -> Option<(String, String, String, String)> {
    let cleaned = sanitize_http_url(raw_url)?;
    let parsed = Url::parse(&cleaned).ok()?;
    let origin = parsed.origin().ascii_serialization();
    let caps = DRIVE_ITEM_PATH_RE.captures(parsed.path())?;
    let site_path = caps.get(1)?.as_str().trim_end_matches('/').to_string();
    let drive_id = caps.get(2)?.as_str().to_string();
    let item_id = caps.get(3)?.as_str().to_string();
    if drive_id.is_empty() || item_id.is_empty() {
        return None;
    }
    Some((origin, site_path, drive_id, item_id))
}

/// Builds the SharePoint v2.1 expand + collection transcript metadata URLs from a DriveItem URL.
pub fn build_transcript_metadata_urls(item_or_docid_url: &str) -> Option<(String, String)> {
    let (origin, site_path, drive_id, item_id) = parse_drive_item_identity(item_or_docid_url)?;
    let base = format!("{origin}{site_path}/_api/v2.1/drives/{drive_id}/items/{item_id}");
    let expand_url = format!(
        "{base}?select=media%2Ftranscripts%2CaudioTracks&%24expand=media%2Ftranscripts%2Cmedia%2FaudioTracks"
    );
    let collection_url = format!("{base}/media/transcripts");
    Some((expand_url, collection_url))
}

pub fn extract_docid_url(transform_or_manifest_url: &str) -> Option<String> {
    let cleaned = sanitize_http_url(transform_or_manifest_url)?;
    let parsed = Url::parse(&cleaned).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == "docid")
        .and_then(|(_, v)| sanitize_http_url(v.as_ref()))
}

pub fn rewrite_transcript_mcas_url(content_url: &str, page_url: &str) -> String {
    let Ok(page) = Url::parse(page_url) else {
        return content_url.to_string();
    };
    let Some(page_host) = page.host_str() else {
        return content_url.to_string();
    };
    if !page_host
        .to_ascii_lowercase()
        .ends_with(".sharepoint.com.mcas.ms")
    {
        return content_url.to_string();
    }
    let Ok(mut target) = Url::parse(content_url) else {
        return content_url.to_string();
    };
    let Some(target_host) = target.host_str() else {
        return content_url.to_string();
    };
    if target_host
        .to_ascii_lowercase()
        .ends_with(".sharepoint.com")
    {
        let rewritten = format!("{target_host}.mcas.ms");
        let _ = target.set_host(Some(&rewritten));
        return target.to_string();
    }
    content_url.to_string()
}

/// Parses SharePoint transcript metadata JSON across all known response shapes.
///
/// Returns `Ok(Some(meta))` when found, `Ok(None)` when the response explicitly has zero
/// transcripts (`media.transcripts: []` or `value: []`), or `Err` if unrecognized.
pub fn parse_transcript_metadata_json(data: &Value) -> Result<Option<TranscriptMeta>, String> {
    let to_meta = |obj: &Value| -> Option<TranscriptMeta> {
        let url = obj
            .get("temporaryDownloadUrl")
            .and_then(|v| v.as_str())
            .and_then(sanitize_http_url)?;
        Some(TranscriptMeta {
            temporary_download_url: url,
            display_name: obj
                .get("displayName")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            language_tag: obj
                .get("languageTag")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
        })
    };

    if let Some(media) = data.get("media") {
        if let Some(list) = media.get("transcripts").and_then(|v| v.as_array()) {
            let picked = list
                .iter()
                .find(|t| t.get("isDefault").and_then(|v| v.as_bool()) == Some(true))
                .or_else(|| list.first());
            return Ok(picked.and_then(to_meta));
        }
        return Ok(None);
    }

    if let Some(list) = data.get("value").and_then(|v| v.as_array()) {
        let picked = list
            .iter()
            .find(|t| t.get("isDefault").and_then(|v| v.as_bool()) == Some(true))
            .or_else(|| list.first());
        return Ok(picked.and_then(to_meta));
    }

    if let Some(meta) = to_meta(data) {
        return Ok(Some(meta));
    }

    Err("Unrecognized transcript metadata response".to_string())
}

fn append_query_param(raw_url: &str, key: &str, val: &str) -> String {
    if let Ok(mut parsed) = Url::parse(raw_url) {
        let pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| k != key)
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        parsed
            .query_pairs_mut()
            .clear()
            .extend_pairs(pairs)
            .append_pair(key, val);
        return parsed.to_string();
    }
    let sep = if raw_url.contains('?') { '&' } else { '?' };
    format!("{raw_url}{sep}{key}={val}")
}

fn format_bearer_header(bearer: &str) -> String {
    if bearer.to_ascii_lowercase().starts_with("bearer ") {
        bearer.to_string()
    } else {
        format!("Bearer {bearer}")
    }
}

fn should_attach_sharepoint_cookie(target_url: &str, page_url: &str) -> bool {
    let Ok(target) = Url::parse(target_url) else {
        return false;
    };
    let Some(host) = target.host_str() else {
        return false;
    };
    let host_lower = host.to_ascii_lowercase();
    if host_lower.ends_with(".sharepoint.com")
        || host_lower.ends_with(".sharepoint.com.mcas.ms")
        || host_lower.ends_with(".sharepoint-df.com")
        || host_lower.ends_with(".sharepoint.us")
        || host_lower.ends_with(".sharepoint.cn")
        || host_lower.ends_with(".sharepoint.de")
    {
        return true;
    }
    Url::parse(page_url)
        .ok()
        .and_then(|u| u.host_str().map(|p| p.eq_ignore_ascii_case(&host_lower)))
        .unwrap_or(false)
}

async fn fetch_text_with_browser_or_reqwest(
    client: &Client,
    url: &str,
    cookie_header: Option<&str>,
    bearer: Option<&str>,
    browser: Option<(&ChromiumSession, &BrowserTab)>,
    include_credentials: bool,
) -> Result<(u16, String), AppError> {
    if let Some((session, tab)) = browser
        && let Ok((status, text)) = session
            .fetch_text_in_page(tab, url, bearer, include_credentials)
            .await
        && (200..300).contains(&status)
    {
        return Ok((status, text));
    }

    let mut req = client.get(url);
    if include_credentials {
        req = req.header("Accept", "application/json");
    }
    if let Some(cookie) = cookie_header.map(str::trim).filter(|c| !c.is_empty()) {
        req = req.header("Cookie", cookie);
    }
    if let Some(token) = bearer.map(str::trim).filter(|b| !b.is_empty()) {
        req = req.header("Authorization", format_bearer_header(token));
    }
    let resp = req.send().await?;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    Ok((status, text))
}

pub async fn fetch_transcript_metadata(
    client: &Client,
    item_or_docid_url: &str,
    cookie_header: Option<&str>,
    bearers: &[&str],
    browser: Option<(&ChromiumSession, &BrowserTab)>,
) -> Result<Option<TranscriptMeta>, AppError> {
    let Some((expand_url, collection_url)) = build_transcript_metadata_urls(item_or_docid_url)
    else {
        return Ok(None);
    };

    let mut auth_candidates: Vec<Option<&str>> = Vec::new();
    for &b in bearers {
        let trimmed = b.trim();
        if !trimmed.is_empty() && !auth_candidates.contains(&Some(trimmed)) {
            auth_candidates.push(Some(trimmed));
        }
    }
    auth_candidates.push(None);

    let mut saw_empty_ok = false;
    let mut last_error: Option<String> = None;

    for endpoint in [&expand_url, &collection_url] {
        for &bearer in &auth_candidates {
            match fetch_text_with_browser_or_reqwest(
                client,
                endpoint,
                cookie_header,
                bearer,
                browser,
                true,
            )
            .await
            {
                Ok((status, body)) if (200..300).contains(&status) => {
                    let Ok(json) = serde_json::from_str::<Value>(&body) else {
                        last_error = Some(format!(
                            "Invalid JSON from transcript metadata endpoint ({status})"
                        ));
                        continue;
                    };
                    match parse_transcript_metadata_json(&json) {
                        Ok(Some(meta)) => return Ok(Some(meta)),
                        Ok(None) => {
                            if json.pointer("/media/transcripts").is_some()
                                || json.get("value").is_some()
                            {
                                saw_empty_ok = true;
                            }
                            break;
                        }
                        Err(err) => {
                            last_error = Some(err);
                            continue;
                        }
                    }
                }
                Ok((status, _)) => {
                    last_error = Some(format!("HTTP {status} from transcript metadata endpoint"));
                }
                Err(err) => {
                    last_error = Some(err.to_string());
                }
            }
        }
    }

    if saw_empty_ok {
        return Ok(None);
    }
    if let Some(err) = last_error {
        return Err(AppError::Extraction(err));
    }

    Ok(None)
}

fn has_json_entries(text: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v.get("entries").and_then(|e| e.as_array()).map(|_| ()))
        .is_some()
}

pub async fn download_transcript_payload(
    client: &Client,
    meta: &TranscriptMeta,
    page_url: &str,
    cookie_header: Option<&str>,
    browser: Option<(&ChromiumSession, &BrowserTab)>,
) -> Result<TranscriptPayload, AppError> {
    let base_url = rewrite_transcript_mcas_url(&meta.temporary_download_url, page_url);
    let scoped_cookie = if should_attach_sharepoint_cookie(&base_url, page_url) {
        cookie_header
    } else {
        None
    };

    let json_url = append_query_param(&base_url, "format", "json");
    if let Ok((status, text)) =
        fetch_text_with_browser_or_reqwest(client, &json_url, scoped_cookie, None, browser, false)
            .await
        && (200..300).contains(&status)
        && has_json_entries(&text)
    {
        return Ok(TranscriptPayload {
            raw_json: Some(text),
            raw_vtt: None,
            display_name: meta.display_name.clone(),
            language_tag: meta.language_tag.clone(),
        });
    }

    let vtt_url = append_query_param(&base_url, "format", "vtt");
    let vtt_res =
        fetch_text_with_browser_or_reqwest(client, &vtt_url, scoped_cookie, None, browser, false)
            .await;

    let (status, body) = match vtt_res {
        Ok((st, text)) if (200..300).contains(&st) => (st, text),
        primary if vtt_url != base_url => {
            match fetch_text_with_browser_or_reqwest(
                client,
                &base_url,
                scoped_cookie,
                None,
                browser,
                false,
            )
            .await
            {
                Ok((st, text)) if (200..300).contains(&st) => (st, text),
                _ => primary?,
            }
        }
        primary => primary?,
    };

    if !(200..300).contains(&status) {
        return Err(AppError::Process(format!(
            "HTTP {status} while downloading transcript"
        )));
    }
    if body.trim().is_empty() {
        return Err(AppError::Extraction(
            "Downloaded transcript was empty".to_string(),
        ));
    }
    if has_json_entries(&body) {
        return Ok(TranscriptPayload {
            raw_json: Some(body),
            raw_vtt: None,
            display_name: meta.display_name.clone(),
            language_tag: meta.language_tag.clone(),
        });
    }

    Ok(TranscriptPayload {
        raw_json: None,
        raw_vtt: Some(body),
        display_name: meta.display_name.clone(),
        language_tag: meta.language_tag.clone(),
    })
}

fn parse_offset_seconds(raw: &str) -> f64 {
    let normalized = raw.trim().replace(',', ".");
    let parts: Vec<&str> = normalized.split(':').collect();
    let secs = match parts.as_slice() {
        [h, m, s] => {
            let hh = h.parse::<f64>().unwrap_or(0.0);
            let mm = m.parse::<f64>().unwrap_or(0.0);
            let ss = s.parse::<f64>().unwrap_or(0.0);
            hh * 3600.0 + mm * 60.0 + ss
        }
        [m, s] => {
            let mm = m.parse::<f64>().unwrap_or(0.0);
            let ss = s.parse::<f64>().unwrap_or(0.0);
            mm * 60.0 + ss
        }
        [s] => s.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    };
    if secs.is_finite() && secs >= 0.0 {
        (secs * 1000.0).round() / 1000.0
    } else {
        0.0
    }
}

fn format_timestamp(seconds: f64, decimal_sep: char) -> String {
    let total_ms = (seconds.max(0.0) * 1000.0).round() as u64;
    let hours = total_ms / 3_600_000;
    let mins = (total_ms % 3_600_000) / 60_000;
    let secs = (total_ms % 60_000) / 1000;
    let ms = total_ms % 1000;
    format!("{hours:02}:{mins:02}:{secs:02}{decimal_sep}{ms:03}")
}

fn format_clock(seconds: f64) -> String {
    let total_secs = seconds.max(0.0).floor() as u64;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    format!("{hours:02}:{mins:02}:{secs:02}")
}

fn normalize_speaker(raw: Option<&str>) -> String {
    raw.map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("unknown"))
        .map(ToString::to_string)
        .unwrap_or_default()
}

fn format_cue_body(cue: &TranscriptCue, speaker_names: bool) -> String {
    let sp = normalize_speaker(Some(&cue.speaker));
    if speaker_names && !sp.is_empty() && !cue.text.starts_with(&format!("{sp}:")) {
        format!("{sp}: {}", cue.text)
    } else {
        cue.text.clone()
    }
}

fn normalize_cue_text(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_json_cues(raw_json: &str) -> Result<Vec<TranscriptCue>, AppError> {
    let val: Value = serde_json::from_str(raw_json)
        .map_err(|e| AppError::Extraction(format!("Invalid transcript JSON: {e}")))?;
    let entries = val
        .get("entries")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::Extraction("Transcript JSON missing entries".to_string()))?;

    let mut cues = Vec::with_capacity(entries.len());
    for entry in entries {
        let text = normalize_cue_text(
            entry
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or_default(),
        );
        if text.is_empty() {
            continue;
        }
        let speaker = normalize_speaker(entry.get("speakerDisplayName").and_then(|v| v.as_str()));
        let start_secs = entry
            .get("startOffset")
            .and_then(|v| v.as_str())
            .map(parse_offset_seconds)
            .unwrap_or(0.0);
        let end_secs = entry
            .get("endOffset")
            .and_then(|v| v.as_str())
            .map(parse_offset_seconds)
            .unwrap_or(start_secs)
            .max(start_secs);
        cues.push(TranscriptCue {
            start_secs,
            end_secs,
            speaker,
            text,
        });
    }
    Ok(cues)
}

pub fn parse_vtt_cues(raw_vtt: &str) -> Vec<TranscriptCue> {
    let mut cues = Vec::new();
    let lines: Vec<&str> = raw_vtt
        .strip_prefix('\u{feff}')
        .unwrap_or(raw_vtt)
        .lines()
        .collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i].trim();
        if line.starts_with("NOTE") || line.starts_with("STYLE") || line.starts_with("REGION") {
            i += 1;
            while i < lines.len() && !lines[i].trim().is_empty() {
                i += 1;
            }
            i += 1;
            continue;
        }
        if VTT_ARROW_RE.is_match(line) {
            let mut parts = line.split("-->");
            let start_raw = parts.next().unwrap_or("").trim();
            let end_raw = parts
                .next()
                .unwrap_or("")
                .split_whitespace()
                .next()
                .unwrap_or("");
            let start_secs = parse_offset_seconds(start_raw);
            let end_secs = parse_offset_seconds(end_raw).max(start_secs);

            i += 1;
            let mut speaker = String::new();
            let mut text_lines = Vec::new();
            while i < lines.len() {
                let body = lines[i].trim();
                if body.is_empty() {
                    break;
                }
                if let Some(caps) = VTT_VOICE_TAG_RE.captures(body) {
                    let clean_sp = normalize_speaker(caps.get(1).map(|m| m.as_str()));
                    if !clean_sp.is_empty() {
                        speaker = clean_sp;
                    }
                    let rest = caps
                        .get(2)
                        .map(|m| m.as_str().trim().trim_end_matches("</v>").trim())
                        .unwrap_or("");
                    if !rest.is_empty() {
                        text_lines.push(rest.to_string());
                    }
                } else {
                    let clean_line = body.trim_end_matches("</v>").trim();
                    if !clean_line.is_empty() {
                        text_lines.push(clean_line.to_string());
                    }
                }
                i += 1;
            }
            let text = normalize_cue_text(&text_lines.join(" "));
            if !text.is_empty() {
                cues.push(TranscriptCue {
                    start_secs,
                    end_secs,
                    speaker,
                    text,
                });
            }
        }
        i += 1;
    }

    cues
}

fn extract_cues(payload: &TranscriptPayload) -> Result<Vec<TranscriptCue>, AppError> {
    if let Some(ref json) = payload.raw_json {
        return parse_json_cues(json);
    }
    if let Some(ref vtt) = payload.raw_vtt {
        return Ok(parse_vtt_cues(vtt));
    }
    Err(AppError::Extraction("No transcript content".to_string()))
}

pub fn has_cues(payload: &TranscriptPayload) -> Result<bool, AppError> {
    Ok(!extract_cues(payload)?.is_empty())
}

pub fn render_vtt(
    payload: &TranscriptPayload,
    opts: TranscriptRenderOptions,
) -> Result<String, AppError> {
    if payload.raw_json.is_none()
        && !opts.speaker_names
        && let Some(ref raw_vtt) = payload.raw_vtt
    {
        return Ok(raw_vtt
            .strip_prefix('\u{feff}')
            .unwrap_or(raw_vtt)
            .to_string());
    }
    let cues = extract_cues(payload)?;
    let mut out = String::from("WEBVTT\n\n");
    for (idx, cue) in cues.iter().enumerate() {
        let start = format_timestamp(cue.start_secs, '.');
        let end = format_timestamp(cue.end_secs, '.');
        let body = format_cue_body(cue, opts.speaker_names);
        let sp = normalize_speaker(Some(&cue.speaker));
        if sp.is_empty() {
            out.push_str(&format!("{}\n{start} --> {end}\n{body}\n\n", idx + 1));
        } else {
            out.push_str(&format!(
                "{}\n{start} --> {end}\n<v {sp}>{body}\n\n",
                idx + 1,
            ));
        }
    }
    Ok(out)
}

pub fn render_srt(
    payload: &TranscriptPayload,
    opts: TranscriptRenderOptions,
) -> Result<String, AppError> {
    let cues = extract_cues(payload)?;
    let mut out = String::new();
    for (idx, cue) in cues.iter().enumerate() {
        let start = format_timestamp(cue.start_secs, ',');
        let end = format_timestamp(cue.end_secs, ',');
        let body = format_cue_body(cue, opts.speaker_names);
        out.push_str(&format!("{}\n{start} --> {end}\n{body}\n\n", idx + 1));
    }
    Ok(out)
}

pub fn render_grouped_txt(
    payload: &TranscriptPayload,
    opts: TranscriptRenderOptions,
) -> Result<String, AppError> {
    let cues = extract_cues(payload)?;
    let mut blocks: Vec<String> = Vec::new();
    let mut current_speaker: Option<String> = None;
    let mut buffer = String::new();
    let mut block_start = 0.0_f64;

    let flush = |blocks: &mut Vec<String>, sp: &str, buf: &str, start: f64| {
        let trimmed = buf.trim();
        if trimmed.is_empty() {
            return;
        }
        let clean_sp = normalize_speaker(Some(sp));
        let line = match (opts.grouped_timestamps, !clean_sp.is_empty()) {
            (true, true) => format!("[{}] {}: {}", format_clock(start), clean_sp, trimmed),
            (true, false) => format!("[{}] {}", format_clock(start), trimmed),
            (false, true) => format!("{}: {}", clean_sp, trimmed),
            (false, false) => trimmed.to_string(),
        };
        blocks.push(line);
    };

    for cue in cues {
        if cue.text.trim().is_empty() {
            continue;
        }
        if current_speaker.as_deref() != Some(cue.speaker.as_str()) {
            if let Some(ref prev_sp) = current_speaker {
                flush(&mut blocks, prev_sp, &buffer, block_start);
            }
            current_speaker = Some(cue.speaker);
            buffer = cue.text;
            block_start = cue.start_secs;
        } else {
            if !buffer.is_empty() {
                buffer.push(' ');
            }
            buffer.push_str(&cue.text);
        }
    }

    if let Some(ref prev_sp) = current_speaker {
        flush(&mut blocks, prev_sp, &buffer, block_start);
    }

    Ok(blocks.join("\n\n"))
}

pub fn render_json(payload: &TranscriptPayload) -> Result<String, AppError> {
    if let Some(ref raw) = payload.raw_json {
        return Ok(raw.clone());
    }
    let cues = extract_cues(payload)?;
    let entries: Vec<Value> = cues
        .iter()
        .enumerate()
        .map(|(i, c)| {
            serde_json::json!({
                "id": (i + 1).to_string(),
                "startOffset": format_timestamp(c.start_secs, '.'),
                "endOffset": format_timestamp(c.end_secs, '.'),
                "speakerDisplayName": c.speaker,
                "text": c.text,
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({ "entries": entries }))
        .map_err(|e| AppError::Extraction(format!("Failed to serialize transcript JSON: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_transcript_metadata_urls_supports_subsites_and_normalizes_to_v21() {
        let sp = "https://contoso.sharepoint.com/sites/CS101/subsite/_api/v2.0/drives/b!drv/items/01ITM?version=Published";
        let (expand, coll) = build_transcript_metadata_urls(sp).unwrap();
        assert_eq!(
            expand,
            "https://contoso.sharepoint.com/sites/CS101/subsite/_api/v2.1/drives/b!drv/items/01ITM?select=media%2Ftranscripts%2CaudioTracks&%24expand=media%2Ftranscripts%2Cmedia%2FaudioTracks"
        );
        assert_eq!(
            coll,
            "https://contoso.sharepoint.com/sites/CS101/subsite/_api/v2.1/drives/b!drv/items/01ITM/media/transcripts"
        );
    }

    #[tokio::test]
    async fn fetch_transcript_metadata_falls_back_to_collection_when_expand_is_empty() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("/media/transcripts") {
                    r#"{"value":[{"temporaryDownloadUrl":"https://contoso.sharepoint.com/sub.vtt","displayName":"English","languageTag":"en-US"}]}"#
                } else {
                    r#"{"media":{}}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let client = Client::new();
        let item_url = format!("http://{addr}/sites/CS101/_api/v2.0/drives/b!drv/items/01ITM");
        let meta = fetch_transcript_metadata(&client, &item_url, None, &["tok"], None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            meta.temporary_download_url,
            "https://contoso.sharepoint.com/sub.vtt"
        );
        server.await.unwrap();
    }

    #[test]
    fn build_transcript_metadata_urls_normalizes_drive_item_to_v21() {
        let sp = "https://contoso.sharepoint.com/sites/CS101/_api/v2.0/drives/b!drv/items/01ITM?version=Published";
        let (expand, coll) = build_transcript_metadata_urls(sp).unwrap();
        assert_eq!(
            expand,
            "https://contoso.sharepoint.com/sites/CS101/_api/v2.1/drives/b!drv/items/01ITM?select=media%2Ftranscripts%2CaudioTracks&%24expand=media%2Ftranscripts%2Cmedia%2FaudioTracks"
        );
        assert_eq!(
            coll,
            "https://contoso.sharepoint.com/sites/CS101/_api/v2.1/drives/b!drv/items/01ITM/media/transcripts"
        );
    }

    #[test]
    fn parse_transcript_metadata_json_handles_all_sharepoint_shapes() {
        let expand = serde_json::json!({
            "media": {
                "transcripts": [{
                    "temporaryDownloadUrl": "https://contoso.sharepoint.com/t1",
                    "displayName": "English",
                    "languageTag": "en-US"
                }]
            }
        });
        assert_eq!(
            parse_transcript_metadata_json(&expand)
                .unwrap()
                .unwrap()
                .temporary_download_url,
            "https://contoso.sharepoint.com/t1"
        );

        let collection = serde_json::json!({
            "value": [
                { "temporaryDownloadUrl": "https://contoso.sharepoint.com/fr", "isDefault": false },
                { "temporaryDownloadUrl": "https://contoso.sharepoint.com/en", "isDefault": true }
            ]
        });
        assert_eq!(
            parse_transcript_metadata_json(&collection)
                .unwrap()
                .unwrap()
                .temporary_download_url,
            "https://contoso.sharepoint.com/en"
        );

        let empty = serde_json::json!({ "media": { "transcripts": [] } });
        assert_eq!(parse_transcript_metadata_json(&empty).unwrap(), None);
    }

    #[test]
    fn rewrite_transcript_mcas_url_rewrites_only_when_page_is_mcas() {
        assert_eq!(
            rewrite_transcript_mcas_url(
                "https://contoso.sharepoint.com/_layouts/15/download.aspx?foo=1",
                "https://contoso.sharepoint.com.mcas.ms/sites/A/video.aspx"
            ),
            "https://contoso.sharepoint.com.mcas.ms/_layouts/15/download.aspx?foo=1"
        );
        assert_eq!(
            rewrite_transcript_mcas_url(
                "https://contoso.sharepoint.com/_layouts/15/download.aspx?foo=1",
                "https://contoso.sharepoint.com/sites/A/video.aspx"
            ),
            "https://contoso.sharepoint.com/_layouts/15/download.aspx?foo=1"
        );
    }

    #[test]
    fn render_converters_produce_vtt_srt_and_grouped_txt() {
        let raw_json = r#"{
            "entries": [
                { "id": "1", "startOffset": "00:00:01.200", "endOffset": "00:00:03.500", "speakerDisplayName": "Alice", "text": "Hello" },
                { "id": "2", "startOffset": "00:00:04.000", "endOffset": "00:00:06.000", "speakerDisplayName": "Alice", "text": "world." },
                { "id": "3", "startOffset": "00:01:05.000", "endOffset": "00:01:08.250", "speakerDisplayName": "Bob", "text": "Hi Alice" }
            ]
        }"#;
        let payload = TranscriptPayload {
            raw_json: Some(raw_json.to_string()),
            raw_vtt: None,
            display_name: None,
            language_tag: None,
        };

        let vtt = render_vtt(
            &payload,
            TranscriptRenderOptions {
                speaker_names: true,
                grouped_timestamps: false,
            },
        )
        .unwrap();
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("00:00:01.200 --> 00:00:03.500\n<v Alice>Alice: Hello"));

        let srt = render_srt(
            &payload,
            TranscriptRenderOptions {
                speaker_names: false,
                grouped_timestamps: false,
            },
        )
        .unwrap();
        assert!(srt.contains("1\n00:00:01,200 --> 00:00:03,500\nHello"));

        let grouped = render_grouped_txt(
            &payload,
            TranscriptRenderOptions {
                speaker_names: false,
                grouped_timestamps: true,
            },
        )
        .unwrap();
        assert_eq!(
            grouped,
            "[00:00:01] Alice: Hello world.\n\n[00:01:05] Bob: Hi Alice"
        );
    }

    #[test]
    fn render_converters_omit_unknown_or_missing_speakers() {
        let raw_json = r#"{
            "entries": [
                { "startOffset": "00:00:01.000", "endOffset": "00:00:02.000", "speakerDisplayName": "Unknown", "text": "First line" },
                { "startOffset": "00:00:03.000", "endOffset": "00:00:04.000", "text": "Second line" },
                { "startOffset": "00:00:05.000", "endOffset": "00:00:06.000", "speakerDisplayName": "Alice", "text": "Third line" }
            ]
        }"#;
        let payload = TranscriptPayload {
            raw_json: Some(raw_json.to_string()),
            raw_vtt: None,
            display_name: None,
            language_tag: None,
        };
        let opts = TranscriptRenderOptions {
            speaker_names: true,
            grouped_timestamps: true,
        };

        let vtt = render_vtt(&payload, opts).unwrap();
        assert!(!vtt.contains("Unknown"));
        assert!(vtt.contains("00:00:01.000 --> 00:00:02.000\nFirst line\n"));
        assert!(vtt.contains("00:00:03.000 --> 00:00:04.000\nSecond line\n"));
        assert!(vtt.contains("<v Alice>Alice: Third line"));

        let srt = render_srt(&payload, opts).unwrap();
        assert!(!srt.contains("Unknown"));
        assert!(srt.contains("1\n00:00:01,000 --> 00:00:02,000\nFirst line\n"));
        assert!(srt.contains("3\n00:00:05,000 --> 00:00:06,000\nAlice: Third line\n"));

        let grouped = render_grouped_txt(&payload, opts).unwrap();
        assert_eq!(
            grouped,
            "[00:00:01] First line Second line\n\n[00:00:05] Alice: Third line"
        );
    }

    #[test]
    fn parse_json_cues_skips_empty_entries_and_clamps_backwards_end_offsets() {
        let raw_json = r#"{
            "entries": [
                { "startOffset": "00:00:01.000", "endOffset": "00:00:02.000", "text": "   " },
                { "startOffset": "00:00:05.000", "endOffset": "00:00:03.000", "text": "Line 1\n\nLine 2" }
            ]
        }"#;
        let cues = parse_json_cues(raw_json).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start_secs, 5.0);
        assert_eq!(cues[0].end_secs, 5.0);
        assert_eq!(cues[0].text, "Line 1\nLine 2");

        let payload = TranscriptPayload {
            raw_json: Some(r#"{"entries":[{"startOffset":"00:00:01.000","endOffset":"00:00:02.000","text":""}]}"#.to_string()),
            raw_vtt: None,
            display_name: None,
            language_tag: None,
        };
        assert!(!has_cues(&payload).unwrap());
    }

    #[tokio::test]
    async fn download_transcript_payload_falls_back_to_unmodified_url_when_format_query_fails() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let resp = if first_line.contains("format=") {
                    "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else {
                    let body = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nSigned VTT\n\n";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/vtt\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                };
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let client = Client::new();
        let meta = TranscriptMeta {
            temporary_download_url: format!("http://{addr}/sub.vtt?sig=abc"),
            display_name: Some("English".to_string()),
            language_tag: Some("en-US".to_string()),
        };
        let payload = download_transcript_payload(
            &client,
            &meta,
            "https://contoso.sharepoint.com/v",
            None,
            None,
        )
        .await
        .unwrap();
        assert!(payload.raw_vtt.as_deref().unwrap().contains("Signed VTT"));
        server.await.unwrap();
    }
}
