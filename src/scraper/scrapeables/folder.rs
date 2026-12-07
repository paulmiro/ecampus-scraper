use anyhow::{Error, Result};
use reqwest::Client;
use reqwest::Url;
use uuid::Uuid;

use crate::scraper::scrapable::{build_scrapeable, Scrapeable};
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::scraper::scrape_type::ScrapeType;
use crate::scraper::scrapeables::container_item::extract_container_items;
use crate::scraper::scrapeables::request::request_page;
use crate::utils::sanitize::sanitize_name;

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
        let text = request_page(self.url.as_str(), client).await?;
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
        let links: Vec<Box<dyn Scrapeable + Send + Sync>> = extract_container_items(&document)
            .into_iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                build_scrapeable(
                    idx,
                    result.id.into(),
                    item.href,
                    sanitize_name(item.name),
                    scrape_options,
                )
            })
            .collect();

        Ok((result, links))
    }

    fn get_url(&self) -> Url {
        self.url.clone()
    }
}
