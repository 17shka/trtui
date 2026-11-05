//! Дерево ключей.
//!
//! Ключи хранятся плоско (`settings.menu.title`), но показываются иерархией —
//! так же, как они выглядят во вложенном YAML. Группы (ветки) можно свернуть,
//! порядок задаётся сортировкой.

use std::cmp::Ordering;
use std::collections::HashSet;

/// Режим сортировки: по алфавиту и/или по длине имени, обратный порядок и
/// сначала не переведённые.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SortOptions {
    pub alpha: bool,
    pub length: bool,
    pub reverse: bool,
    pub missing_first: bool,
}

impl SortOptions {
    /// Все режимы включены — так каталог выглядит сразу упорядоченным.
    pub fn all() -> Self {
        Self {
            alpha: true,
            length: true,
            reverse: false,
            missing_first: false,
        }
    }

    /// Сравнение имён по включённым режимам.
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        let ord = match (self.alpha, self.length) {
            (true, true) => a
                .cmp(b)
                .then_with(|| a.chars().count().cmp(&b.chars().count())),
            (true, false) => a.cmp(b),
            (false, true) => a
                .chars()
                .count()
                .cmp(&b.chars().count())
                .then_with(|| a.cmp(b)),
            (false, false) => Ordering::Equal,
        };
        if self.reverse { ord.reverse() } else { ord }
    }
}

/// Узел дерева ключей.
pub struct Node {
    /// Последний сегмент пути.
    pub name: String,
    /// Полный путь через точку.
    pub path: String,
    /// Есть ли у ключа перевод.
    pub leaf: bool,
    pub children: Vec<Node>,
}

/// Строка дерева — одна отображаемая строка списка ключей.
pub struct Row {
    pub path: String,
    pub name: String,
    /// Ветки и отступы перед именем: `│   ├── `.
    pub prefix: String,
    /// Есть ли у ключа перевод.
    pub leaf: bool,
    /// Сколько ключей скрыто в свёрнутой группе.
    #[allow(dead_code)]
    pub hidden: usize,
}

/// Дерево ключей и его плоский список строк.
pub struct KeyTree {
    pub rows: Vec<Row>,
}

impl KeyTree {
    /// Собирает дерево по списку ключей.
    ///
    /// `sort` задаёт порядок групп и ключей внутри них, `collapsed` — пути
    /// свёрнутых групп, содержимое которых в список не попадает.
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
                hidden: if is_collapsed {
                    count_leaves(&root.children)
                } else {
                    0
                },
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

    /// Ключи-потомки ветки (включая её саму, если это лист).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn leaves(&self, path: &str) -> Vec<String> {
        let prefix = format!("{path}.");
        self.rows
            .iter()
            .filter(|row| row.leaf && (row.path == path || row.path.starts_with(&prefix)))
            .map(|row| row.path.clone())
            .collect()
    }
}

/// Все группы дерева — пути, которые являются не последним сегментом ключа.
/// Список не зависит от того, какие группы свёрнуты.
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

/// Сортирует группы и ключи внутри них.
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
        let hidden = if is_collapsed {
            count_leaves(&node.children)
        } else {
            0
        };
        rows.push(Row {
            path: node.path.clone(),
            name: node.name.clone(),
            prefix: format!("{prefix}{connector}"),
            leaf: node.leaf,
            hidden,
        });
        if is_collapsed {
            continue;
        }
        let child_prefix = format!("{prefix}{}", if last { "    " } else { "│   " });
        collect(&node.children, &child_prefix, collapsed, rows);
    }
}

/// Сколько ключей спрятано в поддереве.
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
                alpha: false,
                length: false,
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
        let menu = tree
            .rows
            .iter()
            .find(|row| row.name == "menu")
            .expect("menu");
        assert_eq!(menu.hidden, 1);
    }

    #[test]
    fn leaves_of_branch_are_collected() {
        let tree = KeyTree::build(
            &keys(&["a.b", "a.c.d", "e"]),
            &SortOptions::all(),
            &HashSet::new(),
        );
        assert_eq!(
            tree.leaves("a"),
            vec!["a.b".to_string(), "a.c.d".to_string()]
        );
        assert_eq!(tree.leaves("e"), vec!["e".to_string()]);
    }

    #[test]
    fn sorting_by_length_and_alpha() {
        let by_length = KeyTree::build(
            &keys(&["bb", "a", "ccc"]),
            &SortOptions {
                alpha: false,
                length: true,
                reverse: false,
                missing_first: false,
            },
            &HashSet::new(),
        );
        assert_eq!(rows_of(&by_length), vec!["a", "bb", "ccc"]);

        let by_alpha = KeyTree::build(
            &keys(&["bb", "a", "ccc"]),
            &SortOptions {
                alpha: true,
                length: false,
                reverse: false,
                missing_first: false,
            },
            &HashSet::new(),
        );
        assert_eq!(rows_of(&by_alpha), vec!["a", "bb", "ccc"]);

        let unsorted = KeyTree::build(
            &keys(&["bb", "a", "ccc"]),
            &SortOptions {
                alpha: false,
                length: false,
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
