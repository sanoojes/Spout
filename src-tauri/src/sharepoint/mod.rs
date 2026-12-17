pub mod chromium;
pub mod extractor_window;
pub mod folder_api;
pub mod g_file_info;
pub mod list_stream;
pub mod status_server;
pub mod transcripts;

use serde::{Deserialize, Serialize};

use crate::sharepoint::transcripts::TranscriptPayload;
use crate::state::OutputFormat;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthCookies {
    pub rtfa: String,
    pub fedauth: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectFallback {
    pub media_url: String,
    pub cookies: AuthCookies,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedVideoData {
    pub media_url: String,
    pub title: String,
    pub cookies: Option<AuthCookies>,
    pub direct_fallback: Option<DirectFallback>,
    pub detected_format: Option<OutputFormat>,
    pub http_headers: Vec<(String, String)>,
    pub expected_size: Option<u64>,
    pub transcript: Option<TranscriptPayload>,
    pub transcript_warning: Option<String>,
}
