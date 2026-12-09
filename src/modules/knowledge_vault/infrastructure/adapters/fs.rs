use std::{
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use crate::{
    knowledge_vault::domain::{
        entities::{EstructuraDetectada, NotaVault, NoteStatus, ReglasVault},
        ports::{FsPort, RulesFiles, StructureScanner},
    },
    shared_kernel::{note_frontmatter, write_atomic},
};

pub(crate) struct LocalFs;

impl FsPort for LocalFs {
    fn initialize_obsidian(&self, root: &Path) -> io::Result<()> {
        let settings = root.join(".obsidian");
        fs::create_dir(&settings)?;
        write_atomic(&settings.join("app.json"), b"{}\n")
    }

    fn initialize_vault(
        &self,
        destination: &Path,
        new_repository: bool,
        populate: &mut dyn FnMut(&Path) -> Result<(), String>,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        if new_repository && is_fresh_repository(destination) {
            return install_into_repository(destination, populate, persist);
        }
        let exists = empty_or_missing(destination)?;
        let mut parent = destination.parent().ok_or("Ruta del Vault no válida.")?;
        let mut missing = Vec::new();
        while !parent.is_dir() {
            missing.push(parent);
            parent = parent.parent().ok_or("Ruta del Vault no válida.")?;
        }
        let staging = parent.join(format!(".vault-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&staging).map_err(vault_io)?;
        let mut created = Vec::new();
        let mut installed = false;
        let mut removed_empty = false;
        let result = (|| {
            populate(&staging)?;
            for folder in missing.into_iter().rev() {
                fs::create_dir(folder).map_err(vault_io)?;
                created.push(folder);
            }
            if empty_or_missing(destination)? != exists {
                return Err("La carpeta del Vault cambió durante la creación.".into());
            }
            if exists {
                fs::remove_dir(destination).map_err(vault_io)?;
                removed_empty = true;
            }
            fs::rename(&staging, destination).map_err(vault_io)?;
            installed = true;
            persist()
        })();
        if let Err(error) = result {
            let cleanup = (|| -> io::Result<()> {
                fs::remove_dir_all(if installed { destination } else { &staging })?;
                if removed_empty {
                    fs::create_dir(destination)?;
                }
                for folder in created.into_iter().rev() {
                    fs::remove_dir(folder)?;
                }
                Ok(())
            })();
            cleanup.map_err(|cleanup_error| format!("{error} No se pudo revertir la creación: {cleanup_error}"))?;
            return Err(error);
        }
        Ok(())
    }

    fn validate_vault_directory(&self, root: &Path, location: &Path) -> Result<(), String> {
        let mut directory = root.to_path_buf();
        for component in location.components() {
            directory.push(component);
            match fs::symlink_metadata(&directory) {
                Ok(metadata) if metadata.is_dir() => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                _ => {
                    return Err(
                        "La ruta del Vault debe apuntar a una carpeta sin enlaces simbólicos."
                            .into(),
                    );
                }
            }
        }
        Ok(())
    }

    fn with_vault_directory(
        &self,
        root: &Path,
        location: &Path,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        self.validate_vault_directory(root, location)?;
        let mut created = Vec::new();
        let mut directory = root.to_path_buf();
        let result = (|| {
            for component in location.components() {
                directory.push(component);
                match fs::symlink_metadata(&directory) {
                    Ok(metadata) if metadata.is_dir() => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        fs::create_dir(&directory).map_err(vault_io)?;
                        created.push(directory.clone());
                    }
                    Ok(_) => return Err("La ruta del Vault debe apuntar a una carpeta sin enlaces simbólicos.".into()),
                    Err(error) => return Err(vault_io(error)),
                }
            }
            persist()
        })();
        if result.is_err() {
            for directory in created.into_iter().rev() {
                let _ = fs::remove_dir(directory);
            }
        }
        result
    }

    fn write_atomic(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        write_atomic(path, contents)
    }

    fn read_note(&self, path: &Path) -> io::Result<NotaVault> {
        let contents = fs::read_to_string(path)?;
        parse_note(path, &contents)
    }

    fn persist_structure(
        &self,
        root: &Path,
        summary: &EstructuraDetectada,
        rules_paths: Vec<PathBuf>,
        draft: bool,
        persist: &mut dyn FnMut(Option<PathBuf>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut current = super::super::scanner::LocalScanner
            .scan(
                root,
                rules_paths.clone(),
                &std::sync::atomic::AtomicBool::new(false),
                &mut |_| {},
            )
            .map_err(|error| error.to_string())?;
        current.confirmada_en = summary.confirmada_en;
        if &current != summary {
            return Err(
                "La estructura del Vault cambió. Vuelve a reconocerla antes de vincular.".into(),
            );
        }
        let found = &summary.reglas_encontradas;
        let rules = rules_paths
            .iter()
            .find(|path| found.contains(path))
            .or_else(|| {
                found.iter().find(|path| {
                    path.file_name().is_some_and(|name| {
                        let name = name.to_string_lossy();
                        !name.eq_ignore_ascii_case("AGENTS.md") && !name.eq_ignore_ascii_case("CLAUDE.md")
                    })
                })
            });
        if let Some(rules) = rules {
            return persist(Some(rules.clone()));
        }
        if !draft || !summary.reglas_encontradas.is_empty() {
            return persist(None);
        }
        let relative = PathBuf::from("REGLAS.md");
        let path = root.join(&relative);
        let mut content = String::from(
            "---\nstatus: draft\nrevisado: false\n---\n\n# Borrador de reglas del Vault\n\n",
        );
        for (folder, notes) in &summary.carpetas {
            content.push_str(&format!("- {}: {notes} notas\n", folder.escape_default()));
        }
        if let Some(links) = &summary.convencion_enlaces {
            content.push_str(&format!("- Enlaces: {links}\n"));
        }
        if let Some(names) = &summary.convencion_nombres {
            content.push_str(&format!("- Nombres: {names}\n"));
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| format!("No se pudo crear el borrador de reglas: {error}"))?;
        let written = file
            .write_all(content.as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        let result = written
            .map_err(|error| error.to_string())
            .and_then(|()| persist(Some(relative)));
        if let Err(error) = result {
            fs::remove_file(path).map_err(|rollback| {
                format!("{error}. No se pudo retirar el borrador: {rollback}")
            })?;
            return Err(error);
        }
        Ok(())
    }
}

/// Un repositorio recién creado: solo `.git` y, a lo sumo, un `README.md`.
fn is_fresh_repository(destination: &Path) -> bool {
    let Ok(entries) = fs::read_dir(destination) else {
        return false;
    };
    destination.join(".git").exists()
        && entries.into_iter().all(|entry| {
            entry.is_ok_and(|entry| matches!(entry.file_name().to_str(), Some(".git" | "README.md")))
        })
}

/// Instala el Vault dentro de un repositorio recién creado sin reemplazar la
/// carpeta (conserva `.git`) y revierte lo instalado si algo falla.
fn install_into_repository(
    destination: &Path,
    populate: &mut dyn FnMut(&Path) -> Result<(), String>,
    persist: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let dot_git = destination.join(".git");
    let git_directory = if dot_git.is_dir() {
        dot_git
    } else {
        super::git::git_path(destination, ".")?
    };
    let staging = git_directory.join(format!(".vault-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&staging).map_err(vault_io)?;
    let readme = destination.join("README.md");
    let previous_readme = fs::read(&readme).ok();
    let mut installed: Vec<PathBuf> = Vec::new();
    let result = (|| {
        populate(&staging)?;
        for entry in fs::read_dir(&staging).map_err(vault_io)? {
            let entry = entry.map_err(vault_io)?;
            let target = destination.join(entry.file_name());
            if target.file_name().is_some_and(|name| name == ".git") {
                continue;
            }
            if target.exists() {
                if target == readme {
                    fs::remove_file(&target).map_err(vault_io)?;
                } else {
                    return Err("El repositorio ya contiene archivos del Vault.".into());
                }
            }
            fs::rename(entry.path(), &target).map_err(vault_io)?;
            installed.push(target);
        }
        persist()
    })();
    let _ = fs::remove_dir_all(&staging);
    if let Err(error) = result {
        for path in installed.iter().rev() {
            let _ = if path.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            };
        }
        if let Some(content) = previous_readme {
            let _ = fs::write(&readme, content);
        }
        return Err(error);
    }
    Ok(())
}

fn empty_or_missing(destination: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(destination) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(vault_io(error)),
        Ok(metadata)
            if metadata.is_dir()
                && fs::read_dir(destination).map_err(vault_io)?.next().is_none() =>
        {
            Ok(true)
        }
        Ok(_) => Err("El Vault nuevo requiere una carpeta vacía.".into()),
    }
}

fn vault_io(error: io::Error) -> String {
    format!("No se pudo preparar la carpeta del Vault. {error}")
}

impl RulesFiles for LocalFs {
    fn read_rules(&self, root: &Path, path: &Path) -> Result<Option<(ReglasVault, bool)>, String> {
        let target = rules_target(root, path)?;
        let content = match fs::read_to_string(&target) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("No se pudieron leer las reglas: {error}")),
        };
        let note = parse_note(path, &content).map_err(|error| error.to_string())?;
        Ok(Some((
            ReglasVault { contenido: content, revisado: note.revisado },
            note.status == Some(NoteStatus::Draft),
        )))
    }

    fn save_rules(&self, root: &Path, path: &Path, content: &str) -> Result<(), String> {
        let target = rules_target(root, path)?;
        let note = parse_note(path, content).map_err(|error| error.to_string())?;
        let approved;
        let content = if note.status == Some(NoteStatus::Draft) {
            let fields = note_frontmatter::fields(content).map_err(|error| error.to_string())?;
            let workflow = crate::knowledge_vault::domain::note_workflow::NoteWorkflow::default();
            let key = workflow.field_for(|key| fields.contains_key(key));
            approved = super::super::note_edit::with_status(content, key, &workflow.approved)?;
            approved.as_str()
        } else {
            content
        };
        self.write_atomic(&target, content.as_bytes())
            .map_err(|error| format!("No se pudieron guardar las reglas: {error}"))
    }
}

fn rules_target(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty()
        || !path.components().all(|component| matches!(component, Component::Normal(name)
            if !name.to_string_lossy().eq_ignore_ascii_case(".git")))
    {
        return Err("La ruta de las reglas debe estar dentro del Vault.".into());
    }
    let root = root.canonicalize().map_err(|error| format!("Vault no disponible: {error}"))?;
    let target = root.join(path);
    match fs::symlink_metadata(&target) {
        Ok(_) => {
            let resolved = target.canonicalize().map_err(|error| error.to_string())?;
            if inside_vault(&root, &resolved) && resolved.is_file() {
                Ok(resolved)
            } else {
                Err("Las reglas deben ser un archivo dentro del Vault.".into())
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            for parent in target.ancestors().skip(1).take_while(|parent| *parent != root) {
                match parent.canonicalize() {
                    Ok(resolved) if inside_vault(&root, &resolved) => break,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    _ => return Err("La carpeta de las reglas debe estar dentro del Vault.".into()),
                }
            }
            Ok(target)
        }
        Err(error) => Err(error.to_string()),
    }
}

fn inside_vault(root: &Path, resolved: &Path) -> bool {
    resolved.strip_prefix(root).is_ok_and(|relative| {
        relative.components().all(|part| {
            !part.as_os_str().to_string_lossy().eq_ignore_ascii_case(".git")
        })
    })
}

pub(crate) fn parse_note(path: &Path, contents: &str) -> io::Result<NotaVault> {
    parse_note_with(path, contents, &Default::default())
}

pub(crate) fn parse_note_with(
    path: &Path,
    contents: &str,
    workflow: &crate::knowledge_vault::domain::note_workflow::NoteWorkflow,
) -> io::Result<NotaVault> {
    let header = note_frontmatter::fields(contents)?;
    let key = workflow.field_for(|key| header.contains_key(key));
    Ok(NotaVault {
        path: path.into(),
        status: header.get(key).and_then(serde_yaml::Value::as_str)
            .and_then(|value| workflow.classify(value)),
        revisado: header.get("revisado")
            .map(|value| value.as_bool().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "Valor inválido para revisado")
            }))
            .transpose()?
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge_vault::{
        application::usecases::save_rules::candidates,
        infrastructure::scanner::LocalScanner,
    };
    use std::sync::atomic::AtomicBool;

    fn fresh_repository() -> PathBuf {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(root.join("vault")).unwrap();
        fs::create_dir(root.join("vault/.git")).unwrap();
        fs::write(root.join("vault/README.md"), b"# Vault\n").unwrap();
        root.join("vault")
    }

    #[test]
    fn installs_the_template_inside_a_fresh_repository_keeping_git() {
        let vault = fresh_repository();
        LocalFs
            .initialize_vault(
                &vault,
                true,
                &mut |staging| {
                    assert_eq!(staging.parent(), Some(vault.join(".git").as_path()));
                    fs::create_dir(staging.join(".obsidian")).unwrap();
                    fs::write(staging.join("README.md"), b"# Plantilla\n").unwrap();
                    Ok(())
                },
                &mut || Ok(()),
            )
            .unwrap();
        assert!(vault.join(".git").exists());
        assert!(vault.join(".obsidian").is_dir());
        assert_eq!(fs::read(vault.join("README.md")).unwrap(), b"# Plantilla\n");
    }

    #[test]
    fn rolls_back_a_fresh_repository_when_persisting_fails() {
        let vault = fresh_repository();
        let result = LocalFs.initialize_vault(
            &vault,
            true,
            &mut |staging| {
                fs::create_dir(staging.join(".obsidian")).unwrap();
                fs::write(staging.join("README.md"), b"# Plantilla\n").unwrap();
                Ok(())
            },
            &mut || Err("falló".into()),
        );
        assert!(result.is_err());
        assert!(vault.join(".git").exists());
        assert!(!vault.join(".obsidian").exists());
        assert_eq!(fs::read(vault.join("README.md")).unwrap(), b"# Vault\n");
    }

    #[test]
    fn rejects_a_nonempty_same_repo_destination_even_if_it_looks_fresh() {
        let vault = fresh_repository();
        let result = LocalFs.initialize_vault(
            &vault,
            false,
            &mut |_| panic!("a nonempty destination cannot be populated"),
            &mut || panic!("a nonempty destination cannot be persisted"),
        );
        assert!(result.is_err());
        assert_eq!(fs::read(vault.join("README.md")).unwrap(), b"# Vault\n");
    }

    fn confirm_rules(root: &Path, include_agents: bool) -> Option<PathBuf> {
        let paths = candidates(None, include_agents);
        let summary = LocalScanner
            .scan(root, paths.clone(), &AtomicBool::new(false), &mut |_| {})
            .unwrap();
        let mut selected = None;
        LocalFs
            .persist_structure(root, &summary, paths, true, &mut |rules| {
                selected = rules;
                Ok(())
            })
            .unwrap();
        selected
    }

    #[test]
    fn confirms_rules_in_candidate_order_then_falls_back_to_non_agent_files() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(root.join("00_Schema")).unwrap();
        let schema = "00_Schema/LLM_WIKI_SCHEMA.md";
        for path in ["AGENTS.md", "CLAUDE.md", schema] {
            fs::write(root.join(path), "# Rules").unwrap();
        }
        assert_eq!(confirm_rules(&root, true), Some(schema.into()));
        assert!(!root.join("REGLAS.md").exists());
        fs::rename(root.join(schema), root.join("00_Schema/rules.md")).unwrap();
        assert_eq!(confirm_rules(&root, false), Some("00_Schema/rules.md".into()));
        assert_eq!(confirm_rules(&root, true), Some("AGENTS.md".into()));
        fs::write(root.join("REGLAS.md"), "# Vault rules").unwrap();
        assert_eq!(confirm_rules(&root, true), Some("REGLAS.md".into()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn confirms_root_scan_without_applying_an_agent_workflow_or_creating_a_draft() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        fs::write(root.join("AGENTS.md"), concat!(
            "---\ncampo_estado: revision\nvalor_pendiente: pendiente\n",
            "valor_aprobado: revisado\n---\n",
        )).unwrap();
        fs::write(root.join("note.md"), "---\nstatus: draft\n---\n").unwrap();
        let scan = |include_agents| {
            LocalScanner.scan(&root, candidates(None, include_agents), &AtomicBool::new(false), &mut |_| {}).unwrap()
        };
        assert_eq!(scan(false).estados.draft, 1);
        assert_eq!(scan(true).estados.draft, 0);
        assert_eq!(confirm_rules(&root, false), None);
        assert!(!root.join("REGLAS.md").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_yaml_and_replaces_a_note_without_leaving_temporary_files() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        let path = root.join("note.md");
        let fs_adapter = LocalFs;
        fs_adapter
            .write_atomic(
                &path,
                b"---\r\nstatus: 'draft'\r\nrevisado: true\r\n---\r\n",
            )
            .unwrap();
        let note = fs_adapter.read_note(&path).unwrap();
        assert_eq!(note.status, Some(NoteStatus::Draft));
        assert!(note.revisado);
        fs_adapter
            .write_atomic(&path, b"# Note without frontmatter\n")
            .unwrap();
        let note = fs_adapter.read_note(&path).unwrap();
        assert_eq!(note.status, None);
        assert!(!note.revisado);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
