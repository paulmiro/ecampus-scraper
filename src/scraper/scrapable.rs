use anyhow::{Error, Result};
use reqwest::Client;
use url::Url;
use uuid::Uuid;

use crate::ecampus::base_url;
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::scraper::scrape_type::ScrapeType;

#[allow(dead_code)]
#[async_trait::async_trait]
pub trait Scrapeable: Send + Sync + 'static {
    async fn scrape(
        &self,
        client: &Client,
        scrape_options: &ScrapeOptions,
    ) -> Result<(ScrapeObject, Vec<Box<dyn Scrapeable + Send + Sync>>), Error>;
    fn get_url(&self) -> Url;
}

pub struct TransientScrapeable {
    pub parent: Option<Uuid>,
    pub order_index: usize,
    pub item_type: ScrapeType,
    pub url: Url,
    pub name: String,
    pub revision: Option<String>,
}

#[async_trait::async_trait]
impl Scrapeable for TransientScrapeable {
    async fn scrape(
        &self,
        _client: &Client,
        _scrape_options: &ScrapeOptions,
    ) -> Result<(ScrapeObject, Vec<Box<dyn Scrapeable + Send + Sync>>), Error> {
        let mut result = ScrapeObject::new(
            self.order_index,
            self.parent,
            self.item_type.clone(),
            self.url.clone(),
            self.name.clone(),
        );
        result.revision = self.revision.clone();
        Ok((result, Vec::new()))
    }

    fn get_url(&self) -> Url {
        self.url.clone()
    }
}

/// Builds the scrapeable for a link found on a page. Links that are not valid URLs are skipped.
pub fn build_scrapeable(
    index: usize,
    parent: Option<Uuid>,
    url: String,
    name: String,
    revision: Option<String>,
    _scrape_options: &ScrapeOptions,
) -> Option<Box<dyn Scrapeable + Send + Sync>> {
    let url = match base_url().and_then(|base| Ok(base.join(&url)?)) {
        Ok(url) => url,
        Err(e) => {
            eprintln!("Skipping {}: invalid link {:?} ({})", name, url, e);
            return None;
        }
    };
    let s_type = ScrapeType::from_url(&url);

    Some(s_type.get_scrapable(index, parent, url, name, revision))
}
