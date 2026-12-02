#[derive(Debug)]
pub struct ProjectView {
    pub node_id: String,
    pub title: String,
    pub owner: String,
    pub number: i32,
    pub visibility: String,
    pub html_url: String,
    pub status: String,
    pub availability: String,
    pub added_at: Option<String>,
    pub id: String,
    pub name: String,
    pub description: String,
    pub last_activity: String,
}
