use anyhow::{Context, Error, Result};
use reqwest::Client;
use reqwest::Url;
use uuid::Uuid;

use crate::ecampus::base_url;
use crate::scraper::scrapable::{Scrapeable, build_scrapeable};
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::scraper::scrape_type::ScrapeType;
use crate::scraper::scrapeables::request::request_page;
use crate::utils::sanitize::sanitize_name;
use crate::utils::{between, selector};

#[derive(Debug)]
pub struct IliasMediaLibrary {
    pub parent: Option<Uuid>,
    pub order_index: usize,
    pub url: Url,
    pub name: String,
}

#[async_trait::async_trait]
impl Scrapeable for IliasMediaLibrary {
    async fn scrape(
        &self,
        client: &Client,
        scrape_options: &ScrapeOptions,
    ) -> Result<(ScrapeObject, Vec<Box<dyn Scrapeable + Send + Sync>>), Error> {
        let result = ScrapeObject::new(
            self.order_index,
            self.parent,
            ScrapeType::MediaLibrary,
            self.url.clone(),
            self.name.clone(),
        );

        if !scrape_options.videos {
            return Ok((result, vec![]));
        }

        let text = request_page(self.url.as_str(), client).await?;

        let query = between(&text, "url: '/ilias.php", "&async=true'")
            .context("Failed to find the media library url in the page text")?;
        let async_url = base_url()?
            .join(&format!("ilias.php{}&async=true", query))
            .context("Invalid media library url")?;

        let text = request_page(async_url.as_str(), client).await?;
        let document = scraper::Html::parse_document(&text);

        let links: Vec<Box<dyn Scrapeable + Send + Sync>> = parse_episodes(&document)?
            .into_iter()
            .enumerate()
            .filter_map(|(idx, (url, name))| {
                build_scrapeable(idx, result.id.into(), url, name, None, scrape_options)
            })
            .collect();

        Ok((result, links))
    }

    fn get_url(&self) -> Url {
        self.url.clone()
    }
}

/// The player link and file name of each episode in the table of a series.
fn parse_episodes(document: &scraper::Html) -> Result<Vec<(String, String)>> {
    let row_selector = selector("table.table>tbody>tr")?;
    let button_selector = selector("div.btn-group-vertical > a")?;
    let cell_selector = selector("td.std.small")?;
    let text = |cell: Option<scraper::ElementRef>| {
        let text = cell.map(|cell| cell.text().collect::<String>());
        sanitize_name(text.unwrap_or_default()).trim().to_string()
    };

    let episodes: Vec<(String, String, String)> = document
        .select(&row_selector)
        .filter_map(|row| {
            let url = row.select(&button_selector).last()?.value().attr("href")?;
            let title = text(row.select(&cell_selector).nth(2));
            let date = text(row.select(&cell_selector).nth(5));
            Some((url.to_string(), title, date))
        })
        .collect();

    // the date only tells apart episodes that have the same title, as it can change
    // when an episode is reprocessed, which would download it again
    let names = episodes.iter().map(|(_, title, date)| {
        let shared = episodes
            .iter()
            .filter(|(_, other, _)| other.to_lowercase() == title.to_lowercase())
            .count()
            > 1;
        match (title.is_empty(), shared && !date.is_empty()) {
            (true, _) => date.clone(),
            (false, true) => format!("{} ({})", title, date),
            (false, false) => title.clone(),
        }
    });

    Ok(episodes
        .iter()
        .zip(names)
        .map(|((url, _, _), name)| (url.clone(), name))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(eid: &str, title: &str, date: &str) -> String {
        format!(
            r#"<tr><td class="std small"><img></td>
            <td class="std small"><div class="btn-group-vertical"><a href="ilias.php?cmd=streamVideo&amp;eid={}">Abspielen</a></div></td>
            <td class="std small"> {} <br> </td><td class="std small"></td><td class="std small"></td>
            <td class="std small"> {} </td><td class=" small text-right"></td></tr>"#,
            eid, title, date
        )
    }

    #[test]
    fn names_episodes_by_title_and_date_only_if_needed() {
        let html = format!(
            r#"<table class="table"><tbody>{}{}{}{}</tbody></table>"#,
            row("a", "astro121_8_Teil_I", "14.12.2026 11:32:07"),
            row("b", "Vorlesung", "21.10.2026 10:15:00"),
            row("c", "vorlesung", "28.10.2026 10:15:00"),
            row("d", "", "04.11.2026 10:15:00"),
        );
        let episodes = parse_episodes(&scraper::Html::parse_document(&html)).unwrap();

        assert_eq!(
            episodes,
            vec![
                (
                    "ilias.php?cmd=streamVideo&eid=a".to_string(),
                    "astro121_8_Teil_I".to_string()
                ),
                (
                    "ilias.php?cmd=streamVideo&eid=b".to_string(),
                    "Vorlesung (21.10.2026 10-15-00)".to_string()
                ),
                (
                    "ilias.php?cmd=streamVideo&eid=c".to_string(),
                    "vorlesung (28.10.2026 10-15-00)".to_string()
                ),
                (
                    "ilias.php?cmd=streamVideo&eid=d".to_string(),
                    "04.11.2026 10-15-00".to_string()
                ),
            ]
        );
    }
}
