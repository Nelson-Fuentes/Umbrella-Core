use std::path::Path;

use async_trait::async_trait;
use url::Url;

use super::super::datasources::{clone_git_datasource, git_cli_datasource::GitCliDatasource};
use crate::project_config::domain::{
    ProjectConfigError,
    ports::local_git_port::{CloneCancellation, CloneDestination, LocalGitPort, LocalRepository},
    value_objects::repository_ref::RepositoryRef,
};

pub struct LocalGitAdapter(pub GitCliDatasource);

pub(in super::super) fn github_coordinates(remote: &str) -> Option<(String, String)> {
    let path = if let Some(path) = remote.strip_prefix("git@github.com:") {
        path.to_owned()
    } else {
        let url = Url::parse(remote).ok()?;
        if url.host_str() != Some("github.com")
            || !matches!(url.scheme(), "https" | "http" | "ssh" | "git")
        {
            return None;
        }
        url.path().trim_start_matches('/').to_owned()
    };
    let (owner, name) = path.trim_end_matches('/').split_once('/')?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    let valid = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (valid(owner) && valid(name)).then(|| (owner.into(), name.into()))
}

impl LocalGitAdapter {
    fn root(&self, path: &Path) -> Result<Option<String>, ProjectConfigError> {
        if !path.is_dir() {
            return Ok(None);
        }
        let inside = self.0.run(path, &["rev-parse", "--is-inside-work-tree"])?;
        if !inside.status.success() || inside.stdout.trim_ascii() != b"true" {
            return Ok(None);
        }
        let root = self.0.run(path, &["rev-parse", "--show-toplevel"])?;
        if !root.status.success() {
            return Err(ProjectConfigError::LocalGit);
        }
        let root = String::from_utf8(root.stdout).map_err(|_| ProjectConfigError::LocalGit)?;
        Ok(Some(root.trim_end_matches(['\r', '\n']).to_owned()))
    }
}

#[async_trait]
impl LocalGitPort for LocalGitAdapter {
    async fn current_branch(&self, path: &Path) -> Option<String> {
        let path = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            // Explicit metadata path also handles gitfiles and prevents discovery in a parent.
            let output = GitCliDatasource
                .run(
                    &path,
                    &["--git-dir=.git", "symbolic-ref", "--quiet", "HEAD"],
                )
                .ok()?;
            if !output.status.success() {
                return None;
            }
            let branch = std::str::from_utf8(&output.stdout)
                .ok()?
                .trim_end_matches(['\r', '\n'])
                .strip_prefix("refs/heads/")?;
            (!branch.is_empty() && !branch.contains(['\r', '\n'])).then(|| branch.to_owned())
        })
        .await
        .ok()
        .flatten()
    }

    async fn inspect_clone_destination(
        &self,
        parent: String,
        folder: String,
        owner: String,
        repository: String,
    ) -> Result<CloneDestination, ProjectConfigError> {
        tokio::task::spawn_blocking(move || {
            clone_git_datasource::inspect(&parent, &folder, &owner, &repository)
        })
        .await
        .map_err(|_| ProjectConfigError::LocalGit)?
    }

    async fn clone_repository(
        &self,
        parent: String,
        folder: String,
        repository: RepositoryRef,
        token: String,
        submodules: bool,
        reuse_existing: bool,
        cancellation: CloneCancellation,
    ) -> Result<String, ProjectConfigError> {
        tokio::task::spawn_blocking(move || {
            clone_git_datasource::clone_github(
                &parent,
                &folder,
                &repository.owner,
                &repository.name,
                &token,
                submodules,
                reuse_existing,
                &cancellation,
            )
        })
        .await
        .map_err(|_| ProjectConfigError::CloneFailed)?
    }

    fn has_local_configuration(&self, path: &str) -> bool {
        self.root(Path::new(path))
            .ok()
            .flatten()
            .is_some_and(|root| clone_git_datasource::has_configuration(Path::new(&root)))
    }

    async fn sync_missing_configuration(
        &self,
        path: String,
        repository: RepositoryRef,
        token: String,
    ) -> Result<(), ProjectConfigError> {
        tokio::task::spawn_blocking(move || {
            let root = LocalGitAdapter(GitCliDatasource)
                .root(Path::new(&path))?
                .ok_or(ProjectConfigError::LocalGit)?;
            clone_git_datasource::sync_missing_configuration(
                Path::new(&root),
                &repository.owner,
                &repository.name,
                &token,
            )
        })
        .await
        .map_err(|_| ProjectConfigError::LocalGit)?
    }

    fn inspect(&self, path: &str) -> Result<LocalRepository, ProjectConfigError> {
        let root = self.root(Path::new(path))?;
        let mut inspection = LocalRepository {
            is_git_repo: root.is_some(),
            has_remote: false,
            remote_owner: None,
            remote_name: None,
            suggested_name: Path::new(root.as_deref().unwrap_or(path))
                .file_name()
                .and_then(|part| part.to_str())
                .unwrap_or_default()
                .to_owned(),
        };
        if let Some(root) = root {
            let origin = self
                .0
                .run(Path::new(&root), &["remote", "get-url", "origin"])?;
            inspection.has_remote = origin.status.success();
            if inspection.has_remote {
                let origin =
                    String::from_utf8(origin.stdout).map_err(|_| ProjectConfigError::LocalGit)?;
                if let Some((owner, name)) = github_coordinates(origin.trim()) {
                    inspection.remote_owner = Some(owner);
                    inspection.remote_name = Some(name);
                }
            }
        }
        Ok(inspection)
    }

    fn read_gitmodules(&self, path: &str) -> Result<Option<String>, ProjectConfigError> {
        let root = self
            .root(Path::new(path))?
            .ok_or(ProjectConfigError::LocalGit)?;
        let manifest = Path::new(&root).join(".gitmodules");
        match std::fs::symlink_metadata(&manifest) {
            Ok(metadata) if metadata.is_file() => std::fs::read_to_string(manifest)
                .map(Some)
                .map_err(|_| ProjectConfigError::LocalGit),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            _ => Err(ProjectConfigError::LocalGit),
        }
    }

    fn ensure_commit_exists(&self, path: &str) -> Result<(), ProjectConfigError> {
        let head = self
            .0
            .run(Path::new(path), &["rev-parse", "--verify", "HEAD^{commit}"])?;
        if !head.status.success() {
            return Err(ProjectConfigError::ErrorPublicacion);
        }
        Ok(())
    }

    fn publish(&self, path: &str, repository: &RepositoryRef) -> Result<(), ProjectConfigError> {
        let inspection = self.inspect(path)?;
        let path = Path::new(path);
        if inspection.has_remote {
            let origin_matches = inspection
                .remote_owner
                .is_some_and(|owner| owner.eq_ignore_ascii_case(&repository.owner))
                && inspection
                    .remote_name
                    .is_some_and(|name| name.eq_ignore_ascii_case(&repository.name));
            if !origin_matches {
                return Err(ProjectConfigError::ErrorPublicacion);
            }
        } else {
            let remote_url = format!(
                "https://github.com/{}/{}.git",
                repository.owner, repository.name
            );
            let added = self
                .0
                .run(path, &["remote", "add", "origin", &remote_url])?;
            if !added.status.success() {
                return Err(ProjectConfigError::ErrorPublicacion);
            }
        }
        let pushed = self.0.run(path, &["push", "-u", "origin", "HEAD"])?;
        if !pushed.status.success() {
            return Err(ProjectConfigError::ErrorPublicacion);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_symbolic_head_and_reports_detached_or_missing_metadata() {
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let git = path.join("metadata");
        std::fs::create_dir_all(git.join("objects")).unwrap();
        std::fs::create_dir_all(git.join("refs/heads")).unwrap();
        let adapter = LocalGitAdapter(GitCliDatasource);
        assert_eq!(adapter.current_branch(&path).await, None);
        std::fs::write(path.join(".git"), "gitdir: metadata\n").unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/feature/chat\n").unwrap();
        assert_eq!(
            adapter.current_branch(&path).await.as_deref(),
            Some("feature/chat")
        );
        std::fs::write(
            git.join("HEAD"),
            "1111111111111111111111111111111111111111\n",
        )
        .unwrap();
        assert_eq!(adapter.current_branch(&path).await, None);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn recognizes_only_github_repository_origins() {
        for origin in [
            "git@github.com:Owner/Repo.git",
            "ssh://git@github.com/Owner/Repo.git",
            "https://github.com/Owner/Repo",
        ] {
            assert_eq!(
                github_coordinates(origin),
                Some(("Owner".into(), "Repo".into()))
            );
        }
        assert_eq!(
            github_coordinates("https://github.com.example/Owner/Repo"),
            None
        );
        assert_eq!(
            github_coordinates("https://github.com/Owner/Repo/other"),
            None
        );
    }
}
