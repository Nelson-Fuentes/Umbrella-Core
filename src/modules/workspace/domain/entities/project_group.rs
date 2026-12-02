use super::project::Project;

#[derive(Clone)]
pub(crate) struct ProjectGroup {
    pub id: String,
    pub name: String,
    pub projects: Vec<Project>,
}
