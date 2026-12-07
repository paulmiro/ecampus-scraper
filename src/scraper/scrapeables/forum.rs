use anyhow::{Context, Error, Result};
use reqwest::Client;
use scraper::{ElementRef, Html, Node};
use std::path::Path;
use url::Url;
use uuid::Uuid;

use crate::ecampus::base_url;
use crate::scraper::markdown::{ASSETS_DIR, Images, download_images, html_to_markdown};
use crate::scraper::scrapable::{Scrapeable, TransientScrapeable};
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;
use crate::scraper::scrape_type::ScrapeType;
use crate::scraper::scrapeables::description::{FORUM_FILE, parse_description};
use crate::scraper::scrapeables::request::{request_page, request_page_with_url};
use crate::utils::sanitize::sanitize_name;
use crate::utils::selector;

/// Names of the thread list property with the date of the last post.
const LAST_POST_PROPERTIES: &[&str] = &["Letzter Beitrag", "Last Post"];

/// Marks the revision a thread file was saved at, see [`ThreadEntry::revision`].
const REVISION_PREFIX: &str = "<!-- ecampus-scraper revision: ";
const REVISION_SUFFIX: &str = " -->";

#[derive(Debug)]
pub struct IliasForum {
    pub parent: Option<Uuid>,
    pub order_index: usize,
    pub url: Url,
    pub name: String,
}

#[async_trait::async_trait]
impl Scrapeable for IliasForum {
    async fn scrape(
        &self,
        client: &Client,
        _scrape_options: &ScrapeOptions,
    ) -> Result<(ScrapeObject, Vec<Box<dyn Scrapeable + Send + Sync>>), Error> {
        let result = ScrapeObject::new(
            self.order_index,
            self.parent,
            ScrapeType::Forum,
            self.url.clone(),
            self.name.clone(),
        );

        let (_, first_page) = request_page_with_url(self.url.as_str(), client).await?;
        let mut threads = parse_thread_list(&first_page)?;

        // the pagination of the thread list repeats threads, so stop when nothing new turns up
        for page_url in list_pages(&first_page)? {
            let page = request_page(page_url.as_str(), client).await?;
            let before = threads.len();
            for thread in parse_thread_list(&page)? {
                if !threads.iter().any(|known| known.id == thread.id) {
                    threads.push(thread);
                }
            }
            if threads.len() == before {
                break;
            }
        }

        let mut children: Vec<Box<dyn Scrapeable + Send + Sync>> = Vec::new();

        if parse_description(&first_page)?.is_some() {
            children.push(Box::new(TransientScrapeable {
                parent: result.id.into(),
                order_index: 0,
                item_type: ScrapeType::Description,
                url: self.url.clone(),
                name: FORUM_FILE.to_string(),
            }));
        }

        let mut names: Vec<String> = Vec::new();
        for (index, thread) in threads.into_iter().enumerate() {
            let mut name = format!("{}.md", sanitize_name(thread.title.clone()));
            // threads may share a title
            if names.contains(&name) {
                name = format!("{} ({}).md", sanitize_name(thread.title), thread.id);
            }
            names.push(name.clone());

            children.push(Box::new(IliasThread {
                parent: result.id.into(),
                order_index: index.saturating_add(1),
                url: thread.url,
                name,
                revision: thread.revision,
            }));
        }

        Ok((result, children))
    }

    fn get_url(&self) -> Url {
        self.url.clone()
    }
}

struct IliasThread {
    parent: Option<Uuid>,
    order_index: usize,
    url: Url,
    name: String,
    revision: Option<String>,
}

#[async_trait::async_trait]
impl Scrapeable for IliasThread {
    async fn scrape(
        &self,
        _client: &Client,
        _scrape_options: &ScrapeOptions,
    ) -> Result<(ScrapeObject, Vec<Box<dyn Scrapeable + Send + Sync>>), Error> {
        let mut result = ScrapeObject::new(
            self.order_index,
            self.parent,
            ScrapeType::ForumThread,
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

#[derive(Debug, PartialEq, Eq)]
struct ThreadEntry {
    /// The thread's `thr_pk`
    id: String,
    title: String,
    url: Url,
    /// Changes when a post is added, unlike the number of visits or unread posts
    revision: Option<String>,
}

fn query_value(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
}

fn text_of(element: ElementRef) -> String {
    element
        .text()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_thread_list(page: &str) -> Result<Vec<ThreadEntry>> {
    let document = Html::parse_document(page);
    let item_selector = selector(".il-std-item")?;
    let title_selector = selector(".il-item-title a")?;
    let property_selector = selector(".il-item-property-name")?;
    let base = base_url()?;

    let mut threads = Vec::new();
    for item in document.select(&item_selector) {
        let Some(link) = item.select(&title_selector).next() else {
            continue;
        };
        let Some(url) = link
            .value()
            .attr("href")
            .and_then(|href| base.join(href).ok())
        else {
            continue;
        };
        if query_value(&url, "cmd").as_deref() != Some("viewThread") {
            continue;
        }
        let Some(id) = query_value(&url, "thr_pk") else {
            continue;
        };

        let revision = item
            .select(&property_selector)
            .filter(|name| LAST_POST_PROPERTIES.contains(&text_of(*name).as_str()))
            .find_map(|name| name.next_siblings().find_map(ElementRef::wrap))
            .map(text_of);

        threads.push(ThreadEntry {
            id,
            title: text_of(link),
            url,
            revision,
        });
    }

    Ok(threads)
}

/// The other pages of a paginated list or thread.
fn list_pages(page: &str) -> Result<Vec<Url>> {
    let document = Html::parse_document(page);
    let link_selector = selector(
        ".il-viewcontrol-pagination a[href], .il-viewcontrol-pagination button[data-action]",
    )?;
    let base = base_url()?;

    let mut pages: Vec<Url> = Vec::new();
    for link in document.select(&link_selector) {
        let Some(url) = link
            .value()
            .attr("href")
            .or_else(|| link.value().attr("data-action"))
            .and_then(|target| base.join(target).ok())
        else {
            continue;
        };
        let page_number = query_value(&url, "page");
        if page_number.is_some_and(|number| number != "0")
            && !pages
                .iter()
                .any(|known| query_value(known, "page") == query_value(&url, "page"))
        {
            pages.push(url);
        }
    }

    Ok(pages)
}

#[derive(Debug, PartialEq, Eq)]
struct Post {
    id: String,
    /// 1 for the first post, replies are one level deeper than the post they reply to
    level: usize,
    author: String,
    login: Option<String>,
    date: String,
    title: String,
    content: String,
}

fn parse_posts(page: &str) -> Result<(Vec<Post>, Images)> {
    let document = Html::parse_document(page);
    let post_selector = selector("li.ilFrmPostRow")?;
    let anchor_selector = selector(".ilFrmPostContentContainer > a[id]")?;
    let header_selector = selector(".ilFrmPostHeader span.small")?;
    let title_selector = selector(".ilFrmPostTitle")?;
    let content_selector = selector(".ilFrmPostContent")?;

    let mut posts = Vec::new();
    let mut images = Vec::new();

    for post in document.select(&post_selector) {
        let level = post
            .value()
            .classes()
            .find_map(|class| class.strip_prefix("ilFrmPost-level-")?.parse().ok())
            .unwrap_or(1);
        let id = post
            .select(&anchor_selector)
            .next()
            .and_then(|anchor| anchor.value().attr("id"))
            .unwrap_or_default()
            .to_string();

        // "Author | login | date", followed by a link to the post
        let header: String = post
            .select(&header_selector)
            .next()
            .map(|header| {
                header
                    .children()
                    .filter_map(|child| match child.value() {
                        Node::Text(text) => Some(text.to_string()),
                        Node::Element(element)
                            if !element.has_class(
                                "ilFrmTargetImage",
                                scraper::CaseSensitivity::CaseSensitive,
                            ) =>
                        {
                            ElementRef::wrap(child).map(text_of)
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let parts: Vec<String> = header
            .split('|')
            .map(|part| part.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|part| !part.is_empty())
            .collect();
        let (author, login, date) = match parts.as_slice() {
            [author, login, date, ..] => (author.clone(), Some(login.clone()), date.clone()),
            [author, date] => (author.clone(), None, date.clone()),
            [author] => (author.clone(), None, String::new()),
            [] => (String::new(), None, String::new()),
        };

        let title = post
            .select(&title_selector)
            .next()
            .map(text_of)
            .unwrap_or_default();

        let content = match post.select(&content_selector).next() {
            Some(content) => html_to_markdown(&content.inner_html())?,
            None => continue,
        };
        images.extend(content.images);

        posts.push(Post {
            id,
            level,
            author,
            login,
            date,
            title,
            content: content.text,
        });
    }

    Ok((posts, images))
}

/// Whether `title` only repeats the thread's title, like "Re: Exam" in the thread "Exam".
fn repeats_title(title: &str, thread_title: &str) -> bool {
    let mut title = title.trim();
    while let Some(rest) = title
        .strip_prefix("Re:")
        .or_else(|| title.strip_prefix("RE:"))
        .or_else(|| title.strip_prefix("AW:"))
    {
        title = rest.trim_start();
    }
    title.is_empty() || title == thread_title
}

fn render_thread(posts: &[Post], revision: Option<&str>) -> String {
    let thread_title = posts
        .first()
        .map(|post| post.title.as_str())
        .unwrap_or_default();
    let mut out = format!("# {}\n", thread_title);

    // authors of the posts on the path to the current one, by level
    let mut authors: Vec<&str> = Vec::new();

    for post in posts {
        authors.truncate(post.level.saturating_sub(1));
        let replying_to = if post.level > 1 { authors.last() } else { None };

        out.push_str("\n---\n\n");
        out.push_str(&format!("**{}**", post.author));
        if let Some(login) = &post.login {
            out.push_str(&format!(" ({})", login));
        }
        if !post.date.is_empty() {
            out.push_str(&format!(" · {}", post.date));
        }
        if let Some(parent) = replying_to {
            out.push_str(&format!(" · replying to **{}**", parent));
        }
        out.push('\n');

        if !repeats_title(&post.title, thread_title) {
            out.push_str(&format!("\n### {}\n", post.title));
        }
        if !post.content.is_empty() {
            out.push_str(&format!("\n{}\n", post.content));
        }

        authors.push(&post.author);
    }

    if let Some(revision) = revision {
        out.push_str(&format!(
            "\n{}{}{}\n",
            REVISION_PREFIX, revision, REVISION_SUFFIX
        ));
    }

    out
}

/// Downloads the thread at `url` into the file `name` in `dir`, with the images of its posts.
pub(crate) async fn save_thread(
    client: &Client,
    url: &Url,
    revision: Option<&str>,
    dir: &Path,
    name: &str,
) -> Result<()> {
    let images_dir = dir.join(ASSETS_DIR);

    let first_page = request_page(url.as_str(), client).await?;
    let (mut posts, images) = parse_posts(&first_page)?;
    download_images(client, &images, &images_dir).await?;

    for page_url in list_pages(&first_page)?
        .into_iter()
        .filter(|page| query_value(page, "thr_pk") == query_value(url, "thr_pk"))
    {
        let page = request_page(page_url.as_str(), client).await?;
        let (page_posts, images) = parse_posts(&page)?;
        download_images(client, &images, &images_dir).await?;

        let before = posts.len();
        for post in page_posts {
            if !posts.iter().any(|known| known.id == post.id) {
                posts.push(post);
            }
        }
        if posts.len() == before {
            break;
        }
    }

    let file = dir.join(name);
    std::fs::write(&file, render_thread(&posts, revision))
        .with_context(|| format!("Could not write {}", file.display()))
}

/// Downloads the thread again if it changed since `file` was saved.
/// Returns whether it was downloaded.
pub(crate) async fn update_thread(
    client: &Client,
    url: &Url,
    revision: Option<&str>,
    dir: &Path,
    name: &str,
) -> Result<bool> {
    let Some(revision) = revision else {
        return Ok(false);
    };
    let marker = format!("{}{}{}", REVISION_PREFIX, revision, REVISION_SUFFIX);
    if std::fs::read_to_string(dir.join(name)).is_ok_and(|saved| saved.contains(&marker)) {
        return Ok(false);
    }

    save_thread(client, url, Some(revision), dir, name).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"<html><body>
        <div class="il-viewcontrol-pagination">
            <button class="btn btn-link engaged" data-action="/ilias.php?cmdClass=ilObjForumGUI&ref_id=7&page=0">1</button>
            <button class="btn btn-link" data-action="/ilias.php?cmdClass=ilObjForumGUI&ref_id=7&page=1">2</button>
            <span class="browse next"><a href="/ilias.php?cmdClass=ilObjForumGUI&ref_id=7&page=1">next</a></span>
        </div>
        <ul><li class="il-std-item-container"><div class="il-item il-std-item">
            <h4 class="il-item-title"><a href="ilias.php?cmdClass=ilObjForumGUI&cmd=viewThread&ref_id=7&thr_pk=11&page=0">Exam: dates</a></h4>
            <div class="row">
                <span class="il-item-property-name">Beitr&auml;ge</span><span class="il-item-property-value">2 (1 Ungelesen)</span>
                <span class="il-item-property-name">Letzter Beitrag</span><span class="il-item-property-value">30. Nov 2026, 19:53</span>
            </div>
        </div></li></ul></body></html>"#;

    #[test]
    fn parses_thread_list_and_pages() {
        assert_eq!(
            parse_thread_list(LIST).unwrap(),
            vec![ThreadEntry {
                id: "11".to_string(),
                title: "Exam: dates".to_string(),
                url: Url::parse("https://ecampus.uni-bonn.de/ilias.php?cmdClass=ilObjForumGUI&cmd=viewThread&ref_id=7&thr_pk=11&page=0").unwrap(),
                revision: Some("30. Nov 2026, 19:53".to_string()),
            }]
        );
        assert_eq!(
            list_pages(LIST).unwrap(),
            vec![
                Url::parse(
                    "https://ecampus.uni-bonn.de/ilias.php?cmdClass=ilObjForumGUI&ref_id=7&page=1"
                )
                .unwrap()
            ]
        );
    }

    fn post(
        id: &str,
        level: usize,
        author: &str,
        login: &str,
        title: &str,
        content: &str,
    ) -> String {
        format!(
            r#"<li class="ilFrmPostRow tblrow1 ilFrmPost-level-{level}"><div>
            <div class="ilFrmPostContentContainer"><a id="{id}"></a>
                <div class="ilFrmPostHeader"><span class="small">{author} | <a href="ilias.php?cmd=showUser">{login}</a>
                    | 30. Nov 2026, 18:27
                    <span class="ilFrmTargetImage"><a href="x"><span class="bulky-label">Auswählen</span></a></span><br/></span>
                    <div class="ilFrmPostTitle"><a href="x"><b>{title}</b></a></div>
                </div>
                <div class="ilFrmPostContent">{content}</div>
            </div></div></li>"#
        )
    }

    #[test]
    fn renders_threads() {
        let page = format!(
            "<html><body><ul>{}{}{}{}</ul></body></html>",
            post("1", 1, "Ada", "ada1", "Exam", "When is it?<br />Thanks"),
            post(
                "2",
                2,
                "Bob",
                "bob2",
                "Re: Exam",
                "On <strong>Monday</strong>."
            ),
            post("3", 3, "Ada", "ada1", "Room", "Which room?"),
            post(
                "4",
                2,
                "Cy",
                "cy3",
                "AW: Re: Exam",
                "<img src=\"./data/ecampus/mobs/mm_5/a.png?il_wac_token=t\">"
            ),
        );

        let (posts, images) = parse_posts(&page).unwrap();
        assert_eq!(
            images,
            vec![(
                Url::parse(
                    "https://ecampus.uni-bonn.de/data/ecampus/mobs/mm_5/a.png?il_wac_token=t"
                )
                .unwrap(),
                "mm_5_a.png".to_string()
            )]
        );

        assert_eq!(
            render_thread(&posts, Some("30. Nov 2026, 19:53")),
            "# Exam\n\n---\n\n\
             **Ada** (ada1) · 30. Nov 2026, 18:27\n\nWhen is it?  \nThanks\n\n---\n\n\
             **Bob** (bob2) · 30. Nov 2026, 18:27 · replying to **Ada**\n\nOn **Monday**.\n\n---\n\n\
             **Ada** (ada1) · 30. Nov 2026, 18:27 · replying to **Bob**\n\n### Room\n\nWhich room?\n\n---\n\n\
             **Cy** (cy3) · 30. Nov 2026, 18:27 · replying to **Ada**\n\n![](<.assets/mm_5_a.png>)\n\n\
             <!-- ecampus-scraper revision: 30. Nov 2026, 19:53 -->\n"
        );
    }
}
