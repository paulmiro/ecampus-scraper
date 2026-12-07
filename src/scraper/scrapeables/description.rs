use anyhow::{Context, Result};
use reqwest::Client;
use std::path::Path;
use url::Url;

use crate::scraper::markdown::{ASSETS_DIR, download_images, html_to_markdown};
use crate::scraper::scrapeables::request::request_page;
use crate::utils::selector;

/// Names of the files the page content of courses, folders and forums is saved to.
pub(crate) const COURSE_FILE: &str = "course.md";
pub(crate) const FORUM_FILE: &str = "forum.md";

/// ILIAS marks the start of a container's editable page content with this comment.
const PAGE_START: &str = "<!--COPage-PageTop-->";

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

    let markdown = html_to_markdown(content)?;
    if markdown.text.is_empty() {
        return Ok(None);
    }

    Ok(Some(Description {
        markdown: format!("{}\n", markdown.text),
        images: markdown.images,
    }))
}

/// Downloads the description of the container page at `page_url` into the file `name` in `dir`.
/// Returns whether the description file was created or changed.
pub(crate) async fn save_description(
    client: &Client,
    page_url: &Url,
    dir: &Path,
    name: &str,
) -> Result<bool> {
    let page = request_page(page_url.as_str(), client).await?;
    let Some(description) = parse_description(&page)? else {
        return Ok(false);
    };

    download_images(client, &description.images, &dir.join(ASSETS_DIR)).await?;

    let file = dir.join(name);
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
             ![](<.assets/mm_42_My Plan.png>)\n\n\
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
    fn converts_accordion_titles_to_headings() {
        let content = r#"<!--COPage-PageTop--><div class="ilc_va_cntr_AccordCntr"><div class="ilc_va_icntr_AccordICntr">
            <div class="il_VAccordionToggleDef"><div class="ilc_va_ihead_AccordIHead" role="button">
            <div class="ilc_va_ihcap_AccordIHeadCap">Technische <strong>Einstellungen</strong> <!--Break--></div></div></div>
            <div class="il_VAccordionContentDef ilAccHideContent"><div class="ilc_va_icont_AccordICont">
            <p class="ilc_Paragraph">Inhalt</p></div></div></div></div>"#;

        assert_eq!(
            parse_description(&page(content)).unwrap().unwrap().markdown,
            "## Technische **Einstellungen**\n\nInhalt\n"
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
        // a forum, whose list of threads follows its page content
        assert_eq!(
            parse_description(&page(
                "<!--COPage-PageTop--><div style=\"clear:both;\"><!--Break--></div>\
                 <div class=\"panel panel-flex il-panel-listing-std-container\">\
                 <h2>Themenübersicht</h2><a href=\"x\">Thread</a></div>"
            ))
            .unwrap(),
            None
        );
    }
}
