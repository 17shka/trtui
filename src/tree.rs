//! Key tree.
//!
//! Keys are stored flat (`settings.menu.title`) but shown as a hierarchy —
//! just like they look in nested YAML. Groups (branches) can be collapsed,
//! order is set by sorting.

use std::cmp::Ordering;
use std::collections::HashSet;

/// Sort criterion type.
/// untranslated first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortType {
    /// Sort by key name (A-Z).
    ByName,
    /// Sort by key name length.
    ByLength,
}

/// Single sort criterion with optional reverse order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SortCriterion {
    pub sort_type: SortType,
    pub inverse: bool,
}

/// Sort mode: criteria list, reverse order, and/or untranslated first.
#[derive(Clone, Debug)]
pub struct SortOptions {
    pub enabled: bool,
    pub criteria: Vec<SortCriterion>,
    pub reverse: bool,
    pub missing_first: bool,
}

impl SortOptions {
    /// All modes enabled — so the catalog looks ordered right away.
    pub fn all() -> Self {
        Self {
            enabled: true,
            criteria: vec![
                SortCriterion {
                    sort_type: SortType::ByName,
                    inverse: false,
                },
                SortCriterion {
                    sort_type: SortType::ByLength,
                    inverse: false,
                },
            ],
            reverse: false,
            missing_first: false,
        }
    }

    /// Compare names by the enabled criteria.
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        if !self.enabled || self.criteria.is_empty() {
            return Ordering::Equal;
        }
        let mut ord = Ordering::Equal;
        for criterion in &self.criteria {
            let cmp = match criterion.sort_type {
                SortType::ByName => a.cmp(b),
                SortType::ByLength => a.chars().count().cmp(&b.chars().count()),
            };
            let cmp = if criterion.inverse {
                cmp.reverse()
            } else {
                cmp
            };
            if cmp != Ordering::Equal {
                ord = cmp;
                break;
            }
        }
        if ord == Ordering::Equal {
            ord = a.cmp(b);
        }
        if self.reverse { ord.reverse() } else { ord }
    }
}

/// Tree key node.
pub struct Node {
    /// Last path segment.
    pub name: String,
    /// Full dot-separated path.
    pub path: String,
    /// Whether the key has a translation.
    pub leaf: bool,
    pub children: Vec<Node>,
}

/// Tree row — one displayed line of the key list.
pub struct Row {
    pub path: String,
    pub name: String,
    /// Branches and indent before the name: `│   ├── `.
    pub prefix: String,
    /// Whether the key has a translation.
    pub leaf: bool,
}

/// Key tree and its flat list of rows.
pub struct KeyTree {
    pub rows: Vec<Row>,
}

impl KeyTree {
    /// Builds the tree from a list of keys.
    ///
    /// `sort` sets the order of groups and keys inside them, `collapsed` —
    /// paths of collapsed groups whose contents don't enter the list.
    pub fn build(keys: &[String], sort: &SortOptions, collapsed: &HashSet<String>) -> KeyTree {
        let mut roots = Vec::new();
        for key in keys {
            let parts: Vec<&str> = key.split('.').collect();
            insert(&mut roots, &parts, "");
        }
        sort_tree(&mut roots, sort);

        let mut rows = Vec::new();
        for root in &roots {
            let is_collapsed = collapsed.contains(&root.path);
            rows.push(Row {
                path: root.path.clone(),
                name: root.name.clone(),
                prefix: String::new(),
                leaf: root.leaf,
            });
            if is_collapsed {
                continue;
            }
            collect(&root.children, "", collapsed, &mut rows);
        }
        KeyTree { rows }
    }

    pub fn row(&self, idx: usize) -> Option<&Row> {
        self.rows.get(idx)
    }
}

/// All groups of the tree — paths that are not the last segment of a key.
/// The list does not depend on which groups are collapsed.
pub fn groups(keys: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in keys {
        let parts: Vec<&str> = key.split('.').collect();
        for i in 1..parts.len() {
            let path = parts[..i].join(".");
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

fn insert(nodes: &mut Vec<Node>, parts: &[&str], parent: &str) {
    let name = parts[0];
    let path = if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}.{name}")
    };
    let idx = match nodes.iter().position(|n| n.name == name) {
        Some(idx) => idx,
        None => {
            nodes.push(Node {
                name: name.to_string(),
                path: path.clone(),
                leaf: false,
                children: Vec::new(),
            });
            nodes.len() - 1
        }
    };
    if parts.len() == 1 {
        nodes[idx].leaf = true;
    } else {
        insert(&mut nodes[idx].children, &parts[1..], &path);
    }
}

/// Sort groups and keys within them.
fn sort_tree(nodes: &mut [Node], sort: &SortOptions) {
    nodes.sort_by(|a, b| sort.compare(&a.name, &b.name));
    for node in nodes.iter_mut() {
        sort_tree(&mut node.children, sort);
    }
}

fn collect(nodes: &[Node], prefix: &str, collapsed: &HashSet<String>, rows: &mut Vec<Row>) {
    for (i, node) in nodes.iter().enumerate() {
        let last = i + 1 == nodes.len();
        let connector = if last { "└── " } else { "├── " };
        let is_collapsed = collapsed.contains(&node.path);
        rows.push(Row {
            path: node.path.clone(),
            name: node.name.clone(),
            prefix: format!("{prefix}{connector}"),
            leaf: node.leaf,
        });
        if is_collapsed {
            continue;
        }
        let child_prefix = format!("{prefix}{}", if last { "    " } else { "│   " });
        collect(&node.children, &child_prefix, collapsed, rows);
    }
}

/// How many keys are hidden in the subtree.
#[allow(dead_code)]
fn count_leaves(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|node| usize::from(node.leaf) + count_leaves(&node.children))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn rows_of(tree: &KeyTree) -> Vec<String> {
        tree.rows
            .iter()
            .map(|row| format!("{}{}", row.prefix, row.name))
            .collect()
    }

    #[test]
    fn tree_is_rendered_as_hierarchy() {
        let tree = KeyTree::build(
            &keys(&[
                "settings.menu.title",
                "settings.menu.appearance.title",
                "settings.menu.appearance.theme",
                "settings.menu.language",
                "settings.general",
                "settings.advanced",
                "settings.about",
            ]),
            &SortOptions::all(),
            &HashSet::new(),
        );

        assert_eq!(
            rows_of(&tree),
            vec![
                "settings",
                "├── about",
                "├── advanced",
                "├── general",
                "└── menu",
                "    ├── appearance",
                "    │   ├── theme",
                "    │   └── title",
                "    ├── language",
                "    └── title",
            ]
        );
    }

    #[test]
    fn tree_keeps_file_order_without_sorting() {
        let tree = KeyTree::build(
            &keys(&[
                "settings.menu.title",
                "settings.menu.appearance.title",
                "settings.menu.appearance.theme",
                "settings.menu.language",
                "settings.general",
                "settings.advanced",
                "settings.about",
            ]),
            &SortOptions {
                enabled: false,
                criteria: Vec::new(),
                reverse: false,
                missing_first: false,
            },
            &HashSet::new(),
        );

        assert_eq!(
            rows_of(&tree),
            vec![
                "settings",
                "├── menu",
                "│   ├── title",
                "│   ├── appearance",
                "│   │   ├── title",
                "│   │   └── theme",
                "│   └── language",
                "├── general",
                "├── advanced",
                "└── about",
            ]
        );
    }

    #[test]
    fn collapsed_group_hides_its_keys() {
        let collapsed: HashSet<String> = ["settings.menu".to_string()].into_iter().collect();
        let tree = KeyTree::build(
            &keys(&["settings.menu.title", "settings.about"]),
            &SortOptions::all(),
            &collapsed,
        );

        assert_eq!(rows_of(&tree), vec!["settings", "├── about", "└── menu"]);
    }

    #[test]
    fn sorting_by_length_and_alpha() {
        let by_length = KeyTree::build(
            &keys(&["bb", "a", "ccc"]),
            &SortOptions {
                enabled: true,
                criteria: vec![SortCriterion {
                    sort_type: SortType::ByLength,
                    inverse: false,
                }],
                reverse: false,
                missing_first: false,
            },
            &HashSet::new(),
        );
        assert_eq!(rows_of(&by_length), vec!["a", "bb", "ccc"]);

        let by_alpha = KeyTree::build(
            &keys(&["bb", "a", "ccc"]),
            &SortOptions {
                enabled: true,
                criteria: vec![SortCriterion {
                    sort_type: SortType::ByName,
                    inverse: false,
                }],
                reverse: false,
                missing_first: false,
            },
            &HashSet::new(),
        );
        assert_eq!(rows_of(&by_alpha), vec!["a", "bb", "ccc"]);

        let unsorted = KeyTree::build(
            &keys(&["bb", "a", "ccc"]),
            &SortOptions {
                enabled: true,
                criteria: Vec::new(),
                reverse: false,
                missing_first: false,
            },
            &HashSet::new(),
        );
        assert_eq!(rows_of(&unsorted), vec!["bb", "a", "ccc"]);
    }

    #[test]
    fn flat_keys_stay_flat() {
        let tree = KeyTree::build(
            &keys(&["Hello world"]),
            &SortOptions::all(),
            &HashSet::new(),
        );
        assert_eq!(tree.rows.len(), 1);
        assert_eq!(tree.rows[0].prefix, "");
        assert_eq!(tree.rows[0].name, "Hello world");
    }

    #[test]
    fn roots_are_top_level_keys() {
        let tree = KeyTree::build(
            &keys(&["settings.menu.title", "about"]),
            &SortOptions::all(),
            &HashSet::new(),
        );
        let roots: Vec<&str> = tree
            .rows
            .iter()
            .filter(|row| !row.prefix.contains("─"))
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(roots, vec!["about", "settings"]);
    }
}
