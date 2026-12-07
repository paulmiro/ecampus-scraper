use crate::course::Course;
use crate::tree::downloadable::PARTIAL_SUFFIX;
use crate::tree::local_tree_node::LocalTreeNode;
use std::fs;
use std::path::PathBuf;

pub(crate) fn build_tree(course: &Course) -> LocalTreeNode {
    let mut root = build_tree_recursive(course.path.clone());
    // the course directory can be named anything, show the course name instead
    root.name = course.name.clone();
    root
}

fn build_tree_recursive(current_path: PathBuf) -> LocalTreeNode {
    let is_folder = current_path.is_dir();
    let mut node = LocalTreeNode::new(is_folder, current_path.clone());

    if is_folder {
        if let Ok(entries) = fs::read_dir(current_path) {
            for entry in entries.flatten() {
                // unfinished downloads do not count as present
                if entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(PARTIAL_SUFFIX)
                {
                    continue;
                }
                node.children.push(build_tree_recursive(entry.path()));
            }
        }
    }

    node
}
