//! A short clip of a Steam game from its store trailer, for themes that play the game's video
//! (`{art.video}`). The store lists trailers as HLS streams only (`appdetails` → `movies[]` →
//! `hls_h264`): a master playlist naming video variants by bit rate, each a media playlist of an
//! init segment and a few seconds' fragmented-MP4 chunks, with the sound in a playlist of its
//! own. The init segment and the first chunks of one variant, joined, are one silent MP4 that
//! the video player reads as it is: nothing is converted.
//!
//! Pure parsing and planning here; the download is the metadata worker's (its HTTP client,
//! throttle and allow-list).

use serde_json::Value;
use std::path::{Path, PathBuf};

/// Highest bit rate taken (about 720p): a background clip, not the trailer at full size.
pub const MAX_BANDWIDTH: u64 = 2_700_000;
/// How much of the trailer is kept.
pub const CLIP_SECS: f32 = 30.0;
/// Most bytes a clip may take, init segment included.
pub const MAX_CLIP_BYTES: u64 = 16 * 1024 * 1024;
/// Most bytes one playlist may take.
pub const MAX_PLAYLIST_BYTES: u64 = 256 * 1024;

/// Where the clip of Steam app `appid` is kept in the clips folder (`art::video::clips_dir`),
/// shared by every game that is that app.
pub fn clip_path(dir: &Path, appid: u32) -> PathBuf {
    dir.join(format!("steam-{appid}.mp4"))
}

/// The failure marker's name for app `appid` (`rich::media::mark_failed`).
pub fn stem(appid: u32) -> String {
    format!("steam-{appid}")
}

/// The master playlist of the game's store trailer: the one the store highlights first, else
/// the first. None: the store has no trailer for it (or `body` isn't an `appdetails` answer).
pub fn trailer_playlist(body: &[u8], appid: u32) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let data = v.get(appid.to_string())?.get("data")?;
    let movies = data.get("movies")?.as_array()?;
    fn hls(m: &Value) -> Option<&str> {
        m.get("hls_h264").and_then(Value::as_str).filter(|u| u.starts_with("https://"))
    }
    let highlighted = movies.iter().find(|m| m.get("highlight").and_then(Value::as_bool) == Some(true));
    highlighted.and_then(hls).or_else(|| movies.iter().find_map(hls)).map(str::to_string)
}

/// One video variant of a master playlist.
#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub bandwidth: u64,
    pub uri: String,
}

/// The value of `KEY=` in an attribute list (`BANDWIDTH=1400000,CODECS="avc1…,mp4a…"`).
fn attr<'a>(list: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = list;
    while !rest.is_empty() {
        let (name, after) = rest.split_once('=')?;
        let (value, next) = if let Some(q) = after.strip_prefix('"') {
            let end = q.find('"')?;
            (&q[..end], q[end + 1..].trim_start_matches(','))
        } else {
            match after.split_once(',') {
                Some((v, n)) => (v, n),
                None => (after, ""),
            }
        };
        if name.trim() == key {
            return Some(value);
        }
        rest = next;
    }
    None
}

/// `uri` as an address, relative to the playlist at `base` (its query isn't carried over).
pub fn resolve(base: &str, uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.starts_with("https://") {
        return Some(uri.to_string());
    }
    if uri.is_empty() || uri.contains("://") || uri.starts_with('/') || uri.split('/').any(|p| p == "..") {
        return None;
    }
    let base = base.split(['?', '#']).next()?;
    let dir = &base[..base.rfind('/')? + 1];
    Some(format!("{dir}{uri}"))
}

/// The video variants of a master playlist, as addresses.
pub fn variants(master: &str, base: &str) -> Vec<Variant> {
    let mut out = vec![];
    let mut lines = master.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let Some(list) = line.strip_prefix("#EXT-X-STREAM-INF:") else { continue };
        let Some(uri) = lines.find(|l| !l.is_empty() && !l.starts_with('#')) else { break };
        let bandwidth = attr(list, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(u64::MAX);
        if let Some(uri) = resolve(base, uri) {
            out.push(Variant { bandwidth, uri });
        }
    }
    out
}

/// The variant a background clip is made from: the highest bit rate up to `MAX_BANDWIDTH`, else
/// the lowest there is.
pub fn pick(variants: &[Variant]) -> Option<&Variant> {
    variants
        .iter()
        .filter(|v| v.bandwidth <= MAX_BANDWIDTH)
        .max_by_key(|v| v.bandwidth)
        .or_else(|| variants.iter().min_by_key(|v| v.bandwidth))
}

/// What of a media playlist makes the clip: its init segment and the first chunks, up to
/// `CLIP_SECS`.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub init: String,
    pub chunks: Vec<String>,
}

/// The plan for a media playlist, or None when it isn't one a clip can be made of: encrypted,
/// without an init segment (MPEG-TS chunks), or empty.
pub fn plan(media: &str, base: &str) -> Option<Plan> {
    let mut init = None;
    let mut chunks = vec![];
    let mut secs = 0.0f32;
    let mut next_len = None;
    for line in media.lines().map(str::trim) {
        if let Some(key) = line.strip_prefix("#EXT-X-KEY:") {
            if attr(key, "METHOD") != Some("NONE") {
                return None;
            }
        } else if let Some(map) = line.strip_prefix("#EXT-X-MAP:") {
            init = Some(resolve(base, attr(map, "URI")?)?);
        } else if let Some(inf) = line.strip_prefix("#EXTINF:") {
            next_len = inf.split(',').next().and_then(|d| d.trim().parse::<f32>().ok());
        } else if !line.is_empty() && !line.starts_with('#') {
            if secs >= CLIP_SECS {
                break;
            }
            chunks.push(resolve(base, line)?);
            secs += next_len.take().unwrap_or(CLIP_SECS);
        }
    }
    let init = init?;
    (!chunks.is_empty()).then_some(Plan { init, chunks })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://video.akamai.steamstatic.com/store_trailers/620/3746/0f4b/1750108721/";

    fn master() -> String {
        [
            "#EXTM3U",
            "#EXT-X-VERSION:7",
            "#EXT-X-INDEPENDENT-SEGMENTS",
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"Default\",AUTOSELECT=YES,DEFAULT=YES,URI=\"hls_264_4_audio.m3u8\"",
            "#EXT-X-STREAM-INF:BANDWIDTH=5800000,RESOLUTION=1920x1080,CODECS=\"avc1.640029,mp4a.40.2\",FRAME-RATE=30,AUDIO=\"audio\"",
            "hls_264_0_video.m3u8",
            "#EXT-X-STREAM-INF:BANDWIDTH=2600000,RESOLUTION=1280x720,CODECS=\"avc1.640029,mp4a.40.2\",FRAME-RATE=30,AUDIO=\"audio\"",
            "hls_264_1_video.m3u8",
            "#EXT-X-STREAM-INF:BANDWIDTH=1000000,RESOLUTION=640x360,CODECS=\"avc1.640029,mp4a.40.2\",FRAME-RATE=30,AUDIO=\"audio\"",
            "hls_264_3_video.m3u8",
        ]
        .join("\n")
    }

    fn media(chunks: usize, last: &str) -> String {
        let mut l = vec![
            "#EXTM3U".to_string(),
            "#EXT-X-VERSION:7".into(),
            "#EXT-X-TARGETDURATION:3".into(),
            "#EXT-X-MEDIA-SEQUENCE:0".into(),
            "#EXT-X-MAP:URI=\"dash_h264/init-stream1.m4s\"".into(),
        ];
        for i in 1..=chunks {
            l.push(if i == chunks { format!("#EXTINF:{last},") } else { "#EXTINF:3,".into() });
            l.push(format!("dash_h264/chunk-stream1-{i:05}.m4s"));
        }
        l.push("#EXT-X-ENDLIST".into());
        l.join("\n")
    }

    #[test]
    fn the_highlighted_trailer_is_taken_first() {
        let body = br#"{"620":{"success":true,"data":{"movies":[
            {"id":1,"highlight":false,"hls_h264":"https://video.akamai.steamstatic.com/a/hls_264_master.m3u8?t=1"},
            {"id":2,"highlight":true,"hls_h264":"https://video.akamai.steamstatic.com/b/hls_264_master.m3u8?t=2"}]}}}"#;
        assert_eq!(
            trailer_playlist(body, 620).as_deref(),
            Some("https://video.akamai.steamstatic.com/b/hls_264_master.m3u8?t=2")
        );
        let none = br#"{"620":{"success":true,"data":{"name":"x"}}}"#;
        assert_eq!(trailer_playlist(none, 620), None);
        let plain = br#"{"620":{"success":true,"data":{"movies":[{"hls_h264":"http://x/m.m3u8"}]}}}"#;
        assert_eq!(trailer_playlist(plain, 620), None, "https only");
        assert_eq!(trailer_playlist(b"<html>", 620), None);
    }

    #[test]
    fn the_variant_is_about_720p_and_never_audio() {
        let master_url = format!("{BASE}hls_264_master.m3u8?t=1682715616");
        let v = variants(&master(), &master_url);
        assert_eq!(v.len(), 3, "{v:?}");
        assert_eq!(pick(&v).unwrap().uri, format!("{BASE}hls_264_1_video.m3u8"));
        // Only bigger ones: the smallest of them.
        let big =
            [Variant { bandwidth: 9_000_000, uri: "a".into() }, Variant { bandwidth: 5_000_000, uri: "b".into() }];
        assert_eq!(pick(&big).unwrap().uri, "b");
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn a_clip_is_the_init_segment_and_the_first_thirty_seconds() {
        let url = format!("{BASE}hls_264_1_video.m3u8");
        let p = plan(&media(36, "0.6"), &url).unwrap();
        assert_eq!(p.init, format!("{BASE}dash_h264/init-stream1.m4s"));
        assert_eq!(p.chunks.len(), 10, "ten 3-second chunks");
        assert_eq!(p.chunks[0], format!("{BASE}dash_h264/chunk-stream1-00001.m4s"));
        // A trailer shorter than that: all of it.
        assert_eq!(plan(&media(4, "1.5"), &url).unwrap().chunks.len(), 4);
    }

    #[test]
    fn playlists_a_clip_cant_be_made_of_are_refused() {
        let url = format!("{BASE}v.m3u8");
        let key = media(5, "3").replace("#EXT-X-MAP", "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXT-X-MAP");
        assert_eq!(plan(&key, &url), None, "encrypted");
        let ts = "#EXTM3U\n#EXTINF:3,\nchunk1.ts\n#EXT-X-ENDLIST\n";
        assert_eq!(plan(ts, &url), None, "no init segment");
        let away = media(2, "3").replace("dash_h264/chunk-stream1-00002.m4s", "../../other/x.m4s");
        assert_eq!(plan(&away, &url), None, "nothing outside the trailer's folder");
        assert_eq!(resolve(&url, "http://elsewhere/x.m4s"), None);
        assert_eq!(resolve(&url, "/x.m4s"), None);
    }
}
