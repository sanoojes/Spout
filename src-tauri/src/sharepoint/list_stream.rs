use serde_json::Value;
use url::Url;

use crate::error::AppError;
use crate::sharepoint::g_file_info::apply_manifest_params;

pub fn is_known_donor_response(json: &Value) -> bool {
    json.get("ListSchema").is_some() && json.get("ListData").is_some()
}

fn find_row_by_file_ref<'a>(rows: &'a [Value], vid: &str) -> Option<&'a Value> {
    rows.iter()
        .find(|row| row.get("FileRef").and_then(|v| v.as_str()) == Some(vid))
}

pub fn make_direct_url(donor: &Value, vid: &str) -> Result<String, AppError> {
    let web_url = donor
        .get("WebUrl")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::Extraction("missing WebUrl in donor response".to_string()))?;
    let origin = Url::parse(web_url)?.origin().ascii_serialization();

    let list_data = donor
        .get("ListData")
        .ok_or_else(|| AppError::Extraction("missing ListData in donor response".to_string()))?;

    let mut root_folder = list_data
        .get("FilterLink")
        .and_then(|v| v.as_str())
        .and_then(|fl| {
            let dummy = Url::parse(&format!(
                "https://dummy.local/?{}",
                fl.trim_start_matches('?')
            ))
            .ok()?;
            dummy
                .query_pairs()
                .find(|(k, _)| k == "RootFolder")
                .map(|(_, val)| val.into_owned())
        })
        .unwrap_or_default();

    if root_folder.is_empty() {
        let rows = list_data
            .get("Row")
            .and_then(|v| v.as_array())
            .ok_or_else(|| AppError::Extraction("no Row array in donor response".to_string()))?;
        let row = find_row_by_file_ref(rows, vid)
            .ok_or_else(|| AppError::Extraction(format!("no matching FileRef row for {vid}")))?;
        root_folder = row
            .get("FileRef")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
    }

    if root_folder.is_empty() {
        return Err(AppError::Extraction(
            "resolved empty RootFolder".to_string(),
        ));
    }

    Ok(Url::parse(&format!("{origin}{root_folder}"))?.to_string())
}

pub fn build_sp_item_api_url(page_url: &str) -> Option<String> {
    let url_obj = Url::parse(page_url).ok()?;
    let mut segments: Vec<&str> = url_obj.path().split('/').collect();
    if segments.len() < 6 {
        return None;
    }

    let root_folder = url_obj
        .query_pairs()
        .find(|(k, _)| k == "id")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default();

    segments.pop();
    segments.pop();

    let site_root = segments.get(1)?;
    let site_name = segments.get(2)?;
    let origin = url_obj.origin().ascii_serialization();
    let mut api_url = Url::parse(&format!(
        "{origin}/{site_root}/{site_name}/_api/web/GetList(@a1)/RenderListDataAsStream"
    ))
    .ok()?;

    api_url
        .query_pairs_mut()
        .append_pair("@a1", &format!("'{}'", segments.join("/")))
        .append_pair("RootFolder", &root_folder);

    Some(api_url.to_string())
}

pub fn make_manifest_url_from_donor(
    donor: &Value,
    vid: &str,
    fallback_sp_item_url: Option<&str>,
    clean_manifest: bool,
) -> Result<Url, AppError> {
    let schema = donor
        .get("ListSchema")
        .ok_or_else(|| AppError::Extraction("missing ListSchema".to_string()))?;
    let list_data = donor
        .get("ListData")
        .ok_or_else(|| AppError::Extraction("missing ListData".to_string()))?;

    let media_base = schema
        .get(".mediaBaseUrl")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let caller_stack = schema
        .get(".callerStack")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let drive_token = schema
        .get(".driveAccessToken")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    let mut sp_item_url = list_data
        .get("CurrentFolderSpItemUrl")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    if sp_item_url.is_empty()
        && let Some(rows) = list_data.get("Row").and_then(|v| v.as_array())
        && let Some(row) = find_row_by_file_ref(rows, vid)
    {
        sp_item_url = row
            .get(".spItemUrl")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
    }

    if sp_item_url.is_empty()
        && let Some(fb) = fallback_sp_item_url
    {
        sp_item_url = fb.to_string();
    }

    let mut template = schema
        .get(".videoManifestUrl")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::Extraction("missing .videoManifestUrl template".to_string()))?
        .to_string();

    let pairs = [
        ("{.mediaBaseUrl}", media_base),
        ("{.fileType}", "mp4"),
        ("{.callerStack}", caller_stack),
        ("{.spItemUrl}", sp_item_url.as_str()),
        ("{.driveAccessToken}", drive_token),
    ];

    for (placeholder, value) in pairs {
        if value.is_empty() || !template.contains(placeholder) {
            return Err(AppError::Extraction(format!(
                "missing template value or placeholder {placeholder}"
            )));
        }
        template = template.replace(placeholder, value);
    }

    let mut url_obj = Url::parse(&template)?;
    apply_manifest_params(&mut url_obj, clean_manifest);
    Ok(url_obj)
}

pub fn make_passthrough_pdf_from_donor(
    donor: &Value,
    vid: &str,
    fallback_sp_item_url: Option<&str>,
) -> Option<(Url, String)> {
    let schema = donor.get("ListSchema")?;
    let list_data = donor.get("ListData")?;

    let media_base = schema
        .get(".mediaBaseUrl")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let caller_stack = schema
        .get(".callerStack")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let raw_token = schema
        .get(".driveAccessToken")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let access_token = raw_token.strip_prefix("access_token=").unwrap_or(raw_token);

    let mut sp_item_url = list_data
        .get("CurrentFolderSpItemUrl")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    let mut filename = String::new();
    let mut is_pdf = vid.to_ascii_lowercase().ends_with(".pdf")
        || list_data
            .get("FilterLink")
            .and_then(|v| v.as_str())
            .is_some_and(|fl| fl.to_ascii_lowercase().contains(".pdf"));

    if let Some(rows) = list_data.get("Row").and_then(|v| v.as_array())
        && let Some(row) = find_row_by_file_ref(rows, vid)
    {
        if sp_item_url.is_empty() {
            sp_item_url = row
                .get(".spItemUrl")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
        }
        if let Some(leaf) = row.get("FileLeafRef").and_then(|v| v.as_str()) {
            filename = leaf.trim().to_string();
            if filename.to_ascii_lowercase().ends_with(".pdf") {
                is_pdf = true;
            }
        }
        if row
            .get("File_x0020_Type")
            .and_then(|v| v.as_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            is_pdf = true;
        }
    }

    if !is_pdf {
        return None;
    }

    if sp_item_url.is_empty()
        && let Some(fb) = fallback_sp_item_url
    {
        sp_item_url = fb.to_string();
    }
    if sp_item_url.is_empty() {
        return None;
    }

    let base = format!("{}/transform/passthrough", media_base.trim_end_matches('/'));
    let mut url_obj = Url::parse(&base).ok()?;
    url_obj
        .query_pairs_mut()
        .append_pair("provider", "spo")
        .append_pair("inputFormat", "pdf")
        .append_pair("cs", caller_stack)
        .append_pair("docid", &sp_item_url)
        .append_pair("access_token", access_token);

    Some((url_obj, filename))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn make_direct_url_should_preserve_percent_encoding_from_filter_link() {
        let donor = json!({
            "WebUrl": "https://contoso.sharepoint.com/sites/CS101",
            "ListData": {
                "FilterLink": "?RootFolder=/sites/CS101/Shared%20Documents/Lecture1.mp4",
                "Row": []
            }
        });
        assert_eq!(
            make_direct_url(&donor, "").unwrap(),
            "https://contoso.sharepoint.com/sites/CS101/Shared%20Documents/Lecture1.mp4"
        );
    }

    #[test]
    fn make_direct_url_should_error_when_filter_link_and_row_missing() {
        let donor = json!({
            "WebUrl": "https://contoso.sharepoint.com/sites/CS101",
            "ListData": { "Row": [] }
        });
        assert!(make_direct_url(&donor, "/sites/CS101/missing.mp4").is_err());
    }

    #[test]
    fn make_manifest_url_from_donor_should_substitute_placeholders() {
        let donor = json!({
            "ListSchema": {
                ".videoManifestUrl": "{.mediaBaseUrl}/transform/videomanifest?file={.fileType}&cs={.callerStack}&sp={.spItemUrl}&at={.driveAccessToken}",
                ".mediaBaseUrl": "https://media.svc.ms",
                ".callerStack": "cs1",
                ".driveAccessToken": "tok1"
            },
            "ListData": {
                "CurrentFolderSpItemUrl": "https://contoso.sharepoint.com/_api/v2.0/drives/d/items/i"
            }
        });
        let url = make_manifest_url_from_donor(&donor, "", None, true).unwrap();
        assert_eq!(url.path(), "/transform/videomanifest");
    }

    #[test]
    fn make_passthrough_pdf_from_donor_should_build_passthrough_url() {
        let donor = json!({
            "ListSchema": {
                ".mediaBaseUrl": "https://germanywestcentral1-mediap.svc.ms",
                ".callerStack": "fFNQTw",
                ".driveAccessToken": "access_token=v1.tok"
            },
            "ListData": {
                "CurrentFolderSpItemUrl": "https://contoso.sharepoint.com/_api/v2.0/drives/d/items/i?version=Published",
                "Row": [
                    {
                        "FileRef": "/sites/CS/Reading.pdf",
                        "FileLeafRef": "Reading.pdf",
                        "File_x0020_Type": "pdf"
                    }
                ]
            }
        });
        let (url, name) =
            make_passthrough_pdf_from_donor(&donor, "/sites/CS/Reading.pdf", None).unwrap();
        assert_eq!(url.path(), "/transform/passthrough");
        assert_eq!(name, "Reading.pdf");
        assert!(
            url.query_pairs()
                .any(|(k, v)| k == "access_token" && v == "v1.tok")
        );
    }
}
