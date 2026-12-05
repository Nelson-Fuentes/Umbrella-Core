use std::{
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

use crate::project_config::ProjectConfigError;

pub struct GitCliDatasource;

impl GitCliDatasource {
    fn command() -> Command {
        let mut command = Command::new("git");
        command.env("GIT_TERMINAL_PROMPT", "0");
        command
    }

    pub fn run(&self, path: &Path, arguments: &[&str]) -> Result<Output, ProjectConfigError> {
        Self::command()
            .current_dir(path)
            .args(arguments)
            .output()
            .map_err(|_| ProjectConfigError::LocalGit)
    }

    pub fn config_entries(&self, contents: &str) -> Result<String, ProjectConfigError> {
        // Use Git's config grammar, without following includes from untrusted repository data.
        let mut child = Self::command()
            .args(["config", "--no-includes", "--file", "-", "--null", "--list"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ProjectConfigError::LocalGit)?;
        let mut stdin = child.stdin.take().ok_or(ProjectConfigError::LocalGit)?;
        let output = std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(contents.as_bytes()));
            let output = child
                .wait_with_output()
                .map_err(|_| ProjectConfigError::LocalGit)?;
            if !output.status.success() {
                return Err(ProjectConfigError::InvalidConfiguration);
            }
            writer
                .join()
                .map_err(|_| ProjectConfigError::LocalGit)?
                .map_err(|_| ProjectConfigError::LocalGit)?;
            Ok(output.stdout)
        })?;
        String::from_utf8(output).map_err(|_| ProjectConfigError::InvalidConfiguration)
    }
}
