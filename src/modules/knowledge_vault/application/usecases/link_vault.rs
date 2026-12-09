use std::path::{Component, Path, PathBuf};

use crate::knowledge_vault::domain::{
    entities::{EstructuraDetectada, Vault, VaultConfig, VaultMode, VaultOrigin},
    ports::{FsPort, GitPort, RegisteredSubmodule, TemplatePort, VaultConfigRepository},
};

use super::apply_template;

pub(crate) enum LinkSource<'a> {
    Existing(&'a str),
    Recognized(&'a str, EstructuraDetectada, bool),
    SameRepo,
    /// Repositorio recién creado: se agrega como submódulo y se inicializa.
    NewRepository {
        url: &'a str,
        use_template: bool,
        template: &'a dyn TemplatePort,
    },
    New {
        use_template: bool,
        template: &'a dyn TemplatePort,
    },
}

pub(crate) fn execute(
    repository: &dyn VaultConfigRepository,
    git: &dyn GitPort,
    fs: &dyn FsPort,
    project_id: &str,
    source: LinkSource<'_>,
    location: &Path,
) -> Result<Vault, String> {
    let root = repository.project_root(project_id)?;
    if repository.read(&root)?.is_some() {
        return Err("El proyecto ya tiene un Vault vinculado.".into());
    }
    let (url, summary, draft) = match source {
        LinkSource::SameRepo => (None, None, false),
        LinkSource::NewRepository { url, use_template, template } => {
            validate_url(url)?;
            let location = same_repo_location(location)?;
            if location == Path::new(".") {
                return Err("Elige una carpeta para el submódulo del Vault.".into());
            }
            fs.validate_vault_directory(&root, &location)?;
            let origin = if use_template {
                VaultOrigin::NewTemplate
            } else {
                VaultOrigin::NewEmpty
            };
            let config = VaultConfig {
                managed_submodule: Some(true),
                mode: VaultMode::Submodule,
                location: location.clone(),
                origin,
                rules_path: None,
                estructura_detectada: None,
            };
            let destination = root.join(&location);
            git.add_submodule(&root, url, &location, &mut || {
                apply_template::execute(fs, template, &destination, origin, true, &mut || {
                    repository.save(&root, &config)
                })
            })?;
            return Ok(Vault { root: destination, config });
        }
        LinkSource::New { use_template, template } => {
            let location = same_repo_location(location)?;
            if location == Path::new(".") {
                return Err("Elige una carpeta vacía dentro del repositorio para el Vault nuevo.".into());
            }
            fs.validate_vault_directory(&root, &location)?;
            let origin = if use_template {
                VaultOrigin::NewTemplate
            } else {
                VaultOrigin::NewEmpty
            };
            let mut config = VaultConfig {
                managed_submodule: Some(false),
                mode: VaultMode::SameRepo,
                location,
                origin,
                rules_path: None,
                estructura_detectada: None,
            };
            resolve_submodule(git, &root, &mut config)?;
            let destination = root.join(&config.location);
            apply_template::execute(fs, template, &destination, origin, false, &mut || {
                repository.save(&root, &config)
            })?;
            return Ok(Vault { root: destination, config });
        }
        LinkSource::Existing(url) => (Some(url), None, false),
        LinkSource::Recognized(url, mut summary, draft) => {
            summary.confirmada_en = Some(time::OffsetDateTime::now_utc());
            (Some(url), Some(summary), draft)
        }
    };
    let submodule_url = match url {
        None => None,
        Some(url) => {
            validate_url(url)?;
            (!git.is_project_repository(&root, url)?).then_some(url)
        }
    };
    let mut config = VaultConfig {
        managed_submodule: Some(false),
        mode: VaultMode::SameRepo,
        location: same_repo_location(location)?,
        origin: VaultOrigin::Existing,
        rules_path: None,
        estructura_detectada: summary,
    };
    let registered = resolve_submodule(git, &root, &mut config)?;
    if let Some(url) = submodule_url.filter(|_| registered.is_none()) {
        config.mode = VaultMode::Submodule;
        config.managed_submodule = Some(true);
        let location = config.location.clone();
        git.add_submodule(&root, url, &location, &mut || {
            persist(repository, fs, &root, &mut config, draft)
        })?;
    } else {
        fs.validate_vault_directory(&root, &config.location)?;
        if let (Some(url), Some(module)) = (submodule_url, registered)
            && !git.is_project_repository(&root.join(module.path), url)?
        {
            return Err("La carpeta pertenece a un submódulo de otro repositorio.".into());
        }
        let location = config.location.clone();
        fs.with_vault_directory(&root, &location, &mut || {
            persist(repository, fs, &root, &mut config, draft)
        })?;
    }
    Ok(Vault {
        root: if config.location == Path::new(".") {
            root
        } else {
            root.join(&config.location)
        },
        config,
    })
}

pub(crate) fn resolve_submodule(
    git: &dyn GitPort,
    root: &Path,
    config: &mut VaultConfig,
) -> Result<Option<RegisteredSubmodule>, String> {
    config.location = same_repo_location(&config.location)?;
    let module = git.registered_submodule(root, &config.location)?;
    if module.is_some() {
        config.mode = VaultMode::Submodule;
    }
    Ok(module)
}

pub(super) fn publishing_scope(
    git: &dyn GitPort,
    root: &Path,
    config: &VaultConfig,
) -> Result<Option<(PathBuf, PathBuf)>, String> {
    let mut config = config.clone();
    if let Some(module) = resolve_submodule(git, root, &mut config)? {
        let scope = config.location.strip_prefix(&module.path).map_err(|e| e.to_string())?;
        let scope = if scope.as_os_str().is_empty() { Path::new(".") } else { scope };
        return Ok(Some((module.path, scope.into())));
    }
    if config.mode == VaultMode::Submodule {
        return Err("No se encontró el submódulo registrado del Vault.".into());
    }
    Ok(None)
}

fn persist(
    repository: &dyn VaultConfigRepository,
    fs: &dyn FsPort,
    root: &Path,
    config: &mut VaultConfig,
    draft: bool,
) -> Result<(), String> {
    let Some(summary) = config.estructura_detectada.clone() else {
        return repository.save(root, config);
    };
    fs.persist_structure(
        &root.join(&config.location),
        &summary,
        super::save_rules::candidates(None, config.location != Path::new(".")),
        draft,
        &mut |rules| {
            config.rules_path = rules;
            repository.save(root, config)
        },
    )
}

pub(in crate::modules::knowledge_vault) fn same_repo_location(location: &Path) -> Result<PathBuf, String> {
    if location.as_os_str().is_empty() {
        return Ok(".umbrella/.vault".into());
    }
    let mut normalized = PathBuf::new();
    for component in location.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(name) if !name.to_string_lossy().eq_ignore_ascii_case(".git") => {
                normalized.push(name);
            }
            _ => {
                return Err(
                    "La carpeta del Vault debe estar dentro del repositorio y fuera de .git."
                        .into(),
                );
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        normalized.push(".");
    }
    Ok(normalized)
}

pub(super) fn validate_url(repository_url: &str) -> Result<(), String> {
    let url = url::Url::parse(repository_url)
        .map_err(|_| "Indica una URL HTTPS o SSH del repositorio.".to_owned())?;
    if !matches!(url.scheme(), "https" | "ssh")
        || url.host_str().is_none()
        || url.path() == "/"
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.scheme() == "https" && !url.username().is_empty())
    {
        return Err(
            "Indica una URL HTTPS o SSH del repositorio sin credenciales integradas.".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "link_vault_tests.rs"]
mod tests;
