use colored::Color;
use std::path::PathBuf;
use url::Url;

use crate::tree::linkable::Linkable;
use crate::tree::printable::Printable;
use crate::tree::tree_comparer::{ComparableTreeNode, compare_trees};
use crate::tree::tree_node::TreeNode;

#[derive(Debug, Clone)]
pub(crate) struct LocalTreeNode {
    pub(crate) is_folder: bool,
    pub(crate) path: PathBuf,
    /// The file name without its extension; for folders the full name.
    pub(crate) name: String,
    pub(crate) file_name: String,
    pub(crate) children: Vec<LocalTreeNode>,
}

impl LocalTreeNode {
    pub(crate) fn new(is_folder: bool, path: PathBuf) -> LocalTreeNode {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = match path.file_stem() {
            Some(stem) if !is_folder => stem.to_string_lossy().into_owned(),
            _ => file_name.clone(),
        };

        LocalTreeNode {
            is_folder,
            path,
            name,
            file_name,
            children: Vec::new(),
        }
    }
}

impl TreeNode<LocalTreeNode> for LocalTreeNode {
    fn get_name(&self) -> &String {
        &self.name
    }

    fn get_color(&self, indent: usize) -> Color {
        if indent == 0 {
            Color::Red
        } else if self.is_folder {
            Color::Blue
        } else {
            Color::Green
        }
    }

    fn is_container(&self) -> bool {
        self.is_folder
    }

    // A remote item's name may or may not already include the file extension
    fn matches_name(&self, name: &str) -> bool {
        self.name == name || self.file_name == name
    }

    fn get_children(&self) -> &Vec<Self> {
        self.children.as_ref()
    }
    fn update_children(&mut self, children: Vec<Self>) {
        self.children = children;
    }
}

impl ComparableTreeNode<LocalTreeNode> for LocalTreeNode {
    fn compare_as_remote<T: TreeNode<T>>(&self, other: &T) -> Self {
        compare_trees(other, self)
    }
    fn compare_as_local<T: TreeNode<T> + Clone>(&self, other: &T) -> T {
        compare_trees(self, other)
    }
}

impl Linkable<LocalTreeNode> for LocalTreeNode {
    fn get_url(&self) -> Option<Url> {
        Url::from_file_path(self.path.as_path()).ok()
    }
}

impl Printable<LocalTreeNode> for LocalTreeNode {
    fn should_print(&self) -> bool {
        true
    }
}
