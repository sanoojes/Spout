use std::sync::LazyLock;

use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use reqwest::Client;
use url::Url;

use crate::error::AppError;

pub static FOLDER_URL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"/:f:/[a-z]/([a-zA-Z0-9_\-\.]+)/([^/]+)").expect("static regex is valid")
});
static FOLDER_API_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"/:f:/[a-z]/([a-zA-Z0-9]+)/([^/]+)/(.*)").expect("static regex is valid")
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderVideoItem {
    pub url: String,
    pub created_ts: i64,
    pub modified_ts: i64,
}

pub fn make_folder_api_url(folder_url: &str, item_type: &str) -> Result<String, AppError> {
    let url_obj = Url::parse(folder_url)?;
    let origin = url_obj.origin().ascii_serialization();
    let api_path = FOLDER_API_RE.replace(
        url_obj.path(),
        format!("/$1/$2/_api/web/GetFolderByServerRelativeUrl('$3')/{item_type}"),
    );
    Ok(format!("{origin}{api_path}"))
}

fn extract_pre_xml_if_wrapped(content: &str) -> &str {
    if let Some(start) = content.find("<pre>") {
        let rest = &content[start + 5..];
        if let Some(end) = rest.find("</pre>") {
            return &rest[..end];
        }
    }
    content
}

pub fn parse_folders_xml(xml_or_html: &str) -> Result<Vec<String>, AppError> {
    let xml = extract_pre_xml_if_wrapped(xml_or_html);
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut folders = Vec::new();
    let mut in_entry = false;
    let mut in_name = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"entry" => in_entry = true,
                b"d:Name" if in_entry => in_name = true,
                _ => {}
            },
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"entry" => {
                    in_entry = false;
                    in_name = false;
                }
                b"d:Name" => in_name = false,
                _ => {}
            },
            Ok(Event::Text(e)) if in_entry && in_name => {
                let text = e.unescape()?;
                if !text.is_empty() {
                    folders.push(text.into_owned());
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(AppError::Xml(e)),
            _ => {}
        }
        buf.clear();
    }

    Ok(folders)
}

fn parse_iso_timestamp(ts: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(ts)
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0)
}

pub fn parse_files_xml(
    xml_or_html: &str,
    url_origin: &str,
) -> Result<Vec<FolderVideoItem>, AppError> {
    let xml = extract_pre_xml_if_wrapped(xml_or_html);
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut items = Vec::new();
    let mut in_entry = false;
    let mut active_tag: Option<&'static str> = None;
    let mut rel_url = String::new();
    let mut created = String::new();
    let mut modified = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                b"entry" => {
                    in_entry = true;
                    rel_url.clear();
                    created.clear();
                    modified.clear();
                }
                b"d:ServerRelativeUrl" if in_entry => active_tag = Some("url"),
                b"d:TimeCreated" if in_entry => active_tag = Some("created"),
                b"d:TimeLastModified" if in_entry => active_tag = Some("modified"),
                _ => {}
            },
            Ok(Event::End(e)) => match e.name().as_ref() {
                b"entry" => {
                    if !rel_url.is_empty() && rel_url.to_lowercase().ends_with(".mp4") {
                        items.push(FolderVideoItem {
                            url: format!("{url_origin}{rel_url}"),
                            created_ts: parse_iso_timestamp(&created),
                            modified_ts: parse_iso_timestamp(&modified),
                        });
                    }
                    in_entry = false;
                    active_tag = None;
                }
                b"d:ServerRelativeUrl" | b"d:TimeCreated" | b"d:TimeLastModified" => {
                    active_tag = None;
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_entry => {
                if let Some(tag) = active_tag {
                    let text = e.unescape()?;
                    match tag {
                        "url" => rel_url.push_str(&text),
                        "created" => created.push_str(&text),
                        "modified" => modified.push_str(&text),
                        _ => {}
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(AppError::Xml(e)),
            _ => {}
        }
        buf.clear();
    }

    Ok(items)
}

/// Sorts discovered folder video URLs according to user selection (`0`: none, `1`: created, `2`: modified, `3`: alphabetical).
pub fn sort_folder_videos(mut list: Vec<FolderVideoItem>, sort_type: u8) -> Vec<String> {
    match sort_type {
        1 => list.sort_by_key(|v| v.created_ts),
        2 => list.sort_by_key(|v| v.modified_ts),
        3 => list.sort_by(|a, b| a.url.cmp(&b.url)),
        _ => {}
    }
    list.into_iter().map(|v| v.url).collect()
}

pub async fn fetch_videos_in_folder(
    client: &Client,
    cookie_header: &str,
    page_url: &str,
    recursive: bool,
) -> Result<Vec<FolderVideoItem>, AppError> {
    let clean = page_url.trim_end_matches('/');
    let url_origin = Url::parse(clean)?.origin().ascii_serialization();
    let mut video_list = Vec::new();
    let mut stack = vec![clean.to_string()];

    while let Some(current_dir) = stack.pop() {
        if recursive {
            let folders_api = make_folder_api_url(&current_dir, "Folders")?;
            let resp = client
                .get(&folders_api)
                .header("Cookie", cookie_header)
                .send()
                .await?;
            let body = resp.text().await?;
            let sub_folders = parse_folders_xml(&body)?;
            for sub in sub_folders.into_iter().rev() {
                stack.push(format!("{current_dir}/{sub}"));
            }
        }

        let files_api = make_folder_api_url(&current_dir, "Files")?;
        let resp = client
            .get(&files_api)
            .header("Cookie", cookie_header)
            .send()
            .await?;
        let body = resp.text().await?;
        video_list.extend(parse_files_xml(&body, &url_origin)?);
    }

    Ok(video_list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn make_folder_api_url_should_convert_sharing_url_to_rest_endpoint() {
        let actual = make_folder_api_url(
            "https://contoso.sharepoint.com/:f:/r/sites/Course/Shared%20Documents/Week1",
            "Files",
        )
        .unwrap();
        assert_eq!(
            actual,
            "https://contoso.sharepoint.com/sites/Course/_api/web/GetFolderByServerRelativeUrl('Shared%20Documents/Week1')/Files"
        );
    }

    #[test]
    fn parse_folders_xml_should_extract_folder_names() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?><feed><entry><content><m:properties><d:Name>Week 1</d:Name></m:properties></content></entry></feed>"#;
        assert_eq!(parse_folders_xml(xml).unwrap(), vec!["Week 1"]);
    }

    #[test]
    fn parse_files_xml_should_keep_only_mp4_entries_case_insensitively() {
        let files_xml = r#"<?xml version="1.0" encoding="utf-8"?><feed>
            <entry><content><m:properties>
                <d:ServerRelativeUrl>/sites/CS/doc.pdf</d:ServerRelativeUrl>
                <d:TimeCreated>2025-01-01T00:00:00Z</d:TimeCreated>
                <d:TimeLastModified>2025-01-02T00:00:00Z</d:TimeLastModified>
            </m:properties></content></entry>
            <entry><content><m:properties>
                <d:ServerRelativeUrl>/sites/CS/vid.MP4</d:ServerRelativeUrl>
                <d:TimeCreated>2025-02-01T00:00:00Z</d:TimeCreated>
                <d:TimeLastModified>2025-02-03T00:00:00Z</d:TimeLastModified>
            </m:properties></content></entry>
        </feed>"#;
        let files = parse_files_xml(files_xml, "https://contoso.sharepoint.com").unwrap();
        assert_eq!(files.len(), 1);
    }
}
