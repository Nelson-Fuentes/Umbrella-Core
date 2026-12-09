use std::{
    borrow::Cow,
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use crate::knowledge_vault::domain::ports::{FeedRepository, GitPort, RegisteredSubmodule, SubmoduleRemoval};

#[derive(Default)]
pub(crate) struct Git<'a>(pub(crate) Option<&'a str>);

impl SubmoduleRemoval for Git<'_> {
    fn detach(
        &self,
        root: &Path,
        path: &Path,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        if path.as_os_str().is_empty()
            || !path.components().all(|part| {
                matches!(part, Component::Normal(name) if !name.to_string_lossy().eq_ignore_ascii_case(".git"))
            })
            || !checked(root, &["rev-parse", "--show-prefix"])?
                .stdout
                .trim_ascii()
                .is_empty()
        {
            return Err("La ruta del submódulo del Vault no es válida.".into());
        }
        let path = path.to_str().ok_or("Ruta del Vault no válida.")?;
        #[cfg(windows)]
        let git_pathname = path.replace('\\', "/");
        #[cfg(windows)]
        let path = git_pathname.as_str();
        let index = Snapshot::read(git_path(root, "index")?)?;
        let modules = Snapshot::read(root.join(".gitmodules"))?;
        checked(root, &["ls-files", "--error-unmatch", "--", ".gitmodules"])?;
        let status = checked(root, &["diff", "--name-only", "--", ".gitmodules"])?;
        if !status.stdout.is_empty() {
            return Err("Prepara los cambios pendientes de .gitmodules antes de quitar el Vault.".into());
        }
        let entries = checked(
            root,
            &["--literal-pathspecs", "ls-files", "--stage", "-z", "--", path],
        )?;
        let entries = String::from_utf8(entries.stdout).map_err(|error| error.to_string())?;
        let entry_matches = entries
            .strip_suffix('\0')
            .and_then(|entry| entry.split_once('\t'))
            .is_some_and(|(metadata, name)| {
                metadata.starts_with("160000 ") && metadata.ends_with(" 0") && name == path
            });
        if !entry_matches {
            return Err("El índice de Git no contiene un submódulo del Vault sin conflictos.".into());
        }
        let paths = checked(
            root,
            &[
                "config", "--no-includes", "-z", "-f", ".gitmodules",
                "--get-regexp", r"^submodule\..*\.path$",
            ],
        )?;
        let paths = String::from_utf8(paths.stdout).map_err(|error| error.to_string())?;
        let mut sections = paths.split_terminator('\0').filter_map(|item| {
            let (key, value) = item.split_once('\n')?;
            key.strip_suffix(".path").filter(|_| value == path)
        });
        let section = sections
            .next()
            .filter(|_| sections.next().is_none())
            .ok_or("No se encontró un registro único del Vault en .gitmodules.")?;

        let result = (|| {
            checked(root, &["config", "-f", ".gitmodules", "--remove-section", section])?;
            checked(root, &["add", "--", ".gitmodules"])?;
            // Remove only the gitlink. The checkout and its Git directory stay in place.
            checked(root, &["update-index", "--force-remove", "--", path])?;
            persist()
        })();
        if let Err(error) = result {
            let failures: Vec<_> = [index.restore(), modules.restore()]
                .into_iter()
                .filter_map(Result::err)
                .map(|error| error.to_string())
                .collect();
            return if failures.is_empty() {
                Err(error)
            } else {
                Err(format!("{error} Falló la restauración de Git: {}", failures.join(", ")))
            };
        }
        Ok(())
    }
}

impl FeedRepository for Git<'_> {
    fn sources(&self, root: &Path) -> Result<Vec<PathBuf>, String> {
        let output = checked(root, &["ls-files", "--cached", "-z"])?;
        Ok(output
            .stdout
            .split(|byte| *byte == 0)
            .filter_map(|path| std::str::from_utf8(path).ok())
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .filter(|path| {
                fs::symlink_metadata(root.join(path)).is_ok_and(|metadata| metadata.is_file())
            })
            .collect())
    }

    fn pending(&self, root: &Path, scope: &Path) -> Result<bool, String> {
        let scope = scope.to_str().ok_or("Ruta del Vault no válida.")?;
        Ok(!checked(
            root,
            &[
                "--literal-pathspecs",
                "status",
                "--porcelain",
                "--ignore-submodules=dirty",
                "--",
                scope,
            ],
        )?
        .stdout
        .is_empty())
    }

    fn diverged(&self, root: &Path) -> Result<bool, String> {
        if !run(root, ["rev-parse", "--verify", "@{upstream}"])?
            .status
            .success()
        {
            return Ok(false);
        }
        let output = checked(root, &["rev-list", "HEAD..@{upstream}", "--max-count=1"])?;
        Ok(!output.stdout.is_empty())
    }

    fn remote_advanced(&self, root: &Path) -> Result<bool, String> {
        let branch = run(root, ["symbolic-ref", "--quiet", "HEAD"])?;
        if !branch.status.success() {
            return Ok(false);
        }
        let branch = String::from_utf8_lossy(&branch.stdout);
        let Some((remote, reference)) = upstream(root, branch.trim())? else {
            return Ok(false);
        };
        let mut command = Command::new("git");
        command
            .current_dir(root)
            .args([
                "-c",
                "protocol.ext.allow=never",
                "ls-remote",
                "--exit-code",
                "--",
                &remote,
                &reference,
            ])
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let start = std::time::Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if start.elapsed() < Duration::from_secs(4) => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                _ => {
                    stop_preview(&mut child);
                    return Err("Tiempo agotado al consultar el remoto del Vault.".into());
                }
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err("No se pudo consultar la rama remota del Vault.".into());
        }
        let head = String::from_utf8_lossy(&output.stdout);
        let head = head
            .split_whitespace()
            .next()
            .ok_or("El remoto no devolvió el commit del Vault.")?;
        if !head.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("La rama remota devolvió un commit no válido.".into());
        }
        Ok(!run(root, ["merge-base", "--is-ancestor", head, "HEAD"])?
            .status
            .success())
    }

    fn check_write(&self, vault: &Path) -> Result<(), String> {
        let path = vault.join(format!(".umbrella-write-{}", uuid::Uuid::new_v4()));
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| format!("no_write_permission: {error}"))?;
        drop(file);
        fs::remove_file(path).map_err(|error| format!("no_write_permission: {error}"))
    }

    fn check_publish_branch(&self, root: &Path) -> Result<(), String> {
        publish_branch(root).map(|_| ())
    }

    fn publish(&self, root: &Path, paths: &[PathBuf], message: &str) -> Result<(), String> {
        let prefix = checked(root, &["rev-parse", "--show-prefix"])?;
        if !prefix.stdout.trim_ascii().is_empty() {
            return Err("El Vault no es la raíz de su repositorio Git.".into());
        }
        let branch = publish_branch(root)?;
        let branch = String::from_utf8_lossy(&branch.stdout);
        let branch = branch.trim();
        let (remote, reference) =
            upstream(root, branch)?.unwrap_or_else(|| ("origin".into(), branch.to_owned()));
        if self.diverged(root)? {
            return Err("La rama remota conocida contiene cambios pendientes. Revisa el repositorio antes de guardar.".into());
        }
        let mut changed = Vec::new();
        for path in paths {
            if self.pending(root, path)? {
                changed.push(path.to_str().ok_or("Ruta del Vault no válida.")?);
            }
        }
        if !changed.is_empty() {
            let mut add = vec!["--literal-pathspecs", "add", "-A", "--"];
            add.extend(&changed);
            checked(root, &add)?;
            let mut commit = vec![
                "--literal-pathspecs",
                "commit",
                "--only",
                "-m",
                message,
                "--",
            ];
            commit.extend(&changed);
            checked(root, &commit)?;
        }
        run_network(
            root,
            self.0,
            [
                "-c",
                "protocol.ext.allow=never",
                "push",
                "--",
                &remote,
                &format!("HEAD:{reference}"),
            ],
        )
        .and_then(check_output)
        .map_err(|error| {
            format!("Falló el push. Si se creó el commit, sigue guardado localmente. {error}")
        })?;
        Ok(())
    }
}

fn publish_branch(root: &Path) -> Result<Output, String> {
    let output = run(root, ["symbolic-ref", "--quiet", "HEAD"])?;
    if output.status.code() == Some(1) {
        return Err(format!(
            "El repositorio {} está en HEAD separado. Cambia a una rama antes de guardar.",
            root.display()
        ));
    }
    check_output(output)
}

fn upstream(root: &Path, branch: &str) -> Result<Option<(String, String)>, String> {
    let tracking = checked(
        root,
        &[
            "for-each-ref",
            "--format=%(upstream:remotename)%00%(upstream:remoteref)",
            branch,
        ],
    )?;
    let tracking = String::from_utf8_lossy(&tracking.stdout);
    Ok(tracking
        .trim_end()
        .split_once('\0')
        .filter(|(remote, reference)| !remote.is_empty() && !reference.is_empty())
        .map(|(remote, reference)| (remote.to_owned(), reference.to_owned())))
}

fn checked(root: &Path, args: &[&str]) -> Result<Output, String> {
    check_output(run(root, args)?)
}

fn check_output(output: Output) -> Result<Output, String> {
    if output.status.success() {
        Ok(output)
    } else {
        Err(format!(
            "Git no pudo completar la operación. {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

impl GitPort for Git<'_> {
    fn registered_submodule(
        &self,
        root: &Path,
        location: &Path,
    ) -> Result<Option<RegisteredSubmodule>, String> {
        if location == Path::new(".")
            || !fs::symlink_metadata(root.join(".gitmodules")).is_ok_and(|m| m.is_file())
        {
            return Ok(None);
        }
        let args = ["config", "--no-includes", "-z", "-f", ".gitmodules"];
        let entries = run(root, args.into_iter().chain(["--get-regexp", r"^submodule\..*\.path$"]))?;
        if entries.status.code() == Some(1) && entries.stderr.is_empty() {
            return Ok(None);
        }
        if !entries.status.success() {
            return Err("No se pudo leer .gitmodules.".into());
        }
        let entries = String::from_utf8(entries.stdout).map_err(|error| error.to_string())?;
        for (key, value) in entries.split_terminator('\0').filter_map(|entry| entry.split_once('\n')) {
            let path = Path::new(value);
            if !location.starts_with(path) {
                continue;
            }
            let index = checked(root, &["--literal-pathspecs", "ls-files", "--stage", "-z", "--", value])?;
            let index = String::from_utf8(index.stdout).map_err(|error| error.to_string())?;
            if !index.strip_suffix('\0').and_then(|entry| entry.split_once('\t'))
                .is_some_and(|(metadata, name)| metadata.starts_with("160000 ") && metadata.ends_with(" 0") && name == value)
            {
                continue;
            }
            let Some(name) = key.strip_prefix("submodule.").and_then(|key| key.strip_suffix(".path")) else {
                continue;
            };
            let url_key = format!("submodule.{name}.url");
            let url = run(root, args.into_iter().chain(["--get", url_key.as_str()]))?;
            let url = url.status.success().then(|| {
                String::from_utf8_lossy(&url.stdout).trim_end_matches('\0').to_owned()
            });
            return Ok(Some(RegisteredSubmodule { path: path.into(), name: name.into(), url }));
        }
        Ok(None)
    }

    fn preview_repository(
        &self,
        url: &str,
        cancelled: &AtomicBool,
        inspect: &mut dyn FnMut(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let path = std::env::temp_dir().join(format!("umbrella-vault-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).map_err(|error| error.to_string())?;
        let preview = Preview(path);
        let url = authenticated_repository_url(url, self.0);
        let mut command = Command::new("git");
        authenticate(&mut command, self.0);
        command
            .args([
                "-c",
                "protocol.ext.allow=never",
                "-c",
                "core.autocrlf=false",
                "clone",
                "--depth",
                "1",
                "--",
                url.as_ref(),
            ])
            .arg(&preview.0)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let status = loop {
            if cancelled.load(Ordering::Relaxed) {
                stop_preview(&mut child);
                return Ok(());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(error) => {
                    stop_preview(&mut child);
                    return Err(error.to_string());
                }
            }
        };
        if !status.success() {
            return Err("No se pudo leer el repositorio. Comprueba la URL y los permisos.".into());
        }
        inspect(&preview.0)
    }

    fn is_project_repository(&self, root: &Path, url: &str) -> Result<bool, String> {
        let origin = run(root, ["remote", "get-url", "origin"])?;
        Ok(origin.status.success()
            && repository_identity(String::from_utf8_lossy(&origin.stdout).trim())
                == repository_identity(url))
    }

    fn add_submodule(
        &self,
        root: &Path,
        url: &str,
        path: &Path,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        let destination = checked_destination(root, path)?;
        let modules = root.join(".gitmodules");
        let output = run(root, ["rev-parse", "--show-prefix"])?;
        if !output.status.success() || !output.stdout.trim_ascii().is_empty() {
            return Err("La ruta del proyecto debe ser la raíz del repositorio.".into());
        }
        let name = format!("umbrella-vault-{}", uuid::Uuid::new_v4());
        let module_dir = git_path(root, &format!("modules/{name}"))?;
        let modules_dir = git_path(root, "modules")?;
        let modules_dir_existed = modules_dir.exists();
        let config = git_path(root, "config")?;
        let index = git_path(root, "index")?;

        let modules_before = Snapshot::read(modules)?;
        let config_before = Snapshot::read(config)?;
        let index_before = Snapshot::read(index)?;
        if modules_before.contents.is_some() {
            let registered = run(
                root,
                [
                    "config",
                    "-f",
                    ".gitmodules",
                    "--get-regexp",
                    r"^submodule\..*\.url$",
                ],
            )?;
            if !registered.status.success() && registered.status.code() != Some(1) {
                return Err("No se pudo leer la lista de submódulos.".into());
            }
            let urls = String::from_utf8_lossy(&registered.stdout);
            if urls.lines().any(|line| {
                line.split_once(' ').is_some_and(|(_, value)| {
                    repository_identity(value) == repository_identity(url)
                })
            }) {
                return Err("El repositorio ya está registrado como submódulo.".into());
            }
        }
        let url = authenticated_repository_url(url, self.0);
        let link = run_network(root, self.0, [
            OsStr::new("-c"), OsStr::new("protocol.ext.allow=never"),
            OsStr::new("submodule"), OsStr::new("add"),
            OsStr::new("--name"), OsStr::new(&name),
            OsStr::new("--"), OsStr::new(url.as_ref()), path.as_os_str(),
        ]).and_then(|output| {
            if output.status.success() {
                persist()
            } else {
                let code = output.status.code().unwrap_or_default();
                Err(format!("Git no pudo agregar el submódulo (código {code}). Comprueba la URL y los permisos."))
            }
        });
        if let Err(reason) = link {
            let results = [
                index_before.restore(),
                modules_before.restore(),
                config_before.restore(),
                remove_created_directory(&destination),
                remove_created_directory(&module_dir),
            ];
            if !modules_dir_existed {
                let _ = fs::remove_dir(&modules_dir);
            }
            let errors: Vec<_> = results.into_iter().filter_map(Result::err).collect();
            if errors.is_empty() {
                return Err(format!("link_failed_rolled_back: {reason}"));
            }
            return Err(format!("link_rollback_failed: {reason} ({errors:?})"));
        }
        Ok(())
    }
}

struct Preview(PathBuf);

fn stop_preview(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // The clone leads its own process group and has not been reaped.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    }
    #[cfg(windows)]
    let _ = Command::new("taskkill")
        .args(["/F", "/T", "/PID", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repository_identity(value: &str) -> String {
    if let Ok(url) = url::Url::parse(value)
        && let Some(host) = url.host_str()
    {
        let path = url.path().trim_matches('/').trim_end_matches(".git");
        if let Some(port) = url
            .port()
            .filter(|port| url.scheme() != "ssh" || *port != 22)
        {
            return format!("{}:{port}:{path}", host.to_ascii_lowercase());
        }
        return format!("{}:{path}", host.to_ascii_lowercase());
    }
    if let Some((remote, path)) = value.split_once(':')
        && let Some((_, host)) = remote.split_once('@')
    {
        return format!(
            "{}:{}",
            host.to_ascii_lowercase(),
            path.trim_matches('/').trim_end_matches(".git")
        );
    }
    value
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_owned()
}

fn run(root: &Path, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Output, String> {
    git_output(git_command(root).args(args))
}

fn run_network(root: &Path, token: Option<&str>, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<Output, String> {
    let mut output = git_output(
        network_command(root, std::env::var_os("GIT_SSH_COMMAND").is_some(), token)?.args(args),
    )?;
    if token.is_some() && !output.status.success() {
        output.stderr = format!("Código de salida: {}.", output.status).into_bytes();
    }
    Ok(output)
}

fn network_command(root: &Path, has_ssh_override: bool, token: Option<&str>) -> Result<Command, String> {
    let mut command = git_command(root);
    authenticate(&mut command, token);
    if !has_ssh_override {
        let configured = run(root, ["config", "--get", "core.sshCommand"])?;
        if configured.status.code() == Some(1) {
            command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        } else {
            check_output(configured)?;
        }
    }
    Ok(command)
}

fn authenticated_repository_url<'a>(url: &'a str, token: Option<&str>) -> Cow<'a, str> {
    if token.is_none() {
        return Cow::Borrowed(url);
    }
    if let Some(path) = url.strip_prefix("git@github.com:") {
        return Cow::Owned(format!("https://github.com/{}", path.trim_start_matches('/')));
    }
    if let Some(path) = url.strip_prefix("ssh://git@github.com/") {
        return Cow::Owned(format!("https://github.com/{path}"));
    }
    Cow::Borrowed(url)
}

fn authenticate(command: &mut Command, token: Option<&str>) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let Some(token) = token else {
        return;
    };
    for variable in ["GIT_TRACE", "GIT_TRACE_CURL", "GIT_TRACE_PACKET", "GIT_CURL_VERBOSE"] {
        command.env_remove(variable);
    }
    command
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "http.https://github.com/.extraHeader")
        .env(
            "GIT_CONFIG_VALUE_0",
            format!(
                "Authorization: Basic {}",
                STANDARD.encode(format!("x-access-token:{token}"))
            ),
        );
}

fn git_command(root: &Path) -> Command {
    let mut command = Command::new("git");
    #[cfg(test)]
    command.args(["-c", "protocol.file.allow=always"]);
    command
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

fn git_output(command: &mut Command) -> Result<Output, String> {
    command
        .output()
        .map_err(|error| format!("No se pudo ejecutar Git: {error}"))
}

pub(super) fn git_path(root: &Path, path: &str) -> Result<PathBuf, String> {
    let result = run(
        root,
        ["rev-parse", "--path-format=absolute", "--git-path", path],
    )?;
    if !result.status.success() {
        return Err(format!("No se encontró la ruta interna de Git: {path}."));
    }
    let value = String::from_utf8(result.stdout).map_err(|error| error.to_string())?;
    Ok(PathBuf::from(value.trim_end_matches(['\r', '\n'])))
}

fn checked_destination(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let mut destination = root.to_path_buf();
    let mut components = path.components().peekable();
    if components.peek().is_none() {
        return Err("Indica una carpeta para el Vault.".into());
    }
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err("La carpeta del Vault debe estar dentro del proyecto.".into());
        };
        if name.to_string_lossy().eq_ignore_ascii_case(".git") {
            return Err("La carpeta del Vault no puede estar dentro de .git.".into());
        }
        destination.push(name);
        match fs::symlink_metadata(&destination) {
            Ok(metadata) if components.peek().is_some() && metadata.is_dir() => {}
            Err(error)
                if components.peek().is_none() && error.kind() == io::ErrorKind::NotFound => {}
            _ => {
                return Err(
                    "La carpeta destino ya existe o su carpeta principal no es válida.".into(),
                );
            }
        }
    }
    Ok(destination)
}

fn remove_created_directory(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

struct Snapshot {
    path: PathBuf,
    contents: Option<Vec<u8>>,
}

impl Snapshot {
    fn read(path: PathBuf) -> Result<Self, String> {
        let contents = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                Some(fs::read(&path).map_err(|error| error.to_string())?)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            _ => return Err(format!("No se pudo respaldar {}.", path.display())),
        };
        Ok(Self { path, contents })
    }

    fn restore(self) -> io::Result<()> {
        match self.contents {
            Some(contents) if fs::read(&self.path).ok().as_ref() == Some(&contents) => Ok(()),
            Some(contents) => crate::shared_kernel::write_atomic(&self.path, &contents),
            None => match fs::remove_file(self.path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_and_trace_overrides_belong_to_each_child_command() {
        let mut first = Command::new("git");
        let mut second = Command::new("git");
        let mut anonymous = Command::new("git");
        authenticate(&mut first, Some("first-token"));
        authenticate(&mut second, Some("second-token"));
        authenticate(&mut anonymous, None);

        let header = |command: &Command| {
            command
                .get_envs()
                .find(|(key, _)| *key == "GIT_CONFIG_VALUE_0")
                .and_then(|(_, value)| value.map(OsStr::to_owned))
        };
        assert!(header(&first).is_some());
        assert_ne!(header(&first), header(&second));
        assert_eq!(header(&anonymous), None);
        assert_eq!(
            first
                .get_envs()
                .find(|(key, _)| *key == "GIT_CONFIG_COUNT")
                .and_then(|(_, value)| value),
            Some(OsStr::new("1"))
        );
        assert!(!first.get_envs().any(|(key, _)| key == "GIT_CONFIG_KEY_1" || key == "GIT_CONFIG_KEY_2"));
        for variable in ["GIT_TRACE", "GIT_TRACE_CURL", "GIT_TRACE_PACKET", "GIT_CURL_VERBOSE"] {
            assert!(first.get_envs().any(|(key, value)| key == variable && value.is_none()));
        }
    }

    #[test]
    fn authenticated_repository_url_rewrites_only_github_ssh_when_token_present() {
        assert_eq!(
            authenticated_repository_url("git@github.com:owner/repo.git", Some("token")),
            "https://github.com/owner/repo.git"
        );
        assert_eq!(
            authenticated_repository_url("ssh://git@github.com/owner/repo.git", Some("token")),
            "https://github.com/owner/repo.git"
        );
        assert_eq!(
            authenticated_repository_url("https://github.com/owner/repo.git", Some("token")),
            "https://github.com/owner/repo.git"
        );
        assert_eq!(
            authenticated_repository_url("git@gitlab.com:owner/repo.git", Some("token")),
            "git@gitlab.com:owner/repo.git"
        );
        assert_eq!(
            authenticated_repository_url("ssh://git@example.com/owner/repo.git", Some("token")),
            "ssh://git@example.com/owner/repo.git"
        );
        assert_eq!(
            authenticated_repository_url("/tmp/local-repo", Some("token")),
            "/tmp/local-repo"
        );

        assert_eq!(
            authenticated_repository_url("git@github.com:owner/repo.git", None),
            "git@github.com:owner/repo.git"
        );
        assert_eq!(
            authenticated_repository_url("ssh://git@github.com/owner/repo.git", None),
            "ssh://git@github.com/owner/repo.git"
        );
        assert_eq!(
            authenticated_repository_url("https://github.com/owner/repo.git", None),
            "https://github.com/owner/repo.git"
        );
    }

    #[test]
    fn network_commands_default_to_batch_mode_and_respect_ssh_overrides() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        checked(&root, &["init"]).unwrap();
        let ssh = |command: Command| {
            command.get_envs()
                .find(|(key, _)| *key == "GIT_SSH_COMMAND")
                .and_then(|(_, value)| value.map(OsStr::to_owned))
        };
        // Check the default when the test environment has no inherited SSH command.
        let existing = run(&root, ["config", "--get", "core.sshCommand"]).unwrap();
        if existing.status.code() == Some(1) {
            assert_eq!(
                ssh(network_command(&root, false, None).unwrap()).as_deref(),
                Some(OsStr::new("ssh -o BatchMode=yes"))
            );
        }
        assert_eq!(ssh(network_command(&root, true, None).unwrap()), None);
        checked(&root, &["config", "--local", "core.sshCommand", "custom-ssh"]).unwrap();
        assert_eq!(ssh(network_command(&root, false, None).unwrap()), None);
        fs::remove_dir_all(root).unwrap();
    }
}
