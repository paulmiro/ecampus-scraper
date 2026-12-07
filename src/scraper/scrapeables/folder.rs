use anyhow::{Error, Result};
use reqwest::Client;
use reqwest::Url;
use uuid::Uuid;

use crate::scraper::scrapable::{Scrapeable, TransientScrapeable, build_scrapeable};
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::scraper::scrape_type::ScrapeType;
use crate::scraper::scrapeables::container_item::extract_container_items;
use crate::scraper::scrapeables::description::{COURSE_FILE, parse_description};
use crate::scraper::scrapeables::request::request_page_with_url;
use crate::utils::date::find_revision_date;
use crate::utils::sanitize::sanitize_name;
use crate::utils::selector;

#[derive(Debug)]
pub struct IliasFolder {
    pub parent: Option<Uuid>,
    pub order_index: usize,
    pub url: Url,
    pub name: String,
}

#[async_trait::async_trait]
impl Scrapeable for IliasFolder {
    async fn scrape(
        &self,
        client: &Client,
        scrape_options: &ScrapeOptions,
    ) -> Result<(ScrapeObject, Vec<Box<dyn Scrapeable + Send + Sync>>), Error> {
        let (final_url, text) = request_page_with_url(self.url.as_str(), client).await?;

        // groups and courses that have not been joined redirect to their registration page
        if is_registration_page(&final_url) {
            if scrape_options.verbose {
                eprintln!("Skipping {} (not a member)", self.name);
            }
            let skipped = ScrapeObject::new(
                self.order_index,
                self.parent,
                ScrapeType::Ignore,
                self.url.clone(),
                self.name.clone(),
            );
            return Ok((skipped, vec![]));
        }

        let document = scraper::Html::parse_document(text.as_str());

        // Optional: just log the parser warnings (not critical)
        if !document.errors.is_empty() && scrape_options.verbose {
            eprintln!(
                "Warning: {} parse errors while scraping {} (usually safe to ignore)",
                document.errors.len(),
                self.url
            );
        }

        let result = ScrapeObject::new(
            self.order_index,
            self.parent,
            ScrapeType::Folder,
            self.url.clone(),
            self.name.clone(),
        );

        // extract links from every known container layout (list rows and cards)
        let mut links: Vec<Box<dyn Scrapeable + Send + Sync>> = extract_container_items(&document)
            .into_iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                // the date of the last change of files, to notice when they are replaced
                let revision = find_revision_date(&item.properties);
                build_scrapeable(
                    idx.saturating_add(1),
                    result.id.into(),
                    item.href,
                    sanitize_name(item.name),
                    revision,
                    scrape_options,
                )
            })
            .collect();

        // the content is fetched again when downloading, as its images need fresh tokens
        match parse_description(&text) {
            Ok(Some(_)) => links.push(Box::new(TransientScrapeable {
                parent: result.id.into(),
                order_index: 0,
                item_type: ScrapeType::Description,
                url: self.url.clone(),
                name: COURSE_FILE.to_string(),
                revision: None,
            })),
            Ok(None) => {}
            Err(e) => eprintln!("Could not read the description of {}: {:?}", self.name, e),
        }

        Ok((result, links))
    }

    fn get_url(&self) -> Url {
        self.url.clone()
    }
}

/// Whether `url` is the page to join a group or course, e.g. `cmdClass=ilGroupRegistrationGUI`.
pub(crate) fn is_registration_page(url: &Url) -> bool {
    url.query_pairs()
        .any(|(key, value)| key == "cmdClass" && value.ends_with("RegistrationGUI"))
}

/// The title of an ILIAS container page, e.g. the name of a course.
pub fn page_title(document: &scraper::Html) -> Option<String> {
    let og_title = selector(r#"meta[property="og:title"]"#).ok()?;
    let heading = selector("h1.il-page-content-header").ok()?;

    let title = document
        .select(&og_title)
        .find_map(|meta| meta.value().attr("content").map(str::to_string))
        .or_else(|| {
            document
                .select(&heading)
                .next()
                .map(|h1| h1.text().collect::<String>())
        })?;

    let title = title.trim();
    (!title.is_empty()).then(|| title.to_string())
}

#[cfg(test)]
mod tests {
    use super::page_title;

    #[test]
    fn prefers_og_title_and_falls_back_to_heading() {
        let page = r#"<html><head><meta property="og:title" content="Linear Algebra (WS)" />
            <title>Inhalt: Linear Algebra (WS): eCampus</title></head>
            <body><h1 class="il-page-content-header media-heading">Heading</h1></body></html>"#;
        assert_eq!(
            page_title(&scraper::Html::parse_document(page)).as_deref(),
            Some("Linear Algebra (WS)")
        );

        let page = r#"<html><body><h1 class="il-page-content-header ilHeader">
            Linear Algebra </h1></body></html>"#;
        assert_eq!(
            page_title(&scraper::Html::parse_document(page)).as_deref(),
            Some("Linear Algebra")
        );

        assert_eq!(page_title(&scraper::Html::parse_document("<p>x</p>")), None);
    }
}
