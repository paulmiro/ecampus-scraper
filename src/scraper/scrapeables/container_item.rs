use scraper::{ElementRef, Html, Selector};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerItem {
    pub href: String,
    pub name: String,
    /// Texts like `pdf`, `8.87 MB` or `2. Nov 2026, 13:54` shown below a list entry
    pub properties: Vec<String>,
}

struct ItemLayout {
    /// Selector matching the wrapper of a single entry. If the wrapper itself
    /// is the link (e.g. a plain anchor), leave [`ItemLayout::link`] empty.
    container: &'static str,
    /// Ordered selectors for the entry's target. ILIAS sometimes renders the
    /// target as an anchor (`href`) and sometimes as a button (`data-action`).
    link: &'static [&'static str],
    /// Ordered selectors whose text provides the entry's display name. This is
    /// kept separate from the link because a card's download target may be
    /// hidden in an action menu while its title lives in the caption.
    name: &'static [&'static str],
    /// Fallback selector providing a label if no text name is available.
    label: &'static str,
}

const LAYOUTS: &[ItemLayout] = &[
    // Classic list layout
    ItemLayout {
        container: "a.il_ContainerItemTitle",
        link: &[],
        name: &[],
        label: "",
    },
    // Card/tile layout: the target may live in the image container, in the
    // caption or in the action dropdown, while the human readable name is
    // provided by the caption below the image.
    ItemLayout {
        container: ".il-card",
        link: &[
            ".caption.card-title a",
            ".caption.card-title button",
            ".il-card-image-container a",
            ".il-card-repository-dropdown .dropdown-menu a",
            ".il-card-repository-dropdown .dropdown-menu button",
        ],
        name: &[".caption.card-title"],
        label: "img[alt]",
    },
];

/// Returns the URL an element points to, if it points at something usable.
///
/// ILIAS uses `href` for anchors and `data-action` for buttons; both may
/// contain a placeholder (`#` or an empty action) that must be skipped.
fn target_of(element: &ElementRef) -> Option<String> {
    ["href", "data-action"].iter().find_map(|attribute| {
        let value = element.attr(attribute)?.trim();
        (!value.is_empty() && value != "#").then(|| value.to_string())
    })
}

/// The properties of the list entry `element` belongs to.
fn properties_of(element: &ElementRef) -> Vec<String> {
    let (Ok(entry), Ok(property)) = (
        Selector::parse(".il_ContainerListItem"),
        Selector::parse(".il_ItemProperty"),
    ) else {
        return Vec::new();
    };

    let Some(entry) = element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .find(|ancestor| entry.matches(ancestor))
    else {
        return Vec::new();
    };

    entry
        .select(&property)
        .map(|property| {
            text_of(&property)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|text| !text.is_empty())
        .collect()
}

fn text_of(element: &ElementRef) -> String {
    element.text().collect::<String>().trim().to_string()
}

impl ItemLayout {
    fn extract(&self, container: &ElementRef) -> Option<ContainerItem> {
        let link = self.resolve_link(container);
        let anchor = link.as_ref().unwrap_or(container);
        let href = target_of(anchor)?;

        Some(ContainerItem {
            href,
            name: self.resolve_name(container, link.as_ref()),
            properties: properties_of(container),
        })
    }

    fn resolve_link<'a>(&self, container: &ElementRef<'a>) -> Option<ElementRef<'a>> {
        self.link.iter().find_map(|selector| {
            let selector = Selector::parse(selector).ok()?;
            container
                .select(&selector)
                .find(|element| target_of(element).is_some())
        })
    }

    fn resolve_name(&self, container: &ElementRef, link: Option<&ElementRef>) -> String {
        for selector in self.name {
            let Ok(selector) = Selector::parse(selector) else {
                continue;
            };

            if let Some(element) = container.select(&selector).next() {
                let name = text_of(&element);
                if !name.is_empty() {
                    return name;
                }
            }
        }

        let anchor = link.unwrap_or(container);
        let name = text_of(anchor);
        if !name.is_empty() {
            return name;
        }

        self.label_text(container)
            .or_else(|| anchor.attr("title").map(|value| value.trim().to_string()))
            .or_else(|| {
                anchor
                    .attr("aria-label")
                    .map(|value| value.trim().to_string())
            })
            .unwrap_or_default()
    }

    fn label_text(&self, container: &ElementRef) -> Option<String> {
        let selector = Selector::parse(self.label).ok()?;
        container
            .select(&selector)
            .next()
            .and_then(|element| element.attr("alt"))
            .map(|alt| alt.trim().to_string())
    }
}

/// Extracts every container entry from a page, in document order.
///
/// Each container produces at most one item, so a card whose image and caption
/// point at the same target is only emitted once.
pub fn extract_container_items(document: &Html) -> Vec<ContainerItem> {
    let mut found = Vec::new();

    for layout in LAYOUTS {
        let Ok(selector) = Selector::parse(layout.container) else {
            continue;
        };

        for container in document.select(&selector) {
            if let Some(item) = layout.extract(&container) {
                // Node ids are assigned in document order, which lets us merge
                // the results of all layouts back into page order.
                found.push((container.id(), item));
            }
        }
    }

    found.sort_by_key(|(node_id, _)| *node_id);

    found.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"
        <main>
            <ul class="ilContainerItemsContainer">
                <li class="ilCLI ilObjListRow"><div class="il_ContainerListItem">
                    <h3>
                        <a class="il_ContainerItemTitle" href="https://example.org/goto.php/fold/1">
                            Einleitung &amp; Organisatorisches
                        </a>
                    </h3>
                    <div class="ilListItemSection il_ItemProperties">
                        <span class="il_ItemProperty">pdf&nbsp;&nbsp;</span>
                        <span class="il_ItemProperty">
                            2. Nov 2026, 13:54&nbsp;&nbsp;</span>
                        <span class="il_ItemProperty"> </span>
                    </div>
                </div></li>
            </ul>

            <div class="il-card thumbnail">
                <div class="il-card-image-container">
                    <a href="https://example.org/goto.php/fold/2"><img alt="Öffnen Säule I"></a>
                </div>
                <div class="caption card-title">
                    <a href="https://example.org/goto.php/fold/2">Säule I<span data-list-item-id="x"></span></a>
                </div>
            </div>

            <div class="il-card thumbnail">
                <div class="il-card-image-container">
                    <a href="https://example.org/goto.php/fold/3"><img alt="Öffnen Säule II"></a>
                </div>
            </div>
        </main>
    "#;

    const SUBPAGE: &str = r##"
        <main>
            <div class="il-card thumbnail">
                <div class="il-card-repository-head">
                    <div class="il-card-repository-dropdown">
                        <ul class="dropdown-menu">
                            <li><a href="https://example.org/ilias.php?cmd=sendfile&amp;ref_id=10">Download</a></li>
                            <li><button data-action="https://example.org/ilias.php?cmd=showSummary&amp;ref_id=10">Information</button></li>
                        </ul>
                    </div>
                </div>
                <div class="il-card-image-container">
                    <a href="#"><img alt="Öffnen Folien"></a>
                </div>
                <div class="caption card-title">
                    <button class="btn btn-link" data-action="">Folien.pdf</button>
                    <span data-list-item-id="x"></span>
                </div>
            </div>

            <div class="il-card thumbnail">
                <div class="il-card-image-container">
                    <a href="#"><img alt="Öffnen Videos"></a>
                </div>
                <div class="caption card-title">
                    <button
                        class="btn btn-link"
                        data-action="https://example.org/ilias.php?cmd=forward&amp;ref_id=11"
                    >Videos Säule I</button>
                </div>
            </div>
        </main>
    "##;

    #[test]
    fn extracts_list_and_card_items_in_document_order() {
        let document = Html::parse_document(PAGE);
        let items = extract_container_items(&document);

        assert_eq!(
            items,
            vec![
                ContainerItem {
                    href: "https://example.org/goto.php/fold/1".to_string(),
                    name: "Einleitung & Organisatorisches".to_string(),
                    properties: vec!["pdf".to_string(), "2. Nov 2026, 13:54".to_string()],
                },
                ContainerItem {
                    href: "https://example.org/goto.php/fold/2".to_string(),
                    name: "Säule I".to_string(),
                    properties: vec![],
                },
                ContainerItem {
                    href: "https://example.org/goto.php/fold/3".to_string(),
                    name: "Öffnen Säule II".to_string(),
                    properties: vec![],
                },
            ]
        );
    }

    #[test]
    fn emits_one_item_per_card() {
        let document = Html::parse_document(PAGE);
        let items = extract_container_items(&document);

        assert_eq!(
            items
                .iter()
                .filter(|item| item.href.ends_with("/fold/2"))
                .count(),
            1
        );
    }

    #[test]
    fn follows_button_and_dropdown_targets_on_card_pages() {
        let document = Html::parse_document(SUBPAGE);
        let items = extract_container_items(&document);

        assert_eq!(
            items,
            vec![
                ContainerItem {
                    href: "https://example.org/ilias.php?cmd=sendfile&ref_id=10".to_string(),
                    name: "Folien.pdf".to_string(),
                    properties: vec![],
                },
                ContainerItem {
                    href: "https://example.org/ilias.php?cmd=forward&ref_id=11".to_string(),
                    name: "Videos Säule I".to_string(),
                    properties: vec![],
                },
            ]
        );
    }
}
