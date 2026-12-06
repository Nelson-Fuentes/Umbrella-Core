use std::{
    fs,
    io::{BufReader, Read},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};

use super::super::{
    adapters::local_git_adapter::github_coordinates,
    parsers::gitmodules_parser::GitmodulesParser,
};
use super::git_cli_datasource::GitCliDatasource;
use crate::project_config::{CloneCancellation, CloneDestination, ProjectConfigError};
use crate::project_config::domain::ports::submodule_parser_port::SubmoduleParserPort;

fn target(parent: &str, name: &str) -> Result<PathBuf, ProjectConfigError> {
    let invalid = ProjectConfigError::InvalidCloneDestination;
    if name.is_empty() || name.trim() != name || name.contains("..")
        || name.ends_with('.') || name.chars().any(|ch| {
            ch.is_control() || "/\\:*?\"<>|".contains(ch)
        })
    {
        return Err(invalid);
    }
    let parent = fs::canonicalize(parent).map_err(|_| invalid)?;
    if !parent.is_dir() {
        return Err(ProjectConfigError::InvalidCloneDestination);
    }
    Ok(parent.join(name))
}

pub fn inspect(
    parent: &str,
    folder: &str,
    owner: &str,
    repository: &str,
) -> Result<CloneDestination, ProjectConfigError> {
    let path = target(parent, folder)?;
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(CloneDestination::Available)
        }
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            if is_empty_directory(&path)? {
                return Ok(CloneDestination::Available);
            }
            let path_str = path.to_str().ok_or(ProjectConfigError::InvalidCloneDestination)?;
            let git_dir = path.join(".git");
            let config_file = git_dir.join("config");
            if fs::symlink_metadata(&git_dir).is_ok_and(|metadata| metadata.is_dir())
                && fs::symlink_metadata(&config_file).is_ok_and(|metadata| metadata.is_file())
            {
                let output = GitCliDatasource.run(
                    &path,
                    &["config", "--no-includes", "--file", ".git/config", "--get", "remote.origin.url"],
                )?;
                if output.status.success()
                    && let Ok(remote) = std::str::from_utf8(&output.stdout)
                    && let Some((remote_owner, remote_name)) = github_coordinates(remote.trim())
                    && remote_owner.eq_ignore_ascii_case(owner)
                    && remote_name.eq_ignore_ascii_case(repository)
                {
                    return Ok(CloneDestination::ExistingClone(path_str.to_owned()));
                }
            }
            Err(ProjectConfigError::CloneDestinationOccupied)
        }
        _ => Err(ProjectConfigError::CloneDestinationOccupied),
    }
}

fn is_empty_directory(path: &Path) -> Result<bool, ProjectConfigError> {
    let mut entries = fs::read_dir(path).map_err(|_| ProjectConfigError::CloneDestinationOccupied)?;
    Ok(entries.next().is_none())
}

fn ensure_available(path: &Path) -> Result<(), ProjectConfigError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink()
            && is_empty_directory(path)? => Ok(()),
        _ => Err(ProjectConfigError::CloneDestinationOccupied),
    }
}

pub fn clone_github(
    parent: &str,
    folder: &str,
    owner: &str,
    repository: &str,
    token: &str,
    submodules: bool,
    reuse_existing: bool,
    cancellation: &CloneCancellation,
) -> Result<String, ProjectConfigError> {
    let valid = |part: &str| {
        !matches!(part, "" | "." | "..") && part.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || b"._-".contains(&byte)
        })
    };
    if !valid(owner) || !valid(repository) {
        return Err(ProjectConfigError::InvalidRepository);
    }
    let path = target(parent, folder)?;
    let url = format!("https://github.com/{owner}/{repository}.git");
    let destination = path.to_str().ok_or(ProjectConfigError::InvalidCloneDestination)?;
    if reuse_existing {
        if !matches!(inspect(parent, folder, owner, repository)?, CloneDestination::ExistingClone(_)) {
            return Err(ProjectConfigError::InvalidRepository);
        }
        if submodules {
            update_submodules(&path, Some(token), false, cancellation)?;
        }
    } else {
        clone_into(&path, &url, Some(token), submodules, cancellation)?;
    }
    Ok(destination.to_owned())
}

fn clone_into(
    path: &Path,
    url: &str,
    token: Option<&str>,
    submodules: bool,
    cancellation: &CloneCancellation,
) -> Result<(), ProjectConfigError> {
    if cancellation.is_cancelled() {
        return Err(ProjectConfigError::CloneCancelled);
    }
    ensure_available(path)?;
    let staging = path.with_file_name(format!(".umbrella-clone-{}", uuid::Uuid::new_v4()));
    let mut directory = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directory.mode(0o700);
    }
    directory.create(&staging).map_err(|_| ProjectConfigError::InvalidCloneDestination)?;
    let result = (|| {
        let mut command = clone_command(token);
        command.args(["clone", "--no-recurse-submodules", "--progress", "--", url]).arg(&staging);
        run_git(command, cancellation, token)?;
        if submodules {
            update_submodules(&staging, token, true, cancellation)?;
        }
        if cancellation.is_cancelled() {
            return Err(ProjectConfigError::CloneCancelled);
        }
        ensure_available(path)?;
        #[cfg(windows)]
        if path.is_dir() {
            fs::remove_dir(path).map_err(|_| ProjectConfigError::CloneDestinationOccupied)?;
            if fs::rename(&staging, path).is_err() {
                let _ = fs::create_dir(path);
                return Err(ProjectConfigError::CloneDestinationOccupied);
            }
            return Ok(());
        }
        fs::rename(&staging, path).map_err(|_| ProjectConfigError::CloneDestinationOccupied)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

fn clone_command(token: Option<&str>) -> Command {
    let mut command = Command::new("git");
    command.env_clear();
    for key in ["PATH", "SystemRoot", "WINDIR", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("LC_ALL", "C")
        .args(["-c", if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" },
            "-c", "submodule.recurse=false", "-c", "credential.helper="])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(token) = token {
        command
            .env("GIT_ALLOW_PROTOCOL", "http:https")
            .env("GIT_CONFIG_COUNT", "4")
            .env("GIT_CONFIG_KEY_0", "http.https://github.com/.extraHeader")
            .env("GIT_CONFIG_VALUE_0", format!(
                "Authorization: Basic {}", STANDARD.encode(format!("x-access-token:{token}"))
            ))
            .env("GIT_CONFIG_KEY_1", "http.followRedirects")
            .env("GIT_CONFIG_VALUE_1", "false")
            .env("GIT_CONFIG_KEY_2", "url.https://github.com/.insteadOf")
            .env("GIT_CONFIG_VALUE_2", "git@github.com:")
            .env("GIT_CONFIG_KEY_3", "url.https://github.com/.insteadOf")
            .env("GIT_CONFIG_VALUE_3", "ssh://git@github.com/");
    } else {
        command.env("GIT_ALLOW_PROTOCOL", "file");
    }
    command
}

fn update_submodules(
    path: &Path,
    token: Option<&str>,
    staging: bool,
    cancellation: &CloneCancellation,
) -> Result<(), ProjectConfigError> {
    let manifest = path.join(".gitmodules");
    let result = (|| {
        let status = git_at(path, None)
            .args(["status", "--porcelain", "--untracked-files=all", "--", ".gitmodules"])
            .stdout(Stdio::piped()).output().map_err(|_| ProjectConfigError::LocalGit)?;
        if !status.status.success() || !status.stdout.is_empty() {
            return Err(ProjectConfigError::LocalGit);
        }
        let metadata = match fs::symlink_metadata(&manifest) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(ProjectConfigError::LocalGit),
        };
        if !metadata.is_file() {
            return Err(ProjectConfigError::InvalidConfiguration);
        }
        let contents = fs::read_to_string(manifest).map_err(|_| ProjectConfigError::LocalGit)?;
        GitmodulesParser.parse(&contents)
    })();
    let modules = match result {
        Ok(modules) => modules,
        Err(ProjectConfigError::CloneCancelled) => return Err(ProjectConfigError::CloneCancelled),
        Err(_) => return cancellation.wait_for_submodule_decision(
            "No se pudo leer .gitmodules o contiene cambios locales.".into(),
        ),
    };
    for module in modules {
        let result = (|| {
            let destination = safe_module_path(path, Path::new(&module.path))?;
            if destination.join(".git").exists() {
                return Ok(());
            }
            ensure_available(&destination)?;
            let mut command = git_at(path, token);
            command.args(["submodule", "update", "--init", "--checkout", "--progress", "--", &module.path]);
            if let Err(error) = run_git(command, cancellation, token) {
                if staging && destination.is_dir() {
                    fs::remove_dir_all(destination).map_err(|_| ProjectConfigError::LocalGit)?;
                }
                return Err(error);
            }
            if !destination.join(".git").exists() {
                return Err(ProjectConfigError::LocalGit);
            }
            Ok(())
        })();
        match result {
            Ok(()) => {}
            Err(ProjectConfigError::CloneCancelled) => return Err(ProjectConfigError::CloneCancelled),
            Err(error) => {
                let name = safe_module_name(&module.name, token);
                let reason = match error {
                    ProjectConfigError::CloneGitFailure(reason) => reason,
                    ProjectConfigError::CloneDestinationOccupied => "El destino contiene archivos locales o no es seguro.".to_string(),
                    _ => "Comprueba la declaración y el commit del submódulo.".to_string(),
                };
                cancellation.wait_for_submodule_decision(format!("No se pudo inicializar el submódulo «{name}». {reason}"))?;
            }
        }
    }
    Ok(())
}

fn safe_module_path(root: &Path, path: &Path) -> Result<PathBuf, ProjectConfigError> {
    let mut destination = root.to_owned();
    for component in path.components() {
        let Component::Normal(name) = component else {
            return Err(ProjectConfigError::CloneDestinationOccupied);
        };
        destination.push(name);
        if fs::symlink_metadata(&destination).is_ok_and(|metadata| !metadata.is_dir()) {
            return Err(ProjectConfigError::CloneDestinationOccupied);
        }
    }
    Ok(destination)
}

fn safe_module_name(name: &str, token: Option<&str>) -> String {
    if token.is_some_and(|value| !value.is_empty() && name.contains(value)) {
        return "nombre oculto".into();
    }
    let name: String = name.chars().take(120)
        .map(|ch| if ch.is_ascii_alphanumeric() || " ._-/".contains(ch) { ch } else { '?' })
        .collect();
    name
}

pub fn has_configuration(path: &Path) -> bool {
    fs::symlink_metadata(path.join(".umbrella")).is_ok_and(|metadata| metadata.is_dir())
        && fs::symlink_metadata(path.join(".umbrella/config.json"))
            .is_ok_and(|metadata| metadata.is_file())
}

pub fn sync_missing_configuration(
    path: &Path, owner: &str, repository: &str, token: &str,
) -> Result<(), ProjectConfigError> {
    sync_configuration(path, &format!("https://github.com/{owner}/{repository}.git"), Some(token))
}

fn sync_configuration(path: &Path, url: &str, token: Option<&str>) -> Result<(), ProjectConfigError> {
    let local_error = ProjectConfigError::LocalGit;
    let status = || git_at(path, None)
        .args(["status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none"])
        .stdout(Stdio::piped()).output()
        .is_ok_and(|output| output.status.success() && output.stdout.is_empty());
    if has_configuration(path) {
        return Ok(());
    }
    if !status() {
        return Err(local_error);
    }
    let reference = format!("refs/umbrella/setup/{}", uuid::Uuid::new_v4());
    let cancellation = CloneCancellation::default();
    let result = (|| {
        let mut fetch = git_at(path, token);
        fetch.args(["fetch", "--no-tags", "--no-recurse-submodules", "--no-write-fetch-head",
            "--", url, &format!("HEAD:{reference}")]);
        run_git(fetch, &cancellation, token)?;
        let config = git_at(path, None).args(["ls-tree", &reference, "--", ".umbrella/config.json"])
            .stdout(Stdio::piped()).output().map_err(|_| ProjectConfigError::LocalGit)?;
        if !config.status.success()
            || !(config.stdout.starts_with(b"100644 blob ") || config.stdout.starts_with(b"100755 blob "))
            || !status()
        {
            return Err(ProjectConfigError::LocalGit);
        }
        let mut merge = git_at(path, None);
        merge.args(["merge", "--ff-only", "--no-autostash", "--no-overwrite-ignore", &reference]);
        run_git(merge, &cancellation, token)?;
        has_configuration(path).then_some(()).ok_or(ProjectConfigError::LocalGit)
    })();
    let _ = git_at(path, None).args(["update-ref", "-d", &reference]).output();
    result
}

fn git_at(path: &Path, token: Option<&str>) -> Command {
    let mut command = clone_command(token);
    command.current_dir(path);
    command
}

fn run_git(
    mut command: Command,
    cancellation: &CloneCancellation,
    token: Option<&str>,
) -> Result<(), ProjectConfigError> {
    if cancellation.is_cancelled() {
        return Err(ProjectConfigError::CloneCancelled);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|_| {
        ProjectConfigError::CloneGitFailure("No se pudo iniciar Git en esta instalación.".into())
    })?;
    let stderr = child.stderr.take().map(|stderr| {
        let progress = cancellation.clone();
        let token = token.map(str::to_owned);
        // Git uses carriage returns for progress. Keep only bounded numeric data.
        std::thread::spawn(move || {
            let mut digits = 0;
            let mut line = Vec::new();
            let mut reason = None;
            let mut detail: Option<String> = None;
            for byte in BufReader::new(stderr).bytes().map_while(Result::ok) {
                if matches!(byte, b'\r' | b'\n') {
                    if line.len() < 4096 {
                        detail = error_detail(&line, token.as_deref()).or(detail);
                    }
                    reason = git_failure_reason(&line).or(reason);
                    line.clear();
                } else if line.len() < 4096 {
                    line.push(byte);
                }
                if byte.is_ascii_digit() {
                    digits = (digits * 10 + u16::from(byte - b'0')).min(101);
                } else {
                    if byte == b'%' && digits <= 100 {
                        progress.report_progress((digits * 9 / 10) as u8);
                    }
                    digits = 0;
                }
            }
            if line.len() < 4096 {
                detail = error_detail(&line, token.as_deref()).or(detail);
            }
            (git_failure_reason(&line).or(reason), detail)
        })
    });
    let result = wait_for_git(child, cancellation);
    if result == Err(ProjectConfigError::CloneFailed) {
        let (reason, detail) = stderr.and_then(|reader| reader.join().ok())
            .unwrap_or((None, None));
        let reason = reason.unwrap_or("Git no pudo completar la operación.");
        tracing::debug!(sanitized_stderr = reason, "Falló una operación local de Git");
        let message = match detail {
            Some(detail) => format!("{reason} Detalle de Git: {detail}"),
            None => reason.to_string(),
        };
        return Err(ProjectConfigError::CloneGitFailure(message));
    }
    result
}

/// Última línea de error de Git apta para mostrar: sin credenciales y acotada.
fn error_detail(line: &[u8], token: Option<&str>) -> Option<String> {
    let text = String::from_utf8_lossy(line);
    let lower = text.trim_start().to_ascii_lowercase();
    if !["fatal:", "error:", "remote:"]
        .iter().any(|prefix| lower.starts_with(prefix))
    {
        return None;
    }
    let mut clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
    let lower = clean.to_ascii_lowercase();
    if let Some(at) = ["authorization", "bearer ", "basic "]
        .iter().filter_map(|marker| lower.find(marker)).min()
    {
        clean.truncate(at);
    }
    // Quita credenciales incrustadas en URL (https://usuario:clave@host).
    let mut clean = clean.split_whitespace().map(|word| {
        if let Some(scheme) = word.find("://") {
            let start = scheme + 3;
            let authority = word[start..].split(['/', '?', '#']).next().unwrap_or_default();
            if let Some(at) = authority.rfind('@') {
                return format!("{}***{}", &word[..start], &word[start + at..]);
            }
        }
        word.to_owned()
    }).collect::<Vec<_>>().join(" ");
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        clean = clean
            .replace(&STANDARD.encode(format!("x-access-token:{token}")), "***")
            .replace(&STANDARD.encode(token), "***")
            .replace(token, "***");
    }
    let clean: String = clean.chars().take(220).collect();
    (!clean.is_empty()).then_some(clean)
}

fn git_failure_reason(line: &[u8]) -> Option<&'static str> {
    let line = String::from_utf8_lossy(line).to_ascii_lowercase();
    let contains = |terms: &[&str]| terms.iter().any(|term| line.contains(term));
    if contains(&["authentication failed", "could not read username", "repository not found",
        "access denied", "access to repository not granted", "permission denied (publickey)",
        "returned error: 401", "returned error: 403", "returned error: 404"]) {
        Some("Comprueba la autenticación y el permiso de lectura del repositorio.")
    } else if contains(&["could not resolve", "could not connect", "failed to connect",
        "couldn't connect", "timed out", "ssl", "tls", "connection reset", "early eof", "http/2",
        "returned error: 5"]) {
        Some("Comprueba la red y la conexión HTTPS con GitHub.")
    } else if contains(&["permission denied", "could not create", "already exists", "no space left",
        "read-only file system"]) {
        Some("Comprueba el espacio y los permisos de escritura de la carpeta de destino.")
    } else if contains(&["transport ", "protocol "]) {
        Some("Git bloqueó un protocolo de transporte no permitido.")
    } else if contains(&["not our ref", "did not contain", "reference is not a tree"]) {
        Some("El remoto no entregó el commit solicitado.")
    } else {
        None
    }
}

fn wait_for_git(
    mut child: Child,
    cancellation: &CloneCancellation,
) -> Result<(), ProjectConfigError> {
    loop {
        if cancellation.is_cancelled() {
            #[cfg(unix)]
            let _ = Command::new("/bin/kill")
                .args(["-KILL", "--", &format!("-{}", child.id())])
                .output();
            #[cfg(windows)]
            let _ = Command::new("taskkill")
                .args(["/F", "/T", "/PID", &child.id().to_string()])
                .output();
            let _ = child.kill();
            let _ = child.wait();
            return Err(ProjectConfigError::CloneCancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) | Err(_) => return Err(ProjectConfigError::CloneFailed),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_error_detail_filters_and_redacts_credentials() {
        let detail = |line: &str| error_detail(line.as_bytes(), Some("sample-token"));
        assert_eq!(detail("Authorization: Bearer x"), None);
        assert_eq!(detail("fatal: Authorization: Bearer x").as_deref(), Some("fatal:"));
        assert_eq!(detail("remote: Bearer x").as_deref(), Some("remote:"));
        assert_eq!(detail("sample-token"), None);
        for secret in [
            "sample-token".to_owned(),
            STANDARD.encode("sample-token"),
            STANDARD.encode("x-access-token:sample-token"),
        ] {
            assert_eq!(detail(&format!("error: {secret}")).as_deref(), Some("error: ***"));
        }
        assert_eq!(
            detail("fatal: https://user:tok@host/repo@v1").as_deref(),
            Some("fatal: https://***@host/repo@v1"),
        );
        assert_eq!(
            detail("fatal: https://host/repo@v1").as_deref(),
            Some("fatal: https://host/repo@v1"),
        );
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("umbrella-clone-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn git(path: &Path, args: &[&str]) {
        assert!(GitCliDatasource.run(path, args).unwrap().status.success());
    }

    fn commit(path: &Path) {
        git(path, &["add", "--all"]);
        git(path, &["-c", "user.email=test@example.com", "-c", "user.name=Test",
            "-c", "commit.gpgsign=false", "commit", "-m", "Test commit"]);
    }

    fn repository(path: &Path) {
        fs::create_dir(path).unwrap();
        git(path, &["init"]);
        fs::write(path.join("readme"), "original").unwrap();
        commit(path);
    }

    fn add_submodule(path: &Path, module: &Path, name: &str) {
        git(path, &["-c", "protocol.file.allow=always", "submodule", "add",
            module.to_str().unwrap(), name]);
        commit(path);
    }

    #[test]
    fn clone_preserves_the_origin_and_refuses_an_occupied_destination() {
        let scratch = Scratch::new();
        let source = scratch.0.join("source");
        fs::create_dir(&source).unwrap();
        git(&source, &["init"]);
        fs::write(source.join("readme"), "keep").unwrap();
        git(&source, &["add", "readme"]);
        git(&source, &["-c", "user.email=test@example.com", "-c", "user.name=Test",
            "-c", "commit.gpgsign=false", "commit", "-m", "Initial commit"]);
        let destination = scratch.0.join("destination");
        let cancel = CloneCancellation::default();
        clone_into(&destination, source.to_str().unwrap(), None, false, &cancel).unwrap();
        assert_eq!(fs::read_to_string(destination.join("readme")).unwrap(), "keep");
        assert_eq!(
            clone_into(&destination, source.to_str().unwrap(), None, false, &cancel),
            Err(ProjectConfigError::CloneDestinationOccupied)
        );
        assert_eq!(fs::read_to_string(destination.join("readme")).unwrap(), "keep");

        git(&destination, &["remote", "set-url", "origin", "https://github.com/example/specs.git"]);
        assert!(matches!(
            inspect(scratch.0.to_str().unwrap(), "destination", "example", "specs"),
            Ok(CloneDestination::ExistingClone(_))
        ));
        assert!(matches!(
            inspect(scratch.0.to_str().unwrap(), "destination", "example", "other"),
            Err(ProjectConfigError::CloneDestinationOccupied)
        ));
    }

    #[test]
    fn cancellation_and_git_failure_leave_no_destination_or_staging_files() {
        let scratch = Scratch::new();
        let path = scratch.0.join("destination");
        let missing = scratch.0.join("missing");
        let cancellation = CloneCancellation::default();
        assert!(matches!(
            clone_into(&path, missing.to_str().unwrap(), None, false, &cancellation),
            Err(ProjectConfigError::CloneGitFailure(message))
                if message.starts_with("Git no pudo completar la operación.")
                    && message.contains("Detalle de Git:")
        ));
        cancellation.cancel();
        assert_eq!(
            clone_into(&path, missing.to_str().unwrap(), None, false, &cancellation),
            Err(ProjectConfigError::CloneCancelled),
        );
        assert!(fs::read_dir(&scratch.0).unwrap().next().is_none());
    }

    #[test]
    fn destination_rejects_traversal_and_separators() {
        let scratch = Scratch::new();
        for name in ["", ".", "..", "a..b", "a/b", "a\\b", "C:", "trailing."] {
            assert_eq!(
                target(scratch.0.to_str().unwrap(), name),
                Err(ProjectConfigError::InvalidCloneDestination),
            );
        }
    }

    #[test]
    fn clone_authorization_is_scoped_to_github_https() {
        for (remote, authorized) in [
            ("https://github.com/example/private.git", true),
            ("https://github.com.evil.example/private.git", false),
            ("https://git.example/private.git", false),
            ("https://github.com:8443/example/private.git", false),
            ("http://github.com/example/private.git", false),
        ] {
            let output = clone_command(Some("test-value"))
                .args(["config", "--get-urlmatch", "http.extraHeader", remote])
                .stdout(Stdio::piped())
                .output()
                .unwrap();
            assert_eq!(output.status.success(), authorized);
            assert_eq!(output.stdout.starts_with(b"Authorization: Basic "), authorized);
        }
    }

    #[test]
    fn recursive_clone_propagates_both_instead_of_entries_to_subprocesses() {
        let scratch = Scratch::new();
        let source = scratch.0.join("source");
        let module = scratch.0.join("module");
        repository(&source);
        repository(&module);
        for (name, url) in [
            ("scp", "git@github.com:module"),
            ("ssh", "ssh://git@github.com/module"),
        ] {
            add_submodule(&source, &module, name);
            git(&source, &["config", "--file", ".gitmodules", &format!("submodule.{name}.url"), url]);
            commit(&source);
        }
        let destination = scratch.0.join("copy");
        let mut command = clone_command(Some("fake-token"));
        // Substitute a local remote for the HTTPS endpoint. Keep both rewrite
        // entries and the same isolated environment used by the old clone.
        let rewrite_key = format!("url.{}/.insteadOf", scratch.0.display());
        command.env("GIT_CONFIG_KEY_2", &rewrite_key)
            .env("GIT_CONFIG_KEY_3", &rewrite_key)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .args(["clone", "--recurse-submodules", "--"])
            .arg(&source).arg(&destination);
        run_git(command, &CloneCancellation::default(), Some("fake-token")).unwrap();
        assert!(destination.join("scp/readme").is_file());
        assert!(destination.join("ssh/readme").is_file());
    }

    #[test]
    fn failing_submodule_waits_for_skip_or_cancel_and_keeps_the_parent_on_skip() {
        let scratch = Scratch::new();
        let source = scratch.0.join("source");
        let missing = scratch.0.join("missing");
        let available = scratch.0.join("available");
        for path in [&source, &missing, &available] {
            repository(path);
        }
        add_submodule(&source, &missing, "first");
        add_submodule(&source, &available, "second");
        fs::remove_dir_all(&missing).unwrap();

        let mut recursive = clone_command(None);
        recursive.args(["clone", "--recurse-submodules", "--"])
            .arg(&source).arg(scratch.0.join("old-clone"));
        assert!(run_git(recursive, &CloneCancellation::default(), None).is_err());

        for cancel in [false, true] {
            let destination = scratch.0.join(if cancel { "cancel" } else { "keep" });
            fs::create_dir(&destination).unwrap();
            let job = CloneCancellation::default();
            let result = std::thread::scope(|scope| {
                let worker = scope.spawn(|| clone_into(
                    &destination, source.to_str().unwrap(), None, true, &job,
                ));
                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                while job.submodule_failure().is_none() && !worker.is_finished()
                    && std::time::Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let failure = job.submodule_failure();
                if cancel || failure.is_none() {
                    job.cancel();
                } else {
                    job.skip_submodule();
                }
                assert!(failure.is_some_and(|message| message.contains("«first»")));
                worker.join().unwrap()
            });
            if cancel {
                assert_eq!(result, Err(ProjectConfigError::CloneCancelled));
                assert!(fs::read_dir(&destination).unwrap().next().is_none());
            } else {
                result.unwrap();
                assert!(destination.join("readme").is_file());
                assert!(destination.join("second/readme").is_file());
                assert!(!destination.join("first/readme").exists());
            }
        }
        assert!(fs::read_dir(&scratch.0).unwrap().all(|entry| {
            !entry.unwrap().file_name().to_string_lossy().starts_with(".umbrella-clone-")
        }));
    }

    #[test]
    fn reused_clone_initializes_missing_modules_and_preserves_local_changes() {
        let scratch = Scratch::new();
        let source = scratch.0.join("source");
        let module = scratch.0.join("module");
        let destination = scratch.0.join("existing");
        repository(&source);
        repository(&module);
        add_submodule(&source, &module, "module path");
        let job = CloneCancellation::default();
        clone_into(&destination, source.to_str().unwrap(), None, false, &job).unwrap();
        fs::write(destination.join("readme"), "local root change").unwrap();
        update_submodules(&destination, None, false, &job).unwrap();
        let module_file = destination.join("module path/readme");
        assert_eq!(fs::read_to_string(&module_file).unwrap(), "original");
        fs::write(&module_file, "local module change").unwrap();
        update_submodules(&destination, None, false, &job).unwrap();
        assert_eq!(fs::read_to_string(&module_file).unwrap(), "local module change");
        assert_eq!(fs::read_to_string(destination.join("readme")).unwrap(), "local root change");
    }

    #[test]
    fn sync_uses_fast_forward_and_preserves_dirty_or_diverged_clones() {
        let scratch = Scratch::new();
        let source = scratch.0.join("source");
        repository(&source);
        let url = source.to_str().unwrap();
        let clean = scratch.0.join("clean");
        let dirty = scratch.0.join("dirty");
        let diverged = scratch.0.join("diverged");
        for path in [&clean, &dirty, &diverged] {
            clone_into(path, url, None, false, &CloneCancellation::default()).unwrap();
            assert!(!has_configuration(path));
        }
        fs::write(dirty.join("readme"), "uncommitted").unwrap();
        fs::write(diverged.join("readme"), "local commit").unwrap();
        commit(&diverged);
        fs::create_dir(source.join(".umbrella")).unwrap();
        fs::write(source.join(".umbrella/config.json"), "{}").unwrap();
        commit(&source);

        sync_configuration(&clean, url, None).unwrap();
        assert!(has_configuration(&clean));
        for (path, expected) in [(&dirty, "uncommitted"), (&diverged, "local commit")] {
            assert!(sync_configuration(path, url, None).is_err());
            assert!(!has_configuration(path));
            assert_eq!(fs::read_to_string(path.join("readme")).unwrap(), expected);
        }
    }

    #[test]
    fn reports_only_fixed_diagnostics_from_git_stderr() {
        let secret = "github_pat_test-secret";
        for (line, expected) in [
            ("The requested URL returned error: 403", "autenticación"),
            ("Could not resolve host: github.com", "red"),
            ("could not create directory: Permission denied", "carpeta"),
        ] {
            let raw = format!("{line}: Authorization: Basic {secret}");
            let message = git_failure_reason(raw.as_bytes()).unwrap();
            assert!(message.contains(expected));
            assert!(!message.contains(secret) && !message.contains("Authorization"));
        }
        assert_eq!(safe_module_name(secret, Some(secret)), "nombre oculto");
    }

    #[test]
    fn clone_can_include_or_skip_declared_submodules() {
        let scratch = Scratch::new();
        let module = scratch.0.join("module");
        let source = scratch.0.join("source");
        for repository in [&module, &source] {
            fs::create_dir(repository).unwrap();
            git(repository, &["init"]);
            fs::write(repository.join("readme"), "loaded").unwrap();
            git(repository, &["add", "readme"]);
            git(repository, &["-c", "user.email=test@example.com", "-c", "user.name=Test",
                "-c", "commit.gpgsign=false", "commit", "-m", "Initial commit"]);
        }
        git(&source, &["-c", "protocol.file.allow=always", "submodule", "add",
            module.to_str().unwrap(), "nested"]);
        git(&source, &["-c", "user.email=test@example.com", "-c", "user.name=Test",
            "-c", "commit.gpgsign=false", "commit", "-m", "Declare submodule"]);
        for (name, recursive) in [("plain", false), ("recursive", true)] {
            let target = scratch.0.join(name);
            clone_into(
                &target, source.to_str().unwrap(), None, recursive, &CloneCancellation::default(),
            ).unwrap();
            assert_eq!(target.join("nested/readme").exists(), recursive);
        }
    }

    #[cfg(unix)]
    #[test]
    fn cancellation_stops_a_running_git_process() {
        use std::os::unix::process::CommandExt;
        let mut child = Command::new("git")
            .args(["hash-object", "--stdin"])
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let _open_pipe = child.stdin.take().unwrap();
        assert!(child.try_wait().unwrap().is_none());
        let cancellation = CloneCancellation::default();
        cancellation.cancel();
        assert_eq!(wait_for_git(child, &cancellation), Err(ProjectConfigError::CloneCancelled));
    }

    #[cfg(unix)]
    #[test]
    fn destination_rejects_symlinks() {
        let scratch = Scratch::new();
        let link = scratch.0.join("link");
        std::os::unix::fs::symlink(&scratch.0, &link).unwrap();
        assert_eq!(ensure_available(&link), Err(ProjectConfigError::CloneDestinationOccupied));
    }
}
