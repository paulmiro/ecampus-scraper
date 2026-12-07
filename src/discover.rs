use anyhow::{Context, Result};
use reqwest::Client;
use scraper::{Html, Selector};
use url::Url;

use crate::ecampus::base_url;
use crate::scraper::scrapeables::request::request_page;

/// The overview of the courses and groups the user is a member of.
const MEMBERSHIPS_PAGE: &str = "ilias.php?baseClass=ilmembershipoverviewgui";
/// Suffix of the query parameter that selects a page of the overview.
const PAGE_PARAMETER: &str = "_blnavpage";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Membership {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) is_group: bool,
}

/// All courses and groups the user is a member of, most recently created first.
pub(crate) async fn fetch_memberships(client: &Client) -> Result<Vec<Membership>> {
    let base = base_url()?;
    let first = base.join(MEMBERSHIPS_PAGE)?;
    let text = request_page(first.as_str(), client)
        .await
        .context("Could not load the list of your courses")?;
    let document = Html::parse_document(&text);

    let mut memberships = Vec::new();
    match last_page(&document, &base) {
        // eCampus remembers the last page that was shown, so every page is requested explicitly
        Some((url, parameter, last)) => {
            for page in 0..=last {
                let mut url = url.clone();
                set_query_parameter(&mut url, &parameter, &page.to_string());
                let text = request_page(url.as_str(), client)
                    .await
                    .context("Could not load the list of your courses")?;
                memberships.extend(parse_memberships(&Html::parse_document(&text)));
            }
        }
        None => memberships.extend(parse_memberships(&document)),
    }

    // IDs increase over time, and eCampus does not show when the user joined
    memberships.sort_by_key(|membership| std::cmp::Reverse(membership.id));
    memberships.dedup_by_key(|membership| membership.id);
    Ok(memberships)
}

fn parse_memberships(document: &Html) -> Vec<Membership> {
    let Ok(selector) = Selector::parse(".il-item-title a[href]") else {
        return Vec::new();
    };

    document
        .select(&selector)
        .filter_map(|link| {
            let href = link.value().attr("href")?;
            let (_, rest) = href.split_once("/go/")?;
            let (kind, id) = rest.split_once('/')?;
            let is_group = match kind {
                "crs" => false,
                "grp" => true,
                _ => return None,
            };
            let id = id.trim_end_matches('/').parse().ok()?;
            let name = link.text().collect::<String>();
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");

            Some(Membership { id, name, is_group })
        })
        .collect()
}

/// A link to a page of the overview, the name of its page parameter, and the number of the last page.
fn last_page(document: &Html, base: &Url) -> Option<(Url, String, u32)> {
    let selector = Selector::parse("a[href], button[data-action]").ok()?;

    document
        .select(&selector)
        .filter_map(|element| {
            let link = element
                .value()
                .attr("href")
                .or_else(|| element.value().attr("data-action"))?;
            let url = base.join(link).ok()?;
            let (parameter, page) = url
                .query_pairs()
                .find(|(key, _)| key.ends_with(PAGE_PARAMETER))?;
            let page = page.parse().ok()?;
            Some((url.clone(), parameter.into_owned(), page))
        })
        .max_by_key(|(_, _, page)| *page)
}

fn set_query_parameter(url: &mut Url, parameter: &str, value: &str) {
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(key, old)| {
            let value = if key == parameter { value } else { &old };
            (key.into_owned(), value.to_string())
        })
        .collect();
    url.query_pairs_mut().clear().extend_pairs(pairs);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><body>
        <span class="btn btn-ctrl browse previous"><a class="glyph" href="ilias.php?baseClass=ilmembershipoverviewgui&amp;cmdNode=lf%3A88&amp;pdmem_0_blnavpage=0">&lt;</a></span>
        <button class="btn btn-link" data-action="ilias.php?baseClass=ilmembershipoverviewgui&amp;cmdNode=lf%3A88&amp;pdmem_0_blnavpage=2">3</button>
        <div class="il-item-group"><h3>Geographie</h3><ul>
        <li><h4 class="il-item-title"><a href="https://ecampus.uni-bonn.de/go/crs/12">  Einführung in
            die Geographie </a></h4></li>
        <li><h4 class="il-item-title"><a href="https://ecampus.uni-bonn.de/go/grp/34">Tutorium</a></h4></li>
        <li><h4 class="il-item-title"><a href="https://ecampus.uni-bonn.de/go/cat/56">Kategorie</a></h4></li>
        </ul></div>
        <div class="il-item-notification-title"><a href="https://ecampus.uni-bonn.de/go/crs/78">x</a></div>
        </body></html>"#;

    #[test]
    fn parses_courses_and_groups() {
        assert_eq!(
            parse_memberships(&Html::parse_document(PAGE)),
            vec![
                Membership {
                    id: 12,
                    name: "Einführung in die Geographie".to_string(),
                    is_group: false
                },
                Membership {
                    id: 34,
                    name: "Tutorium".to_string(),
                    is_group: true
                },
            ]
        );
    }

    #[test]
    fn finds_the_last_page() {
        let base = base_url().unwrap();
        let (mut url, parameter, last) = last_page(&Html::parse_document(PAGE), &base).unwrap();

        assert_eq!(parameter, "pdmem_0_blnavpage");
        assert_eq!(last, 2);

        set_query_parameter(&mut url, &parameter, "1");
        assert_eq!(
            url.as_str(),
            "https://ecampus.uni-bonn.de/ilias.php?baseClass=ilmembershipoverviewgui&cmdNode=lf%3A88&pdmem_0_blnavpage=1"
        );
        assert_eq!(
            last_page(&Html::parse_document("<a href=\"x\">x</a>"), &base),
            None
        );
    }
}
