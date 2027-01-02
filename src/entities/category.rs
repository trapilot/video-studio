//! Categories: the sub-topics of a profile (a row of `categories`). The
//! Producer picks one per production so topics rotate instead of drifting.

use std::collections::HashMap;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Category {
    pub id: String,
    pub profile_id: String,
    pub enabled: bool,
    pub sort_order: i32,
    pub name: String,
    pub description: String,
    pub structure: String,
    pub example_topics: Vec<String>,
}

/// Next category for a new production: an enabled category never used before
/// (lowest `sort_order`, then `id`), else the one whose last use is oldest
/// (ties: lowest `sort_order`, then `id`). `None` when no category is enabled.
pub fn choose_next<'a>(categories: &'a [Category], last_used: &HashMap<String, i64>) -> Option<&'a Category> {
    categories
        .iter()
        .filter(|c| c.enabled)
        .min_by_key(|c| {
            // `None` (never used) sorts before any timestamp.
            (last_used.get(&c.id).copied(), c.sort_order, c.id.clone())
        })
}

#[cfg(test)]
pub(crate) fn category(id: &str, sort_order: i32) -> Category {
    Category {
        id: id.to_string(),
        profile_id: "kids_life_skills".to_string(),
        enabled: true,
        sort_order,
        name: format!("Name {}", id),
        description: format!("Description of {}.", id),
        structure: String::new(),
        example_topics: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(pairs: &[(&str, i64)]) -> HashMap<String, i64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn choose_next_prefers_unused_then_oldest() {
        let cats = [category("a", 1), category("b", 2), category("c", 3)];

        assert_eq!(choose_next(&cats, &used(&[("a", 10), ("b", 5)])).unwrap().id, "c");
        assert_eq!(choose_next(&cats, &used(&[("a", 10), ("b", 5), ("c", 7)])).unwrap().id, "b");
        // Equal times: the lower sort_order wins.
        assert_eq!(choose_next(&cats, &used(&[("a", 5), ("b", 5), ("c", 5)])).unwrap().id, "a");
        // Never used: lowest sort_order first, then id.
        assert_eq!(choose_next(&cats, &used(&[])).unwrap().id, "a");
        let tied = [category("y", 1), category("x", 1)];
        assert_eq!(choose_next(&tied, &used(&[])).unwrap().id, "x");

        assert!(choose_next(&[], &used(&[])).is_none());
        let mut off = category("a", 1);
        off.enabled = false;
        assert!(choose_next(&[off], &used(&[])).is_none());
        // A disabled category is skipped even if unused.
        let mut off = category("a", 1);
        off.enabled = false;
        let cats = [off, category("b", 2)];
        assert_eq!(choose_next(&cats, &used(&[("b", 1)])).unwrap().id, "b");
    }
}
