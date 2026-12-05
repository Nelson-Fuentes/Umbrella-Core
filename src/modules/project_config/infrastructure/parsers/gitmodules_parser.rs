use super::super::datasources::git_cli_datasource::GitCliDatasource;
use crate::project_config::domain::{
    ProjectConfigError, ports::submodule_parser_port::SubmoduleParserPort,
    value_objects::recognized_submodule::RecognizedSubmodule,
};

pub struct GitmodulesParser;

impl SubmoduleParserPort for GitmodulesParser {
    fn parse(&self, contents: &str) -> Result<Vec<RecognizedSubmodule>, ProjectConfigError> {
        let entries = GitCliDatasource.config_entries(contents)?;
        let mut modules: Vec<RecognizedSubmodule> = Vec::new();

        for (key, value) in entries
            .split('\0')
            .filter_map(|entry| entry.split_once('\n'))
        {
            let Some((name, field @ ("path" | "url"))) = key
                .strip_prefix("submodule.")
                .and_then(|key| key.rsplit_once('.'))
            else {
                continue;
            };
            let module = match modules.iter().position(|module| module.name == name) {
                Some(index) => &mut modules[index],
                None => {
                    modules.push(RecognizedSubmodule {
                        name: name.into(),
                        path: String::new(),
                        url: None,
                    });
                    modules.last_mut().expect("just inserted")
                }
            };
            match field {
                "path" => module.path = value.into(),
                "url" => module.url = Some(value.into()),
                _ => unreachable!(),
            }
        }
        modules.retain(|module| !module.path.is_empty());
        Ok(modules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_declarations_from_the_supplied_root_file() {
        let root = r#"
[include]
    path = missing-nested.gitmodules
[submodule "core.v2"]
    path = libraries/core
    url = "../core.git" # comment
[submodule "docs"]
    path = "Docs Area"
[submodule "incomplete"]
    url = ../missing.git
"#;
        assert_eq!(
            GitmodulesParser.parse(root).unwrap(),
            vec![
                RecognizedSubmodule {
                    name: "core.v2".into(),
                    path: "libraries/core".into(),
                    url: Some("../core.git".into())
                },
                RecognizedSubmodule {
                    name: "docs".into(),
                    path: "Docs Area".into(),
                    url: None
                },
            ]
        );
        assert!(GitmodulesParser.parse("").unwrap().is_empty());
    }
}
