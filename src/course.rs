use anyhow::{Context, Result};
use colored::Colorize;
use reqwest::Client;
use std::path::PathBuf;
use url::Url;

use crate::ecampus::base_url;
use crate::scraper::scrapable::Scrapeable;
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::scraper::scrapeables::builder::build_root_node;
use crate::tree::downloadable::Downloadable;
use crate::tree::local_tree_handler::build_tree;
use crate::tree::local_tree_node::LocalTreeNode;
use crate::tree::printable::Printable;
use crate::tree::tree_comparer::ComparableTreeNode;

#[derive(Debug, Clone)]
pub(crate) struct Course {
    pub(crate) name: String,
    pub(crate) id: u32,
    /// Directory the course's contents are downloaded into
    pub(crate) path: PathBuf,
}

impl Course {
    pub(crate) fn new(name: String, id: u32, path: PathBuf) -> Course {
        Course { name, id, path }
    }

    pub fn get_root_url(&self) -> Result<Url> {
        Ok(base_url()?.join(&format!("goto.php/fold/{}", self.id))?)
    }

    pub fn build_remote_root(&self, index: usize) -> Result<Box<dyn Scrapeable>> {
        Ok(Box::new(build_root_node(
            index,
            &self.name,
            self.get_root_url()?,
        )))
    }

    pub(crate) fn tree_local(&self) -> LocalTreeNode {
        build_tree(self)
    }

    /// Downloads everything in `remote_tree_root` that is not yet in the course's directory.
    pub(crate) async fn sync(
        &self,
        client: &Client,
        remote_tree_root: ScrapeObject,
        scrape_options: &ScrapeOptions,
    ) -> Result<()> {
        let local = self.tree_local();

        let result = remote_tree_root.compare_as_remote(&local);

        result.print();

        println!(
            ">> Downloading course: {}",
            self.name.color(colored::Color::Blue)
        );

        std::fs::create_dir_all(&self.path)
            .with_context(|| format!("Could not create directory {}", self.path.display()))?;

        // the course's contents go directly into its directory
        for child in &result.children {
            child
                .download_tree(client, self.path.clone(), scrape_options)
                .await;
        }

        Ok(())
    }
}
