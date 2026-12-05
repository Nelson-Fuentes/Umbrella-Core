pub(crate) struct GithubConfig {
    pub(crate) client_id: String,
    pub(crate) oauth_base: String,
    pub(crate) api_base: String,
}

impl GithubConfig {
    pub(crate) const SCOPE: &str = "read:user user:email project read:org repo";

    pub(crate) fn new(client_id: String) -> Self {
        Self {
            client_id,
            oauth_base: "https://github.com".into(),
            api_base: "https://api.github.com".into(),
        }
    }
}

#[cfg(test)]
#[test]
fn requests_repository_scope() {
    assert!(
        GithubConfig::SCOPE
            .split_whitespace()
            .any(|scope| scope == "repo")
    );
}
