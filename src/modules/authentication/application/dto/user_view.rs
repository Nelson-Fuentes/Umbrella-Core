#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserView {
    pub id: String,
    pub display_name: String,
    pub login: String,
    pub avatar_url: Option<String>,
    pub verified_email: Option<String>,
    pub provider_id: String,
}
