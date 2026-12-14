// Extract only once per document and normalize once for all subsequent queries.
pub(super) struct SearchText(String);

impl SearchText {
    pub(super) fn new(text: &str) -> Self {
        Self(text.to_lowercase())
    }

    pub(super) fn hits(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() { return vec![]; }
        self.0.split('\x0c').enumerate().filter_map(|(i,page)| {
            page.contains(&query).then_some(i+1)
        }).collect()
    }
}

#[test]
fn one_hit_per_page_across_repeated_queries() {
    let text = SearchText::new("Rust RUST\x0c甲乙\x0cRust again");
    assert_eq!(text.hits(" rUsT "), vec![1,3]);
    assert!(text.hits(" ").is_empty());
    assert_eq!(text.hits("乙"), vec![2]);
    assert_eq!(text.hits("AGAIN"), vec![3]);
}
