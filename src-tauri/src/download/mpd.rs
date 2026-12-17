use std::sync::LazyLock;

use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use reqwest::Client;

static ISO_DUR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^P(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+(?:\.\d+)?)S)?)?$")
        .expect("static ISO-8601 duration regex is valid")
});

pub fn parse_iso8601_duration_seconds(raw: &str) -> u64 {
    let Some(caps) = ISO_DUR_RE.captures(raw.trim()) else {
        return 0;
    };
    let days: f64 = caps
        .get(1)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0.0);
    let hours: f64 = caps
        .get(2)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0.0);
    let mins: f64 = caps
        .get(3)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0.0);
    let secs: f64 = caps
        .get(4)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0.0);

    (days * 86400.0 + hours * 3600.0 + mins * 60.0 + secs).ceil() as u64
}

pub fn parse_mpd_duration_seconds(xml: &str) -> u64 {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e) | Event::Empty(e)) if e.name().as_ref() == b"MPD" => {
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == b"mediaPresentationDuration"
                        && let Ok(val) = attr.unescape_value()
                    {
                        return parse_iso8601_duration_seconds(&val);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    0
}

pub async fn fetch_mpd_duration_seconds(client: &Client, manifest_url: &str) -> u64 {
    match client.get(manifest_url).send().await {
        Ok(resp) if resp.status().is_success() => match resp.text().await {
            Ok(xml) => parse_mpd_duration_seconds(&xml),
            Err(_) => 0,
        },
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_iso8601_duration_should_round_fractional_seconds_up() {
        assert_eq!(parse_iso8601_duration_seconds("PT1H2M3.2S"), 3724);
    }

    #[test]
    fn parse_mpd_duration_should_read_media_presentation_duration_attribute() {
        let mpd = r#"<?xml version="1.0"?><MPD mediaPresentationDuration="PT12M30.4S"></MPD>"#;
        assert_eq!(parse_mpd_duration_seconds(mpd), 751);
    }
}
