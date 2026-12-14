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
use crate::utils::sanitize::sanitize_name;

/// Images to download, with the file names markdown refers to them by.
pub(crate) type Images = Vec<(Url, String)>;

/// Directory next to a markdown file that its images are saved to.
pub(crate) const ASSETS_DIR: &str = ".assets";

/// Elements that are not part of the content they are in, like the list of items on a page.
const SKIPPED_CLASSES: &[&str] = &[
    "ilContainerBlock",
    "il-copg-mob-fullscreen-modal",
    // the list of threads below the page content of a forum
    "il-panel-listing-std-container",
];

/// Class prefixes of the titles of vertical and horizontal accordion sections.
const ACCORDION_TITLE_CLASSES: &[&str] = &["ilc_va_ihcap_", "ilc_ha_ihcap_"];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Markdown {
    /// Trimmed, without a trailing newline
    pub(crate) text: String,
    /// Images to download, with the file names the markdown refers to them by
    pub(crate) images: Vec<(Url, String)>,
}

/// Converts eCampus `html` to markdown, referring to images hosted on eCampus as files in
/// [`ASSETS_DIR`], relative to the markdown file.
pub(crate) fn html_to_markdown(html: &str) -> Result<Markdown> {
    let images = Arc::new(Mutex::new(Vec::new()));
    let text = converter(base_url()?, images.clone())
        .convert(html)
        .context("Could not convert to markdown")?;

    let images = images
        .lock()
        .map(|images| images.clone())
        .map_err(|_| anyhow::anyhow!("Image list is poisoned"))?;

    Ok(Markdown {
        text: text.trim().to_string(),
        images,
    })
}

/// Downloads `images` into `dir`, skipping ones that exist already. eCampus image links are
/// only valid for a few seconds after loading the page they are on.
pub(crate) async fn download_images(
    client: &Client,
    images: &[(Url, String)],
    dir: &Path,
) -> Result<()> {
    if images.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).with_context(|| format!("Could not create {}", dir.display()))?;

    for (url, name) in images {
        let file = dir.join(name);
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

    Ok(())
}

fn is_accordion_title(element: &Element) -> bool {
    element.node.attr("class").is_some_and(|class| {
        class.split_whitespace().any(|c| {
            ACCORDION_TITLE_CLASSES
                .iter()
                .any(|prefix| c.starts_with(prefix))
        })
    })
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
            ol_number_spacing: 1,
            ..Options::default()
        })
        .skip_tags(vec!["script", "style", "noscript"])
        .add_handler(
            vec!["div", "span"],
            |handlers: &dyn Handlers, element: &Element| {
                if has_skipped_class(element) {
                    None
                } else if is_accordion_title(element) {
                    let title = handlers.walk_children_content(element.node, element.context);
                    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                    (!title.is_empty())
                        .then(|| HandlerResult::from(format!("\n\n## {}\n\n", title)))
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
        // markdown has no syntax for these, but renders the HTML tags
        .add_handler(
            vec!["sup", "sub"],
            |handlers: &dyn Handlers, element: &Element| {
                let content = handlers.walk_children_content(element.node, element.context);
                let inner = content.trim();
                if inner.is_empty() {
                    return Some(HandlerResult::from(content));
                }
                // spaces stay outside of the tags, as markdown would not show them inside
                let start = if content.starts_with(char::is_whitespace) {
                    " "
                } else {
                    ""
                };
                let end = if content.ends_with(char::is_whitespace) {
                    " "
                } else {
                    ""
                };
                Some(HandlerResult::from(format!(
                    "{start}<{0}>{inner}</{0}>{end}",
                    element.tag
                )))
            },
        )
        .add_handler(vec!["table"], table_handler)
        .add_handler(vec!["img"], move |_: &dyn Handlers, element: &Element| {
            let src = element.node.attr("src")?;
            let url = base.join(&src).ok()?;
            if let Some(symbol) = solution_symbol(&url) {
                return Some(HandlerResult::from(symbol.to_string()));
            }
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
                format!("{}/{}", ASSETS_DIR, file_name)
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

/// Text for the images ILIAS marks selected and correct answers with in test results.
fn solution_symbol(url: &Url) -> Option<&'static str> {
    match url.path_segments()?.next_back()? {
        "radiobutton_checked.png" => Some("(x)"),
        "radiobutton_unchecked.png" => Some("( )"),
        "checkbox_checked.png" => Some("[x]"),
        "checkbox_unchecked.png" => Some("[ ]"),
        "icon_ok.svg" => Some("✓"),
        "icon_not_ok.svg" => Some("✗"),
        _ => None,
    }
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
