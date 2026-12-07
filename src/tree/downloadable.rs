use anyhow::{Context, Error, Result};
use futures_util::StreamExt;
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_LENGTH};
use reqwest::Client;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::scraper::scrape_options::ScrapeOptions;
use crate::tree::linkable::Linkable;
use crate::tree::tree_node::TreeNode;

/// Suffix of files that are still being downloaded.
pub(crate) const PARTIAL_SUFFIX: &str = ".part";

#[async_trait::async_trait]
pub(crate) trait Downloadable<T: Downloadable<T>>: TreeNode<T> + Linkable<T> {
    fn download_tree<'a>(
        &'a self,
        client: &'a Client,
        path: PathBuf,
        scrape_options: &'a ScrapeOptions,
    ) -> Pin<Box<dyn Future<Output = ()> + 'a>>
    where
        Self: Sized + 'a,
    {
        Box::pin(async move {
            if self.is_container() {
                let deeper_path = path.join(self.get_name());
                if let Err(e) = std::fs::create_dir_all(&deeper_path) {
                    println!("Error creating directory {:?}: {}", deeper_path, e);
                    return;
                }

                for child in self.get_children() {
                    child
                        .download_tree(client, deeper_path.clone(), scrape_options)
                        .await;
                }
            } else if self.should_download(scrape_options) {
                self.download_node(client, path.clone())
                    .await
                    .unwrap_or_else(|err| println!("Error downloading file: {:?}", err));
            }
        })
    }

    async fn download_node(&self, client: &Client, path: PathBuf) -> Result<(), Error>;
    fn should_download(&self, scrape_options: &ScrapeOptions) -> bool;
}

pub(crate) fn save_link(link: Url, name: &str, path: PathBuf) -> Result<(), Error> {
    let file_loc = path.join(name.to_owned() + ".url");

    std::fs::write(file_loc, format!("[InternetShortcut]\nURL={}", link))
        .context("Could not write shortcut file")?;

    Ok(())
}

/// The extension of the file name the server sends in the Content-Disposition header.
fn extension_from_response(response: &reqwest::Response) -> Option<String> {
    let content_disposition = response.headers().get(CONTENT_DISPOSITION)?.to_str().ok()?;

    let filename = content_disposition
        .split(';')
        .map(str::trim)
        .find_map(|part| {
            part.strip_prefix("filename*=")
                .or_else(|| part.strip_prefix("filename="))
        })?
        .trim_matches('"');

    Path::new(filename).extension()?.to_str().map(str::to_owned)
}

/// `name` with `extension` appended, unless it already ends with it.
fn with_extension(name: &str, extension: Option<&str>) -> String {
    match extension {
        Some(extension)
            if !name
                .to_lowercase()
                .ends_with(&format!(".{}", extension.to_lowercase())) =>
        {
            format!("{}.{}", name, extension)
        }
        _ => name.to_string(),
    }
}

pub(crate) async fn download_file(
    client: &Client,
    url: Url,
    filename: &str,
    path: PathBuf,
) -> Result<(), Error> {
    let response = client
        .get(url)
        .send()
        .await
        .context("Error requesting file")?
        .error_for_status()
        .context("Server refused to send file")?;

    let total_length = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());

    let file_name = with_extension(filename, extension_from_response(&response).as_deref());
    let file_loc = path.join(&file_name);
    // Downloads go to a separate file first, so an interrupted download is not
    // mistaken for a complete one on the next sync.
    let partial_loc = path.join(file_name + PARTIAL_SUFFIX);

    let mut file = File::create(&partial_loc)
        .await
        .with_context(|| format!("Could not create {:?}", partial_loc))?;

    let pb = match total_length {
        Some(len) => {
            let pb = ProgressBar::new(len);
            pb.set_style(
                ProgressStyle::default_bar()
                    .template("{bar:40.cyan/blue} {bytes}/{total_bytes} ({eta})")
                    .context("Invalid progress bar template")?,
            );
            pb
        }
        None => {
            let pb = ProgressBar::new_spinner();
            pb.set_style(
                ProgressStyle::default_spinner()
                    .template("{spinner} Downloading... {bytes}")
                    .context("Invalid progress bar template")?,
            );
            pb.enable_steady_tick(std::time::Duration::from_millis(100));
            pb
        }
    };

    let mut stream = response.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("Error reading response stream")?;

        file.write_all(&chunk)
            .await
            .context("Error writing downloaded file")?;

        pb.inc(chunk.len() as u64);
    }

    file.flush()
        .await
        .context("Error writing downloaded file")?;
    tokio::fs::rename(&partial_loc, &file_loc)
        .await
        .with_context(|| format!("Could not move download to {:?}", file_loc))?;

    pb.finish_with_message("Download complete");
    println!();

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::with_extension;

    #[test]
    fn appends_missing_extension() {
        assert_eq!(with_extension("Slides", Some("pdf")), "Slides.pdf");
        assert_eq!(with_extension("Kap. 1.2", Some("pdf")), "Kap. 1.2.pdf");
    }

    #[test]
    fn keeps_existing_extension() {
        assert_eq!(with_extension("Slides.pdf", Some("pdf")), "Slides.pdf");
        assert_eq!(with_extension("Slides.PDF", Some("pdf")), "Slides.PDF");
        assert_eq!(with_extension("Slides", None), "Slides");
    }
}
