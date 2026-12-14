use colored::*;
use reqwest::Client;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::course::Course;

use crate::scraper::scrapable::Scrapeable;
use crate::scraper::scrape_object::ScrapeObject;
use crate::scraper::scrape_options::ScrapeOptions;

const MAX_CONCURRENT_REQUESTS: usize = 10;

pub async fn scrape_courses<'a>(
    client: &Client,
    courses: Vec<&'a Course>,
    opts: &ScrapeOptions,
) -> Vec<(&'a Course, ScrapeObject)> {
    let roots: Vec<(Box<dyn Scrapeable>, ScrapeOptions)> = courses
        .iter()
        .enumerate()
        .filter_map(|(index, course)| match course.build_remote_root(index) {
            Ok(root) => Some((root, course.scrape_options(opts))),
            Err(e) => {
                eprintln!("Skipping course {}: {:?}", course.name, e);
                None
            }
        })
        .collect();

    let output = format!(
        ">> Scraping courses: {}",
        courses
            .iter()
            .map(|course| course.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    )
    .color(Color::Blue);
    println!("{}", output);

    let scraped_roots = scrape_trees(client.clone(), roots).await;

    scraped_roots
        .into_iter()
        .filter_map(|root| {
            let course = courses
                .iter()
                .find(|course| course.get_root_url().is_ok_and(|url| url == root.url))?;
            Some((*course, root))
        })
        .collect()
}

async fn scrape_trees(
    client: Client,
    roots: Vec<(Box<dyn Scrapeable>, ScrapeOptions)>,
) -> Vec<ScrapeObject> {
    let start = Instant::now();

    let nodes = scrape_all_nodes(client, roots).await;
    let tree = build_tree(nodes);

    println!(">> Scraped in {:.1?}", start.elapsed());

    tree
}

/// Scrapes the roots and, breadth first, everything below them, each with the options of its root.
async fn scrape_all_nodes(
    client: Client,
    roots: Vec<(Box<dyn Scrapeable>, ScrapeOptions)>,
) -> HashMap<Uuid, ScrapeObject> {
    let client = Arc::new(client);
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_REQUESTS));

    let mut tasks = JoinSet::new();
    let spawn = |tasks: &mut JoinSet<_>, item: Box<dyn Scrapeable>, opts: Arc<ScrapeOptions>| {
        let client = client.clone();
        let semaphore = semaphore.clone();

        tasks.spawn(async move {
            let result = match semaphore.acquire_owned().await {
                Ok(_permit) => item.scrape(&client, &opts).await,
                Err(e) => Err(e.into()),
            };
            (item.get_url(), opts, result)
        });
    };

    for (root, opts) in roots {
        spawn(&mut tasks, root, Arc::new(opts));
    }

    let mut nodes = HashMap::new();
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok((_, opts, Ok((node, children)))) => {
                nodes.insert(node.id, node);
                for child in children {
                    spawn(&mut tasks, child, opts.clone());
                }
            }
            Ok((url, _, Err(e))) => eprintln!("Error scraping {}: {:?}", url, e),
            Err(e) => eprintln!("Scraping task failed: {}", e),
        }
    }

    nodes
}

/// Assembles the flat list of scraped nodes into trees, returning the roots.
fn build_tree(mut nodes: HashMap<Uuid, ScrapeObject>) -> Vec<ScrapeObject> {
    let mut children_of: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    let mut root_ids = Vec::new();

    for node in nodes.values() {
        match node.parent {
            Some(parent) => children_of.entry(parent).or_default().push(node.id),
            None => root_ids.push(node.id),
        }
    }

    fn attach(
        id: Uuid,
        nodes: &mut HashMap<Uuid, ScrapeObject>,
        children_of: &HashMap<Uuid, Vec<Uuid>>,
    ) -> Option<ScrapeObject> {
        let mut node = nodes.remove(&id)?;

        if let Some(child_ids) = children_of.get(&id) {
            node.children = child_ids
                .iter()
                .filter_map(|child| attach(*child, nodes, children_of))
                .collect();
            node.children.sort_by_key(|child| child.order_index);
        }

        Some(node)
    }

    let mut roots: Vec<ScrapeObject> = root_ids
        .into_iter()
        .filter_map(|id| attach(id, &mut nodes, &children_of))
        .collect();
    roots.sort_by_key(|root| root.order_index);

    roots
}
