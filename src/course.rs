use anyhow::{Context, Result};
use colored::Colorize;
use reqwest::Client;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use url::Url;

use crate::cache::{Cache, FileState};
use crate::ecampus::base_url;
use crate::scraper::scrapable::Scrapeable;
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::scraper::scrape_type::ScrapeType;
use crate::scraper::scrapeables::builder::build_root_node;
use crate::scraper::scrapeables::description::save_description;
use crate::scraper::scrapeables::folder::{is_registration_page, page_title};
use crate::scraper::scrapeables::forum::update_thread;
use crate::scraper::scrapeables::request::request_page_with_url;
use crate::scraper::scrapeables::test::{TestFile, save_test};
use crate::tree::downloadable::Downloadable;
use crate::tree::local_tree_handler::build_tree;
use crate::tree::local_tree_node::LocalTreeNode;
use crate::tree::printable::Printable;
use crate::tree::tree_comparer::ComparableTreeNode;
use crate::tree::tree_node::TreeNode;

/// Takes a course ID or an eCampus URL of the course, e.g.
/// `https://ecampus.uni-bonn.de/ilias.php?baseClass=ilrepositorygui&ref_id=1234567`.
/// Anything containing `ref_id=<id>` is accepted, as are permalinks like `/go/fold/<id>`.
pub fn parse_course_id(input: &str) -> Result<u32> {
    let input = input.trim();

    let digits = if let Ok(id) = input.parse() {
        return Ok(id);
    } else if let Some((_, rest)) = input.split_once("ref_id=") {
        rest
    } else if let Some((_, rest)) = input
        .split_once("/go/")
        .or_else(|| input.split_once("goto.php/"))
    {
        // skip the object type, e.g. "fold/1234567"
        rest.split_once('/').map(|(_, id)| id).unwrap_or_default()
    } else {
        ""
    };

    let id: String = digits.chars().take_while(char::is_ascii_digit).collect();
    id.parse()
        .with_context(|| format!("{:?} is neither a course ID nor an eCampus URL", input))
}

#[derive(Debug, Clone)]
pub(crate) struct Course {
    pub(crate) name: String,
    pub(crate) id: u32,
    /// Directory the course's contents are downloaded into
    pub(crate) path: PathBuf,
    /// Whether videos are downloaded, unless `--no-videos` is given
    pub(crate) videos: bool,
}

impl Course {
    pub(crate) fn new(name: String, id: u32, path: PathBuf, videos: bool) -> Course {
        Course {
            name,
            id,
            path,
            videos,
        }
    }

    /// `options` with videos turned off if the course does not include them.
    pub(crate) fn scrape_options(&self, options: &ScrapeOptions) -> ScrapeOptions {
        ScrapeOptions {
            videos: options.videos && self.videos,
            ..options.clone()
        }
    }

    pub fn get_root_url(&self) -> Result<Url> {
        Ok(base_url()?.join(&format!("goto.php/fold/{}", self.id))?)
    }

    /// The course's title on eCampus.
    pub async fn fetch_title(&self, client: &Client) -> Result<String> {
        let (final_url, text) =
            request_page_with_url(self.get_root_url()?.as_str(), client).await?;
        if is_registration_page(&final_url) {
            anyhow::bail!("You are not a member of course {}", self.id);
        }
        page_title(&scraper::Html::parse_document(&text)).context("Course page has no title")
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

    /// Downloads everything in `remote_tree_root` that is not yet in the course's directory,
    /// and updates what changed. Returns the files that have a newer version on eCampus,
    /// but were not updated because they may have been changed locally.
    pub(crate) async fn sync(
        &self,
        client: &Client,
        remote_tree_root: ScrapeObject,
        scrape_options: &ScrapeOptions,
        sync_options: &SyncOptions,
    ) -> Result<Vec<PathBuf>> {
        let started = SystemTime::now();
        let local = self.tree_local();
        let mut cache = Cache::load(&self.path);

        let result = if sync_options.redownload {
            remote_tree_root.clone()
        } else {
            remote_tree_root.compare_as_remote(&local)
        };

        result.print();

        println!(
            ">> Downloading course: {}",
            self.name.color(colored::Color::Blue)
        );

        std::fs::create_dir_all(&self.path)
            .with_context(|| format!("Could not create directory {}", self.path.display()))?;

        let mut not_updated = Vec::new();
        if !sync_options.redownload {
            // unlike new things, these are updated in place
            let mut existing = Vec::new();
            existing_items(&remote_tree_root, &local, &mut existing);
            for (node, file) in existing {
                let Some(dir) = file.parent() else {
                    continue;
                };
                let updated = match node.item_type {
                    ScrapeType::Description => {
                        save_description(client, &node.url, dir, &node.name).await
                    }
                    ScrapeType::ForumThread => {
                        update_thread(client, &node.url, node.revision.as_deref(), dir, &node.name)
                            .await
                    }
                    ScrapeType::Test => save_test(client, &node.url, dir, &node.name)
                        .await
                        .map(|saved| saved == TestFile::Written),
                    ScrapeType::File => {
                        let Some(revision) = node.revision.as_deref() else {
                            continue;
                        };
                        match cache.state(&self.path, &file, revision) {
                            FileState::UpToDate => {}
                            FileState::OutdatedAndChanged if !sync_options.force => {
                                not_updated.push(file.clone());
                            }
                            FileState::Outdated | FileState::OutdatedAndChanged => {
                                println!(">> Newer version on eCampus: {:?}", file);
                                node.download_tree(client, dir.to_path_buf(), scrape_options)
                                    .await;
                            }
                        }
                        Ok(false)
                    }
                    _ => Ok(false),
                };
                match updated {
                    Ok(true) => println!(">> Updated {:?}", file),
                    Ok(false) => {}
                    Err(e) => eprintln!("Could not update {:?}: {:?}", file, e),
                }
            }
        }

        // the course's contents go directly into its directory
        for child in &result.children {
            child
                .download_tree(client, self.path.clone(), scrape_options)
                .await;
        }

        // remember the files downloaded just now, for noticing when they change
        let mut files = Vec::new();
        existing_items(&remote_tree_root, &self.tree_local(), &mut files);
        let recent = started
            .checked_sub(Duration::from_secs(2))
            .unwrap_or(started);
        for (node, file) in files {
            let downloaded = std::fs::metadata(&file)
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified >= recent);
            if node.item_type == ScrapeType::File && downloaded {
                cache.record(&self.path, &file, node.revision.clone());
            }
        }
        if let Err(e) = cache.save(&self.path) {
            eprintln!("{:?}", e);
        }

        Ok(not_updated)
    }
}

/// How to treat things that were downloaded before.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SyncOptions {
    /// Overwrite outdated files even if they may have been changed locally
    pub(crate) force: bool,
    /// Download everything again
    pub(crate) redownload: bool,
}

/// The files, descriptions and threads below `remote` that exist in `local`, with their paths.
fn existing_items<'a>(
    remote: &'a ScrapeObject,
    local: &LocalTreeNode,
    out: &mut Vec<(&'a ScrapeObject, PathBuf)>,
) {
    for child in &remote.children {
        let Some(local_child) = local
            .children
            .iter()
            .find(|local_child| local_child.matches_name(&child.name))
        else {
            continue;
        };

        if child.is_container() && local_child.is_folder {
            existing_items(child, local_child, out);
        } else if !local_child.is_folder
            && matches!(
                child.item_type,
                ScrapeType::Description
                    | ScrapeType::ForumThread
                    | ScrapeType::File
                    | ScrapeType::Test
            )
        {
            out.push((child, local_child.path.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_course_id;

    #[test]
    fn parses_ids_and_urls() {
        for input in [
            "1234567",
            " 1234567 ",
            "https://ecampus.uni-bonn.de/ilias.php?baseClass=ilrepositorygui&ref_id=1234567",
            "ecampus.uni-bonn.de/ilias.php?baseClass=ilrepositorygui&ref_id=1234567",
            "ilias.php?baseClass=ilrepositorygui&ref_id=1234567",
            "ref_id=1234567",
            "https://ecampus.uni-bonn.de/ilias.php?ref_id=1234567&cmd=view",
            "https://ecampus.uni-bonn.de/go/fold/1234567",
            "https://ecampus.uni-bonn.de/goto.php/fold/1234567",
        ] {
            assert_eq!(parse_course_id(input).unwrap(), 1234567, "{}", input);
        }
    }

    #[test]
    fn rejects_other_input() {
        for input in ["", "abc", "ref_id=", "https://ecampus.uni-bonn.de/", "-5"] {
            assert!(parse_course_id(input).is_err(), "{}", input);
        }
    }
}
