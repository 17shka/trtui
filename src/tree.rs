//! Key tree and sort configuration.
//!
//! Keys are stored flat (`settings.menu.title`) but shown as a hierarchy, the
//! way they look in nested YAML. Groups can be collapsed, the order of groups
//! and keys is set by the sort rules.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use strum::{Display, EnumIter, VariantArray};

/// What a sort rule compares.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Display, EnumIter, VariantArray)]
pub enum SortField {
    /// Name — the last path segment.
    Name,
    /// Name length in characters.
    Length,
    /// Whether the entry is translated.
    Translation,
}

/// Direction of a sort rule.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Display, VariantArray)]
pub enum SortDirection {
    /// Ascending: A→Z, short→long, translated first.
    #[default]
    Ascending,
    /// Descending: the reverse of [`SortDirection::Ascending`].
    Descending,
}

impl SortDirection {
    /// The opposite direction.
    pub fn flipped(self) -> Self {
        match self {
            SortDirection::Ascending => SortDirection::Descending,
            SortDirection::Descending => SortDirection::Ascending,
        }
    }
}

/// Enabled sort rule.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SortRule {
    pub field: SortField,
    pub direction: SortDirection,
}

/// Sort field order and enabled rules, plus the data the rules look at.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SortConfig {
    /// Display order of every field; enabled rules are applied in this order.
    order: Vec<SortField>,
    /// Direction of each enabled field.
    directions: HashMap<SortField, SortDirection>,
    /// Names (key paths or language codes) that count as translated.
    translated: HashSet<String>,
}

/// What a rule looks at: the last segment of a key (name, length) and the full
/// path (translations).
#[derive(Clone, Copy)]
struct Entry<'a> {
    name: &'a str,
    path: &'a str,
}

impl Default for SortConfig {
    /// Default order: by name.
    fn default() -> Self {
        Self::by_name()
    }
}

impl SortConfig {
    /// Default order: by name.
    pub fn by_name() -> Self {
        let mut directions = HashMap::new();
        directions.insert(SortField::Name, SortDirection::Ascending);
        Self {
            order: SortField::VARIANTS.to_vec(),
            directions,
            translated: HashSet::new(),
        }
    }

    /// Enabled rules in panel order.
    pub fn rules(&self) -> Vec<SortRule> {
        self.order
            .iter()
            .filter_map(|field| {
                self.directions.get(field).map(|direction| SortRule {
                    field: *field,
                    direction: *direction,
                })
            })
            .collect()
    }

    /// All fields in panel order.
    pub fn ordered_fields(&self) -> &[SortField] {
        &self.order
    }

    /// Is the field used by the rule list.
    #[cfg(test)]
    pub fn is_enabled(&self, field: SortField) -> bool {
        self.directions.contains_key(&field)
    }

    /// Direction of an enabled rule.
    pub fn direction(&self, field: SortField) -> Option<SortDirection> {
        self.directions.get(&field).copied()
    }

    /// One-based position of an enabled rule.
    #[cfg(test)]
    pub fn priority(&self, field: SortField) -> Option<usize> {
        if !self.is_enabled(field) {
            return None;
        }
        let position = self
            .order
            .iter()
            .filter(|candidate| self.is_enabled(**candidate))
            .position(|candidate| *candidate == field)?;
        Some(position + 1)
    }

    /// Turns a rule on or off, keeping the field in place.
    pub fn toggle(&mut self, field: SortField) {
        if self.directions.remove(&field).is_none() {
            self.directions.insert(field, SortDirection::default());
        }
    }

    /// Flips the direction; an off rule is turned on in the descending order.
    pub fn invert(&mut self, field: SortField) {
        match self.directions.get_mut(&field) {
            Some(direction) => *direction = direction.flipped(),
            None => {
                self.directions.insert(field, SortDirection::Descending);
            }
        }
    }

    /// Cycles the three states of a rule: off → on → inverted → off.
    pub fn cycle(&mut self, field: SortField) {
        match self.direction(field) {
            None => self.toggle(field),
            Some(SortDirection::Ascending) => self.invert(field),
            Some(SortDirection::Descending) => self.toggle(field),
        }
    }

    /// Moves a field one step up in the panel order. Returns whether it moved.
    pub fn move_up(&mut self, field: SortField) -> bool {
        self.move_by(field, -1)
    }

    /// Moves a field one step down in the panel order. Returns whether it moved.
    pub fn move_down(&mut self, field: SortField) -> bool {
        self.move_by(field, 1)
    }

    fn move_by(&mut self, field: SortField, delta: isize) -> bool {
        let Some(idx) = self.order.iter().position(|f| *f == field) else {
            return false;
        };
        let target = idx as isize + delta;
        if target < 0 || target >= self.order.len() as isize {
            return false;
        }
        self.order.swap(idx, target as usize);
        true
    }

    /// Replaces the set of translated names.
    pub fn set_translated(&mut self, translated: HashSet<String>) {
        self.translated = translated;
    }

    /// Compares plain strings (language codes) by the enabled rules.
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        self.compare_entries(Entry { name: a, path: a }, Entry { name: b, path: b })
    }

    /// The first rule that tells the entries apart wins.
    fn compare_entries(&self, a: Entry, b: Entry) -> Ordering {
        self.order
            .iter()
            .filter_map(|field| {
                self.directions
                    .get(field)
                    .map(|direction| (*field, *direction))
            })
            .map(|(field, direction)| {
                let ordering = match field {
                    SortField::Name => a.name.cmp(b.name),
                    SortField::Length => a.name.chars().count().cmp(&b.name.chars().count()),
                    SortField::Translation => {
                        let translated = |entry: Entry| self.translated.contains(entry.path);
                        translated(b).cmp(&translated(a))
                    }
                };
                if direction == SortDirection::Descending {
                    ordering.reverse()
                } else {
                    ordering
                }
            })
            .find(|ordering| ordering.is_ne())
            .unwrap_or(Ordering::Equal)
    }
}

/// Tree node: one key segment.
struct Node {
    /// Last path segment.
    name: String,
    /// Full dot-separated path.
    path: String,
    /// Whether the key has a translation.
    leaf: bool,
    children: Vec<Node>,
}

impl Node {
    fn entry(&self) -> Entry<'_> {
        Entry {
            name: &self.name,
            path: &self.path,
        }
    }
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

impl Row {
    fn new(node: &Node, prefix: String) -> Self {
        Self {
            path: node.path.clone(),
            name: node.name.clone(),
            prefix,
            leaf: node.leaf,
        }
    }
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
    pub fn build(keys: &[String], sort: &SortConfig, collapsed: &HashSet<String>) -> KeyTree {
        let mut roots = Vec::new();
        for key in keys {
            insert(&mut roots, key);
        }
        sort_nodes(&mut roots, sort);

        let mut rows = Vec::new();
        for root in &roots {
            // Top-level keys have no branch characters of their own.
            rows.push(Row::new(root, String::new()));
            if !collapsed.contains(&root.path) {
                push_children(&root.children, "", collapsed, &mut rows);
            }
        }
        KeyTree { rows }
    }

    pub fn row(&self, idx: usize) -> Option<&Row> {
        self.rows.get(idx)
    }
}

/// All groups of the tree: paths that are not the last segment of a key,
/// in order of first appearance. The list does not depend on collapsing.
pub fn groups(keys: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for key in keys {
        for (dot, _) in key.match_indices('.') {
            let group = &key[..dot];
            if seen.insert(group) {
                out.push(group.to_string());
            }
        }
    }
    out
}

/// Puts a flat key into the tree, creating the segments that are missing.
fn insert(mut level: &mut Vec<Node>, key: &str) {
    let mut path = String::new();
    let mut segments = key.split('.').peekable();
    let mut depth = 0usize;
    while let Some(name) = segments.next() {
        if depth > 0 {
            path.push('.');
        }
        path.push_str(name);
        depth += 1;

        let idx = match level.iter().position(|node| node.name == name) {
            Some(idx) => idx,
            None => {
                level.push(Node {
                    name: name.to_string(),
                    path: path.clone(),
                    leaf: false,
                    children: Vec::new(),
                });
                level.len() - 1
            }
        };
        let node = &mut level[idx];
        if segments.peek().is_none() {
            node.leaf = true;
            return;
        }
        level = &mut node.children;
    }
}

/// Sorts groups and keys inside them.
fn sort_nodes(nodes: &mut [Node], sort: &SortConfig) {
    nodes.sort_by(|a, b| sort.compare_entries(a.entry(), b.entry()));
    for node in nodes {
        sort_nodes(&mut node.children, sort);
    }
}

/// Appends the rows of nested nodes. `indent` is the branch prefix of the parent level.
fn push_children(nodes: &[Node], indent: &str, collapsed: &HashSet<String>, rows: &mut Vec<Row>) {
    for (i, node) in nodes.iter().enumerate() {
        let last = i + 1 == nodes.len();
        let connector = if last { "└── " } else { "├── " };
        rows.push(Row::new(node, format!("{indent}{connector}")));
        if !collapsed.contains(&node.path) {
            let child_indent = format!("{indent}{}", if last { "    " } else { "│   " });
            push_children(&node.children, &child_indent, collapsed, rows);
        }
    }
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

    fn unsorted() -> SortConfig {
        SortConfig {
            order: SortField::VARIANTS.to_vec(),
            directions: HashMap::new(),
            translated: HashSet::new(),
        }
    }

    fn only(field: SortField, direction: SortDirection) -> SortConfig {
        let mut sort = SortConfig {
            order: SortField::VARIANTS.to_vec(),
            directions: HashMap::new(),
            translated: HashSet::new(),
        };
        sort.directions.insert(field, direction);
        sort
    }

    const NESTED: &[&str] = &[
        "settings.menu.title",
        "settings.menu.appearance.title",
        "settings.menu.appearance.theme",
        "settings.menu.language",
        "settings.general",
        "settings.advanced",
        "settings.about",
    ];

    #[test]
    fn fields_follow_the_panel_order() {
        let mut sort = SortConfig::by_name();
        sort.toggle(SortField::Translation);
        assert_eq!(
            sort.ordered_fields(),
            &[SortField::Name, SortField::Length, SortField::Translation]
        );

        // Moving a row swaps it with its neighbour in the whole list.
        assert!(sort.move_up(SortField::Length));
        assert_eq!(
            sort.ordered_fields(),
            &[SortField::Length, SortField::Name, SortField::Translation]
        );
        assert!(sort.move_up(SortField::Translation));
        assert_eq!(
            sort.rules().iter().map(|r| r.field).collect::<Vec<_>>(),
            vec![SortField::Translation, SortField::Name]
        );

        // Disabling keeps the row in place.
        sort.toggle(SortField::Name);
        assert_eq!(
            sort.ordered_fields(),
            &[SortField::Length, SortField::Translation, SortField::Name]
        );
        assert_eq!(
            sort.rules().iter().map(|r| r.field).collect::<Vec<_>>(),
            vec![SortField::Translation]
        );
    }

    #[test]
    fn cycle_goes_off_on_inverted() {
        let mut sort = SortConfig::by_name();
        sort.cycle(SortField::Length);
        assert_eq!(
            sort.direction(SortField::Length),
            Some(SortDirection::Ascending)
        );
        sort.cycle(SortField::Length);
        assert_eq!(
            sort.direction(SortField::Length),
            Some(SortDirection::Descending)
        );
        sort.cycle(SortField::Length);
        assert_eq!(sort.direction(SortField::Length), None);
    }

    #[test]
    fn tree_is_rendered_as_hierarchy() {
        let tree = KeyTree::build(&keys(NESTED), &SortConfig::by_name(), &HashSet::new());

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
        let tree = KeyTree::build(&keys(NESTED), &unsorted(), &HashSet::new());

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
            &SortConfig::by_name(),
            &collapsed,
        );

        assert_eq!(rows_of(&tree), vec!["settings", "├── about", "└── menu"]);
    }

    #[test]
    fn sorting_by_length_and_name() {
        let list = keys(&["bb", "a", "ccc"]);
        let build = |sort: &SortConfig| rows_of(&KeyTree::build(&list, sort, &HashSet::new()));

        assert_eq!(
            build(&only(SortField::Length, SortDirection::Ascending)),
            vec!["a", "bb", "ccc"]
        );
        assert_eq!(
            build(&only(SortField::Name, SortDirection::Ascending)),
            vec!["a", "bb", "ccc"]
        );
        assert_eq!(
            build(&only(SortField::Name, SortDirection::Descending)),
            vec!["ccc", "bb", "a"]
        );
        assert_eq!(build(&unsorted()), vec!["bb", "a", "ccc"]);
    }

    #[test]
    fn translated_keys_go_first_by_full_path() {
        let mut sort = only(SortField::Translation, SortDirection::Ascending);
        sort.set_translated(["group.zeta".to_string()].into_iter().collect());

        let tree = KeyTree::build(
            &keys(&["group.alpha", "group.zeta"]),
            &sort,
            &HashSet::new(),
        );

        assert_eq!(rows_of(&tree), vec!["group", "├── zeta", "└── alpha"]);
    }

    #[test]
    fn inverted_translation_puts_untranslated_first() {
        let mut sort = only(SortField::Translation, SortDirection::Descending);
        sort.set_translated(["group.zeta".to_string()].into_iter().collect());

        let tree = KeyTree::build(
            &keys(&["group.alpha", "group.zeta"]),
            &sort,
            &HashSet::new(),
        );

        assert_eq!(rows_of(&tree), vec!["group", "├── alpha", "└── zeta"]);
    }

    #[test]
    fn rules_can_be_toggled_inverted_and_reordered() {
        let mut sort = SortConfig::default();
        assert_eq!(
            sort.rules().iter().map(|r| r.field).collect::<Vec<_>>(),
            vec![SortField::Name]
        );

        sort.toggle(SortField::Translation);
        assert_eq!(
            sort.rules().iter().map(|r| r.field).collect::<Vec<_>>(),
            vec![SortField::Name, SortField::Translation]
        );
        assert!(sort.is_enabled(SortField::Translation));
        assert_eq!(sort.priority(SortField::Translation), Some(2));

        sort.invert(SortField::Name);
        assert_eq!(
            sort.direction(SortField::Name),
            Some(SortDirection::Descending)
        );

        // Moving a rule in the list changes its priority.
        assert!(sort.move_up(SortField::Translation));
        assert_eq!(
            sort.rules().iter().map(|r| r.field).collect::<Vec<_>>(),
            vec![SortField::Name, SortField::Translation]
        );
        assert!(sort.move_up(SortField::Translation));
        assert_eq!(
            sort.rules().iter().map(|r| r.field).collect::<Vec<_>>(),
            vec![SortField::Translation, SortField::Name]
        );
        assert_eq!(sort.priority(SortField::Translation), Some(1));
        assert!(sort.move_down(SortField::Translation));
        assert!(sort.move_down(SortField::Translation));
        assert!(!sort.move_down(SortField::Translation));
        assert!(!sort.move_up(SortField::Name));

        sort.toggle(SortField::Name);
        assert_eq!(sort.direction(SortField::Name), None);
        assert_eq!(sort.rules().len(), 1);

        // Inverting a disabled field enables it in the descending order.
        sort.invert(SortField::Length);
        assert_eq!(
            sort.direction(SortField::Length),
            Some(SortDirection::Descending)
        );
    }

    #[test]
    fn groups_are_all_prefixes_in_order() {
        assert_eq!(
            groups(&keys(&["a.b.c", "a.d", "x"])),
            vec!["a".to_string(), "a.b".to_string()]
        );
    }

    #[test]
    fn direction_flip_is_an_involution() {
        for direction in [SortDirection::Ascending, SortDirection::Descending] {
            assert_eq!(direction.flipped().flipped(), direction);
        }
    }

    #[test]
    fn flat_keys_stay_flat() {
        let tree = KeyTree::build(
            &keys(&["Hello world"]),
            &SortConfig::by_name(),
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
            &SortConfig::by_name(),
            &HashSet::new(),
        );
        let roots: Vec<&str> = tree
            .rows
            .iter()
            .filter(|row| row.prefix.is_empty())
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(roots, vec!["about", "settings"]);
    }
}
