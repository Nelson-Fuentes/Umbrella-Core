use super::ProjectView;

#[derive(Debug)]
pub struct ProjectPageView {
    pub items: Vec<ProjectView>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}
