pub(crate) mod mappers;
mod project_group_view;
mod project_page_view;
mod project_view;

pub use project_group_view::ProjectGroupView;
pub use project_page_view::ProjectPageView;
pub use project_view::ProjectView;

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct WorkspaceErrorView {
    pub code: String,
    pub message: String,
}
