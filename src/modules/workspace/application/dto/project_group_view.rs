use super::ProjectView;

#[derive(Debug)]
pub struct ProjectGroupView {
    pub id: String,
    pub name: String,
    pub projects: Vec<ProjectView>,
}
