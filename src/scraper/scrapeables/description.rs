use anyhow::{Context, Result};
use htmd::HtmlToMarkdown;
use htmd::element_handler::{Context as MdContext, Element, HandlerResult, Handlers};
use htmd::node::Node;
use htmd::options::{BulletListMarker, Options};
use reqwest::Client;
use std::path::Path;
use std::sync::{Arc, Mutex};
use url::Url;

use crate::ecampus::base_url;
use crate::scraper::scrapeables::request::request_page;
use crate::utils::sanitize::sanitize_name;
use crate::utils::selector;

/// Name of the file a container's page content is saved to.
pub(crate) const DESCRIPTION_FILE: &str = "description.md";
/// Directory next to the description that its images are saved to.
pub(crate) const IMAGES_DIR: &str = "description-images";

/// ILIAS marks the start of a container's editable page content with this comment.
const PAGE_START: &str = "<!--COPage-PageTop-->";

/// Elements inside the page content that are not part of it, like the list of items.
const SKIPPED_CLASSES: &[&str] = &["ilContainerBlock", "il-copg-mob-fullscreen-modal"];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Description {
    pub(crate) markdown: String,
    /// Images to download, with the file names the markdown refers to them by
    pub(crate) images: Vec<(Url, String)>,
}

/// The page content of the container page `page`, converted to markdown.
pub(crate) fn parse_description(page: &str) -> Result<Option<Description>> {
    let document = scraper::Html::parse_document(page);
    let Some(center) = document.select(&selector("#il_center_col")?).next() else {
        return Ok(None);
    };
    let center = center.inner_html();
    let Some((_, content)) = center.split_once(PAGE_START) else {
        return Ok(None);
    };

    let images = Arc::new(Mutex::new(Vec::new()));
    let markdown = converter(base_url()?, images.clone())
        .convert(content)
        .context("Could not convert the description to markdown")?;
    let markdown = markdown.trim();

    if markdown.is_empty() {
        return Ok(None);
    }

    let images = images
        .lock()
        .map(|images| images.clone())
        .map_err(|_| anyhow::anyhow!("Image list is poisoned"))?;

    Ok(Some(Description {
        markdown: format!("{}\n", markdown),
        images,
    }))
}

fn has_skipped_class(element: &Element) -> bool {
    element.node.attr("class").is_some_and(|class| {
        class
            .split_whitespace()
            .any(|c| SKIPPED_CLASSES.contains(&c))
    }) || element
        .node
        .attr("id")
        .is_some_and(|id| id == "ilPageShowAdvContent")
}

/// ILIAS links are relative to the root of the installation, not to the page.
fn converter(base: Url, images: Arc<Mutex<Vec<(Url, String)>>>) -> HtmlToMarkdown {
    let link_base = base.clone();

    HtmlToMarkdown::builder()
        .options(Options {
            bullet_list_marker: BulletListMarker::Dash,
            ul_bullet_spacing: 1,
            ..Options::default()
        })
        .skip_tags(vec!["script", "style", "noscript"])
        .add_handler(
            vec!["div", "span"],
            |handlers: &dyn Handlers, element: &Element| {
                if has_skipped_class(element) {
                    None
                } else {
                    handlers.fallback(element)
                }
            },
        )
        .add_handler(
            vec!["a"],
            move |handlers: &dyn Handlers, element: &Element| {
                if has_skipped_class(element) {
                    return None;
                }
                // relative links would not work from the downloaded file
                let href = element.node.attr("href");
                match href.as_deref().and_then(|href| link_base.join(href).ok()) {
                    Some(url) if href.as_deref() != Some(url.as_str()) => {
                        let text = handlers.walk_children_content(element.node, element.context);
                        Some(HandlerResult::from(format!("[{}](<{}>)", text.trim(), url)))
                    }
                    _ => handlers.fallback(element),
                }
            },
        )
        .add_handler(vec!["table"], table_handler)
        .add_handler(vec!["img"], move |_: &dyn Handlers, element: &Element| {
            let src = element.node.attr("src")?;
            let url = base.join(&src).ok()?;
            let alt = element
                .node
                .attr("alt")
                .map(|alt| alt.replace(['[', ']'], ""))
                .unwrap_or_default();

            // images hosted on eCampus need the session, so they are downloaded
            let target = if url.host() == base.host() {
                let file_name = image_file_name(&url)?;
                if let Ok(mut images) = images.lock()
                    && !images.iter().any(|(_, name)| *name == file_name)
                {
                    images.push((url, file_name.clone()));
                }
                format!("{}/{}", IMAGES_DIR, file_name)
            } else {
                url.to_string()
            };

            Some(HandlerResult::from(format!("![{}](<{}>)", alt, target)))
        })
        .build()
}

/// ILIAS tables have no header cells and put paragraphs in their cells, which `htmd`
/// does not turn into a markdown table, so the first row is used as the header.
fn table_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let mut rows = Vec::new();
    collect_rows(element.node, &mut rows);

    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            children(row)
                .filter(|cell| matches!(cell.tag_name(), Some("td" | "th")))
                .map(|cell| table_cell(&handlers.walk_children_content(&cell, MdContext::BLOCK)))
                .collect::<Vec<_>>()
        })
        .filter(|row| !row.is_empty())
        .collect();

    let columns = rows.iter().map(Vec::len).max()?;
    let line = |cells: &[String]| {
        let mut cells = cells.to_vec();
        cells.resize(columns, String::new());
        format!("| {} |", cells.join(" | "))
    };

    let mut lines: Vec<String> = rows.iter().map(|row| line(row)).collect();
    lines.insert(1, line(&vec!["---".to_string(); columns]));

    let caption = children(element.node)
        .find(|child| child.tag_name() == Some("caption"))
        .map(|caption| {
            table_cell(&handlers.walk_children_content(&caption, MdContext::BLOCK)) + "\n\n"
        })
        .unwrap_or_default();

    Some(HandlerResult::from(format!(
        "\n\n{}{}\n\n",
        caption,
        lines.join("\n")
    )))
}

fn children<'a>(node: &Node<'a>) -> impl Iterator<Item = Node<'a>> + use<'a> {
    std::iter::successors(node.first_child(), Node::next_sibling)
}

fn collect_rows<'a>(node: &Node<'a>, rows: &mut Vec<Node<'a>>) {
    for child in children(node) {
        match child.tag_name() {
            Some("tr") => rows.push(child),
            Some("thead" | "tbody" | "tfoot") => collect_rows(&child, rows),
            _ => {}
        }
    }
}

/// The markdown of a table cell, on a single line.
fn table_cell(markdown: &str) -> String {
    markdown
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("<br>")
        .replace('|', "\\|")
}

/// A file name for an image, e.g. `mm_123_photo.png` for `…/mobs/mm_123/photo.png?token`.
fn image_file_name(url: &Url) -> Option<String> {
    let mut segments = url.path_segments()?.rev().filter(|s| !s.is_empty());
    let file = segments.next()?;
    let name = match segments.next() {
        Some(parent) => format!("{}_{}", parent, file),
        None => file.to_string(),
    };
    let name = percent_decode(&name);
    let name = sanitize_name(name);
    (!name.is_empty()).then_some(name)
}

fn percent_decode(text: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", text.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, value)| value.into_owned())
        .unwrap_or_else(|| text.to_string())
}

/// Downloads the description of the container page at `page_url` into `dir`.
/// Returns whether the description file was created or changed.
pub(crate) async fn save_description(client: &Client, page_url: &Url, dir: &Path) -> Result<bool> {
    let page = request_page(page_url.as_str(), client).await?;
    let Some(description) = parse_description(&page)? else {
        return Ok(false);
    };

    // images first, their tokens are only valid for a few seconds after loading the page
    if !description.images.is_empty() {
        let images_dir = dir.join(IMAGES_DIR);
        std::fs::create_dir_all(&images_dir)
            .with_context(|| format!("Could not create {}", images_dir.display()))?;

        for (url, name) in &description.images {
            let file = images_dir.join(name);
            if file.exists() {
                continue;
            }
            let bytes = client
                .get(url.clone())
                .send()
                .await
                .and_then(|response| response.error_for_status())
                .with_context(|| format!("Could not download image {}", name))?
                .bytes()
                .await
                .with_context(|| format!("Could not download image {}", name))?;
            std::fs::write(&file, bytes)
                .with_context(|| format!("Could not write {}", file.display()))?;
        }
    }

    let file = dir.join(DESCRIPTION_FILE);
    if std::fs::read_to_string(&file).is_ok_and(|existing| existing == description.markdown) {
        return Ok(false);
    }
    std::fs::write(&file, &description.markdown)
        .with_context(|| format!("Could not write {}", file.display()))?;

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(content: &str) -> String {
        format!(
            r##"<html><body><div id="il_center_col"><script>focus();</script>
            <a class="small" id="ilPageShowAdvContent" href="#"><span>Vertiefungswissen anzeigen</span></a>
            {}</div><footer>Impressum</footer></body></html>"##,
            content
        )
    }

    #[test]
    fn converts_page_content_and_skips_items() {
        let content = r#"<!--COPage-PageTop--><p class="ilc_Paragraph"><strong>Wichtig:</strong> Vorlesung</p>
            <ul><li>Erste <a href="https://example.org/a">Quelle</a></li><li>Forum <a href="./goto.php/frm/7">hier</a></li></ul>
            <div><div id="bl_cntr_1" class="ilContainerBlock form-inline"><a href="x">Item</a><img src="./icon.svg"></div></div>
            <figure><div class="ilc_Mob"><img src="./data/ecampus/mobs/mm_42/My%20Plan.png?il_wac_token=abc&amp;il_wac_ttl=5"/></div></figure>
            <img src="https://example.org/logo.png" alt="Logo">"#;

        let description = parse_description(&page(content)).unwrap().unwrap();

        assert_eq!(
            description.markdown,
            "**Wichtig:** Vorlesung\n\n\
             - Erste [Quelle](https://example.org/a)\n\
             - Forum [hier](<https://ecampus.uni-bonn.de/goto.php/frm/7>)\n\n\
             ![](<description-images/mm_42_My Plan.png>)\n\n\
             ![Logo](<https://example.org/logo.png>)\n"
        );
        assert_eq!(
            description.images,
            vec![(
                Url::parse("https://ecampus.uni-bonn.de/data/ecampus/mobs/mm_42/My%20Plan.png?il_wac_token=abc&il_wac_ttl=5").unwrap(),
                "mm_42_My Plan.png".to_string()
            )]
        );
    }

    #[test]
    fn converts_tables_without_header_cells() {
        let content = r#"<!--COPage-PageTop--><table><tr><td><p><strong>Gruppe</strong></p></td><td><p>Tag</p></td></tr>
            <tr><td><p>a</p><p>b|c</p></td><td><p>Montag</p></td></tr><tr><td><p>d</p></td></tr></table>"#;

        assert_eq!(
            parse_description(&page(content)).unwrap().unwrap().markdown,
            "| **Gruppe** | Tag |\n\
             | --- | --- |\n\
             | a<br>b\\|c | Montag |\n\
             | d |  |\n"
        );
    }

    #[test]
    fn converts_tables_with_header_cells() {
        let content = r#"<!--COPage-PageTop--><table><caption>Plan</caption>
            <thead><tr><th>Tag</th><th>Raum</th></tr></thead>
            <tbody><tr><th>Montag</th><td>0.008</td></tr><tr><td>Dienstag</td><td><em>0.012</em></td></tr></tbody></table>"#;

        assert_eq!(
            parse_description(&page(content)).unwrap().unwrap().markdown,
            "Plan\n\n\
             | Tag | Raum |\n\
             | --- | --- |\n\
             | Montag | 0.008 |\n\
             | Dienstag | *0.012* |\n"
        );
    }

    #[test]
    fn pages_without_content_have_no_description() {
        assert_eq!(
            parse_description(&page("<div class=\"ilContainerBlock\">x</div>")).unwrap(),
            None
        );
        assert_eq!(
            parse_description(&page(
                "<!--COPage-PageTop--><p class=\"ilc_Paragraph\"><!--Break--></p>"
            ))
            .unwrap(),
            None
        );
    }
}
