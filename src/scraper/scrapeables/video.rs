use anyhow::{Context, Error, Result};
use reqwest::Client;
use reqwest::Url;
use serde::Deserialize;
use uuid::Uuid;

use crate::scraper::scrapable::{Scrapeable, TransientScrapeable};
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::scraper::scrape_type::ScrapeType;
use crate::scraper::scrapeables::request::request_page;

/// An episode of an Opencast series, whose player page lists its streams.
#[derive(Debug)]
pub struct IliasVideo {
    pub parent: Option<Uuid>,
    pub order_index: usize,
    pub url: Url,
    pub name: String,
}

#[derive(Debug, Deserialize)]
struct Stream {
    /// e.g. "presenter" or "presentation"
    content: Option<String>,
    sources: Sources,
}

#[derive(Debug, Deserialize)]
struct Sources {
    #[serde(default)]
    hls: Vec<Source>,
}

#[derive(Debug, Deserialize)]
struct Source {
    src: String,
}

#[async_trait::async_trait]
impl Scrapeable for IliasVideo {
    async fn scrape(
        &self,
        client: &Client,
        _scrape_options: &ScrapeOptions,
    ) -> Result<(ScrapeObject, Vec<Box<dyn Scrapeable + Send + Sync>>), Error> {
        let text = request_page(self.url.as_str(), client).await?;
        let streams = parse_streams(&text)?;

        match streams.as_slice() {
            [(_, url)] => Ok((
                ScrapeObject::new(
                    self.order_index,
                    self.parent,
                    ScrapeType::Video,
                    url.clone(),
                    self.name.clone(),
                ),
                vec![],
            )),
            // e.g. the camera and the slides, which are saved next to each other in a folder
            _ => {
                let folder = ScrapeObject::new(
                    self.order_index,
                    self.parent,
                    ScrapeType::Folder,
                    self.url.clone(),
                    self.name.clone(),
                );
                let children = streams
                    .into_iter()
                    .enumerate()
                    .map(|(order_index, (name, url))| {
                        Box::new(TransientScrapeable {
                            parent: Some(folder.id),
                            order_index,
                            item_type: ScrapeType::Video,
                            url,
                            name,
                            revision: None,
                        }) as Box<dyn Scrapeable + Send + Sync>
                    })
                    .collect();
                Ok((folder, children))
            }
        }
    }

    fn get_url(&self) -> Url {
        self.url.clone()
    }
}

/// The name and HLS playlist of each stream of the video on a player page.
fn parse_streams(text: &str) -> Result<Vec<(String, Url)>> {
    let (_, rest) = text
        .split_once("\"streams\":")
        .context("Failed to find the video streams in the page text")?;
    let streams: Vec<Stream> = serde_json::Deserializer::from_str(rest)
        .into_iter()
        .next()
        .context("Failed to find the video streams in the page text")?
        .context("Failed to parse the video streams")?;

    let streams: Vec<(String, Url)> = streams
        .into_iter()
        .enumerate()
        .filter_map(|(index, stream)| {
            let source = stream.sources.hls.into_iter().next()?;
            let url = Url::parse(&source.src).ok()?;
            let name = stream
                .content
                .filter(|content| !content.trim().is_empty())
                .unwrap_or_else(|| format!("stream {}", index.saturating_add(1)));
            Some((name, url))
        })
        .collect();

    if streams.is_empty() {
        anyhow::bail!("The video has no stream that can be downloaded");
    }
    Ok(streams)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_streams_from_player_page() {
        let text = r#"<script>il.Opencast.Paella.init({"streams":[{"type":"video","content":"presentation","sources":{"hls":[{"src":"https:\/\/streamer.example.org\/vod\/smil:a_presentation.smil\/playlist.m3u8","mimetype":"application\/x-mpegURL"}],"dash":[{"src":"https:\/\/streamer.example.org\/a.mpd"}]}},{"content":"presenter","sources":{"hls":[{"src":"https:\/\/streamer.example.org\/b.m3u8"}]}},{"sources":{"dash":[]}}],"metadata":{"title":"x"}});</script>"#;

        let streams = parse_streams(text).unwrap();
        assert_eq!(
            streams
                .iter()
                .map(|(name, url)| (name.as_str(), url.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (
                    "presentation",
                    "https://streamer.example.org/vod/smil:a_presentation.smil/playlist.m3u8"
                ),
                ("presenter", "https://streamer.example.org/b.m3u8"),
            ]
        );
        assert!(parse_streams(r#"{"streams":[{"sources":{}}]}"#).is_err());
        assert!(parse_streams("<html></html>").is_err());
    }
}
