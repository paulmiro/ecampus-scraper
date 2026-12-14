use anyhow::{Context, Error, Result};
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::Client;
use std::path::PathBuf;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::tree::downloadable::PARTIAL_SUFFIX;

/// How often a segment is requested before the download is given up.
const SEGMENT_ATTEMPTS: u32 = 3;

/// The segments of an HLS stream, in order.
#[derive(Debug, PartialEq, Eq)]
struct Segments {
    /// For fragmented MP4 streams, the segment that has to come first
    init: Option<Url>,
    media: Vec<Url>,
}

impl Segments {
    fn extension(&self) -> &'static str {
        if self.init.is_some() { "mp4" } else { "ts" }
    }
}

/// Downloads the HLS stream of `playlist` in its best quality into a single file named
/// `name`, with the extension of its segments' container format.
pub(crate) async fn download_hls(
    client: &Client,
    playlist: Url,
    name: &str,
    path: PathBuf,
) -> Result<(), Error> {
    let text = fetch_text(client, &playlist).await?;
    let (playlist, text) = match best_variant(&text, &playlist)? {
        Some(variant) => {
            let text = fetch_text(client, &variant).await?;
            (variant, text)
        }
        None => (playlist, text),
    };
    let segments = parse_segments(&text, &playlist)?;

    let file_name = format!("{}.{}", name, segments.extension());
    let file_loc = path.join(&file_name);
    // like other downloads, the file only gets its name once it is complete
    let partial_loc = path.join(file_name + PARTIAL_SUFFIX);
    let mut file = File::create(&partial_loc)
        .await
        .with_context(|| format!("Could not create {:?}", partial_loc))?;

    let all: Vec<&Url> = segments.init.iter().chain(&segments.media).collect();
    let pb = ProgressBar::new(u64::try_from(all.len()).unwrap_or(u64::MAX));
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{bar:40.cyan/blue} {pos}/{len} segments, {msg} ({eta})")
            .context("Invalid progress bar template")?,
    );

    let mut bytes: u64 = 0;
    for segment in all {
        let data = fetch_segment(client, segment).await?;
        file.write_all(&data)
            .await
            .context("Error writing downloaded video")?;
        bytes = bytes.saturating_add(u64::try_from(data.len()).unwrap_or(u64::MAX));
        pb.set_message(indicatif::HumanBytes(bytes).to_string());
        pb.inc(1);
    }

    file.flush()
        .await
        .context("Error writing downloaded video")?;
    tokio::fs::rename(&partial_loc, &file_loc)
        .await
        .with_context(|| format!("Could not move download to {:?}", file_loc))?;

    pb.finish();
    println!();
    Ok(())
}

async fn fetch_text(client: &Client, url: &Url) -> Result<String> {
    client
        .get(url.clone())
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .with_context(|| format!("Could not load the video playlist {}", url))?
        .text()
        .await
        .with_context(|| format!("Could not load the video playlist {}", url))
}

async fn fetch_segment(client: &Client, url: &Url) -> Result<Vec<u8>> {
    let mut attempt: u32 = 1;
    loop {
        let result = async {
            client
                .get(url.clone())
                .send()
                .await?
                .error_for_status()?
                .bytes()
                .await
        }
        .await;

        match result {
            Ok(data) => return Ok(data.to_vec()),
            Err(error) if attempt >= SEGMENT_ATTEMPTS => {
                return Err(error).with_context(|| format!("Could not download {}", url));
            }
            Err(_) => attempt = attempt.saturating_add(1),
        }
    }
}

/// The variant with the highest bandwidth, if `text` is a master playlist.
fn best_variant(text: &str, base: &Url) -> Result<Option<Url>> {
    let mut best: Option<(u64, &str)> = None;
    let mut lines = text.lines().map(str::trim);

    while let Some(line) = lines.next() {
        let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") else {
            continue;
        };
        let bandwidth = attribute(attributes, "BANDWIDTH")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let Some(uri) = lines.find(|line| !line.is_empty() && !line.starts_with('#')) else {
            break;
        };
        if best.is_none_or(|(best, _)| bandwidth > best) {
            best = Some((bandwidth, uri));
        }
    }

    best.map(|(_, uri)| base.join(uri).context("Invalid video playlist URL"))
        .transpose()
}

fn parse_segments(text: &str, base: &Url) -> Result<Segments> {
    let mut init = None;
    let mut media = Vec::new();

    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if let Some(attributes) = line.strip_prefix("#EXT-X-KEY:") {
            if attribute(attributes, "METHOD").is_some_and(|method| method != "NONE") {
                anyhow::bail!("The video is encrypted, which is not supported");
            }
        } else if let Some(attributes) = line.strip_prefix("#EXT-X-MAP:") {
            let uri = attribute(attributes, "URI").context("Video playlist has an invalid map")?;
            init = Some(base.join(uri).context("Invalid video segment URL")?);
        } else if !line.starts_with('#') {
            media.push(base.join(line).context("Invalid video segment URL")?);
        }
    }

    if media.is_empty() {
        anyhow::bail!("The video playlist has no segments");
    }
    Ok(Segments { init, media })
}

/// The value of `name` in an attribute list like `BANDWIDTH=1,URI="a.mp4"`.
fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attributes;
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=')?;
        let (value, after) = match after.strip_prefix('"') {
            Some(quoted) => {
                let (value, after) = quoted.split_once('"')?;
                (value, after.strip_prefix(',').unwrap_or(after))
            }
            None => after.split_once(',').unwrap_or((after, "")),
        };
        if key.trim() == name {
            return Some(value);
        }
        rest = after;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://streamer.example.org/vod/smil:a.smil/playlist.m3u8").unwrap()
    }

    #[test]
    fn picks_the_variant_with_the_highest_bandwidth() {
        let master = "#EXTM3U\n#EXT-X-VERSION:3\n\
            #EXT-X-STREAM-INF:BANDWIDTH=152426,RESOLUTION=854x516\nchunklist_b152426.m3u8\n\
            #EXT-X-STREAM-INF:CODECS=\"avc1.4d401f,mp4a.40.2\",BANDWIDTH=246409\nchunklist_b246409.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=50000\n/other/low.m3u8\n";

        assert_eq!(
            best_variant(master, &base()).unwrap().unwrap().as_str(),
            "https://streamer.example.org/vod/smil:a.smil/chunklist_b246409.m3u8"
        );
        assert_eq!(
            best_variant("#EXTM3U\nmedia_0.ts\n", &base()).unwrap(),
            None
        );
    }

    #[test]
    fn parses_segments() {
        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:14\n#EXT-X-KEY:METHOD=NONE\n\
            #EXTINF:12.0,\nmedia_0.ts\n#EXTINF:5.04,\nmedia_1.ts\n#EXT-X-ENDLIST\n";
        let segments = parse_segments(media, &base()).unwrap();

        assert_eq!(segments.init, None);
        assert_eq!(segments.extension(), "ts");
        assert_eq!(
            segments.media.iter().map(Url::as_str).collect::<Vec<_>>(),
            vec![
                "https://streamer.example.org/vod/smil:a.smil/media_0.ts",
                "https://streamer.example.org/vod/smil:a.smil/media_1.ts"
            ]
        );
    }

    #[test]
    fn parses_fragmented_mp4_and_refuses_encryption() {
        let media =
            "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"1@0\"\n#EXTINF:6,\nseg_0.m4s\n";
        let segments = parse_segments(media, &base()).unwrap();
        assert_eq!(
            segments.init.unwrap().as_str(),
            "https://streamer.example.org/vod/smil:a.smil/init.mp4"
        );

        let encrypted = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n#EXTINF:6,\nseg_0.ts\n";
        assert!(parse_segments(encrypted, &base()).is_err());
        assert!(parse_segments("#EXTM3U\n#EXT-X-ENDLIST\n", &base()).is_err());
    }
}
