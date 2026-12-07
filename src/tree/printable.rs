use colored::*;

use crate::tree::linkable::Linkable;
use crate::tree::tree_node::TreeNode;

pub trait Printable<T: Printable<T>>: TreeNode<T> + Linkable<T> {
    fn should_print(&self) -> bool;

    fn print(&self)
    where
        Self: Sized,
    {
        self.print_node_with_children(0);
    }

    fn print_node_with_children(&self, indent: usize)
    where
        Self: Sized,
    {
        self.print_node(indent);

        let children: &Vec<T> = self.get_children();
        for child in children {
            child.print_node_with_children(indent.saturating_add(1));
        }
    }

    fn print_node(&self, indent: usize) {
        if !self.should_print() {
            return;
        }

        let prefix = match indent.checked_sub(1) {
            Some(depth) => format!("{}├── ", "│   ".repeat(depth)),
            None => String::new(),
        };

        let color = self.get_color(indent);

        let out = self.represent();
        let colored_name = out.color(color);

        println!("{}{}", prefix, colored_name);
    }
}
