pub(crate) mod application;
pub(crate) mod domain;
pub(crate) mod infrastructure;

pub use application::{
    dto::{ProjectGroupView, ProjectView, WorkspaceErrorView},
    ports::project_query_port::ProjectQueryPort,
};
