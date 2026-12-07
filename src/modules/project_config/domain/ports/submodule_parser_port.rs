use super::super::{ProjectConfigError, value_objects::recognized_submodule::RecognizedSubmodule};

pub trait SubmoduleParserPort: Send + Sync {
    fn parse(&self, contents: &str) -> Result<Vec<RecognizedSubmodule>, ProjectConfigError>;
}
