mod application;
mod domain;
mod infrastructure;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use crate::project_config::ProjectConfigService;

use application::usecases::{
    link_rule_files as agent_rules,
    link_vault::{self, LinkSource},
    propose_rules_merge as agent_rules_proposal,
    save_rules as rules,
    scan_structure as scanning,
    start_rules_chat as rules_chat,
};
pub use application::usecases::{link_rule_files::LinkOutcome, propose_rules_merge::RulesMerge};
pub use application::usecases::{save_rules::RulesView, start_rules_chat::RulesChat};
pub use domain::entities::{EstructuraDetectada, ScanEvent};
pub use domain::entities::NoteStatus;
pub use domain::note_workflow::NoteWorkflow;
pub use application::usecases::{list_notes::{NoteResult, NoteView}, start_feed::FeedPreview};
use application::usecases::{approve_notes, commit_vault, list_notes, start_feed, undo_last_approval};
use domain::{entities::VaultConfig, ports::FsPort};
use infrastructure::note_watcher::NoteWatcher;
use domain::ports::VaultConfigRepository;
use infrastructure::{
    adapters::{fs::LocalFs, git::Git, karpathy_template::KarpathyTemplate, symlink::LocalSymlink},
    repositories::vault_config_repository::ProjectVaultConfig,
    scanner::LocalScanner,
};

static LINK_OPERATION: Mutex<()> = Mutex::new(());
pub use application::usecases::unlink_vault::VaultRemoval;

pub fn local_vault_view(root: &Path) -> Result<Option<crate::project_config::VaultView>, String> {
    use domain::ports::GitPort;

    let Some(config) = crate::project_config::read_vault_configuration(root)
        .map_err(|error| error.to_string())? else { return Ok(None) };
    let location = link_vault::same_repo_location(&config.location)?;
    let module = Git::default().registered_submodule(root, &location)?;
    Ok(Some(crate::project_config::VaultView {
        submodule: module.is_some() || config.mode == crate::project_config::VaultMode::Submodule,
        location: location.to_string_lossy().into_owned(),
        repository_url: module.and_then(|module| module.url),
    }))
}

pub fn vault_removal_preview(
    projects: &ProjectConfigService,
    project: &str,
) -> Result<Option<VaultRemoval>, String> {
    let _operation = LINK_OPERATION.lock().map_err(|error| error.to_string())?;
    application::usecases::unlink_vault::preview(&ProjectVaultConfig(projects), &Git::default(), project)
}

pub fn unlink_vault(
    projects: &ProjectConfigService,
    project: &str,
    confirmed: &VaultRemoval,
) -> Result<(), String> {
    let _operation = LINK_OPERATION.lock().map_err(|error| error.to_string())?;
    let mut approvals = APPROVALS.lock().map_err(|error| error.to_string())?;
    let removed = application::usecases::unlink_vault::execute(
        &ProjectVaultConfig(projects), &Git::default(), project, confirmed,
    )?;
    approvals.remove(&(project.into(), removed.root.join(removed.location)));
    Ok(())
}
type ApprovalJournal = HashMap<(String, PathBuf), Vec<approve_notes::ApprovalItem>>;
static APPROVALS: std::sync::LazyLock<Mutex<ApprovalJournal>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn feed_location(projects: &ProjectConfigService, project: &str) -> Result<(PathBuf, VaultConfig), String> {
    let repository = ProjectVaultConfig(projects);
    let root = repository.project_root(project)?;
    let mut config = repository.read(&root)?.ok_or("vault_not_linked: Vincula el Vault primero.")?;
    config.location = link_vault::same_repo_location(&config.location)?;
    LocalFs.validate_vault_directory(&root, &config.location)?;
    Ok((root, config))
}

pub fn feed_preview(projects: &ProjectConfigService, project: &str) -> Result<FeedPreview, String> {
    let (root, config) = feed_location(projects, project)?;
    let rules = feed_rules(projects, project)?;
    start_feed::prepare(&Git::default(), &root, &config, &rules)
}

fn feed_rules(projects: &ProjectConfigService, project: &str) -> Result<RulesView, String> {
    read_rules(projects, project)
        .map_err(|error| format!("No se pudieron interpretar las reglas del Vault. {error}"))?
        .ok_or_else(|| "Vincula el Vault primero.".into())
}

pub async fn start_feed(
    projects: &ProjectConfigService,
    chat: &crate::agent_chat::ChatService,
    project: &str,
    agent: &str,
    model: Option<&str>,
    effort: Option<&str>,
    expected: &str,
    confirmed: bool,
) -> Result<RulesChat, String> {
    let (root, config) = feed_location(projects, project)?;
    let rules = feed_rules(projects, project)?;
    let preview = start_feed::prepare(&Git::default(), &root, &config, &rules)?;
    start_feed::confirm(&preview, expected, confirmed)?;
    let scope = start_feed::VaultScope::new(&config);
    let prompt = start_feed::prompt(&root.join(&config.location), &scope, &config, &rules, &preview)?;
    start_feed::open(chat, project, &root, agent, model, effort, prompt).await
}

pub fn list_notes(
    projects: &ProjectConfigService, project: &str, status: Option<NoteStatus>, folder: Option<&Path>,
) -> Result<NoteListing, String> {
    let (root, config) = feed_location(projects, project)?;
    let files = note_files(&root, &config)?;
    let notes = list_notes::execute(
        &files, &root.join(&config.location), &start_feed::VaultScope::new(&config), status, folder,
    )?;
    Ok(NoteListing { workflow: files.0, notes })
}

#[derive(serde::Serialize)]
pub struct NoteListing {
    pub workflow: NoteWorkflow,
    pub notes: Vec<NoteView>,
}

fn note_files(root: &Path, config: &VaultConfig) -> Result<NoteWatcher, String> {
    let rules = rules::current(
        &LocalFs,
        &root.join(&config.location),
        rules::candidates(config.rules_path.clone(), config.location != Path::new(".")),
    )?;
    Ok(NoteWatcher(application::usecases::note_workflow::resolve(&rules)))
}

pub fn read_note(projects: &ProjectConfigService, project: &str, path: &Path) -> Result<String, String> {
    let (root, config) = feed_location(projects, project)?;
    list_notes::read_note(
        &NoteWatcher(NoteWorkflow::default()),
        &root.join(&config.location),
        &start_feed::VaultScope::new(&config),
        path,
    )
}

pub fn approve_notes(
    projects: &ProjectConfigService, project: &str, ids: &[PathBuf], confirm_reviewed: bool,
) -> Result<NoteResult, String> {
    let mut approvals = APPROVALS.lock().map_err(|error| error.to_string())?;
    let (root, config) = feed_location(projects, project)?;
    let vault = root.join(&config.location);
    let files = note_files(&root, &config)?;
    let (result, items) = approve_notes::execute(&files, &vault, &start_feed::VaultScope::new(&config), ids, confirm_reviewed)?;
    if !items.is_empty() {
        approvals.insert((project.into(), vault), items);
    }
    Ok(result)
}

pub fn session_draft_notes(
    projects: &ProjectConfigService, project: &str, paths: &[String],
) -> Result<Vec<(String, PathBuf, bool, String)>, String> {
    let (root, config) = feed_location(projects, project)?;
    let files = note_files(&root, &config)?;
    Ok(application::usecases::session_draft_notes::execute(
        &files, &root.join(&config.location), &start_feed::VaultScope::new(&config), paths,
    ).into_iter().map(|(path, id, reviewed)| (path, id, reviewed, files.0.pending.clone())).collect())
}

pub fn undo_last_approval(projects: &ProjectConfigService, project: &str) -> Result<NoteResult, String> {
    let mut approvals = APPROVALS.lock().map_err(|error| error.to_string())?;
    let (root, config) = feed_location(projects, project)?;
    let vault = root.join(&config.location);
    let files = note_files(&root, &config)?;
    let items = approvals.remove(&(project.into(), vault.clone())).unwrap_or_default();
    Ok(undo_last_approval::execute(&files, &vault, items))
}

pub fn commit_vault(
    projects: &ProjectConfigService, project: &str, message: &str, approved: bool, confirm_pointer: bool,
    token: Option<&str>,
) -> Result<(), String> {
    let _operation = LINK_OPERATION.lock().map_err(|error| error.to_string())?;
    let _approvals = APPROVALS.lock().map_err(|error| error.to_string())?;
    let (root, config) = feed_location(projects, project)?;
    commit_vault::execute(&Git(token), &root, &config, message, approved, confirm_pointer)
}

pub fn vault_is_submodule(projects: &ProjectConfigService, project: &str) -> Result<bool, String> {
    let (root, mut config) = feed_location(projects, project)?;
    link_vault::resolve_submodule(&Git::default(), &root, &mut config)?;
    Ok(config.mode == domain::entities::VaultMode::Submodule)
}

#[cfg(test)]
fn test_note_files() -> impl domain::ports::NoteFiles {
    test_note_files_with(NoteWorkflow::default())
}

#[cfg(test)]
fn test_note_files_with(workflow: NoteWorkflow) -> impl domain::ports::NoteFiles {
    NoteWatcher(workflow)
}

#[cfg(test)]
fn test_feed_git() -> impl domain::ports::FeedRepository + domain::ports::GitPort {
    Git::default()
}

pub fn propose_rules_merge(
    projects: &ProjectConfigService,
    project_id: &str,
) -> Result<RulesMerge, String> {
    let _operation = LINK_OPERATION.lock().map_err(|error| error.to_string())?;
    let root = ProjectVaultConfig(projects).project_root(project_id)?;
    agent_rules_proposal::propose(&LocalSymlink, &root)
}

pub fn link_rule_files(
    projects: &ProjectConfigService,
    project_id: &str,
    expected: &str,
    content: &str,
    approved: bool,
    synchronized: bool,
) -> Result<LinkOutcome, String> {
    let _operation = LINK_OPERATION.lock().map_err(|error| error.to_string())?;
    let root = ProjectVaultConfig(projects).project_root(project_id)?;
    agent_rules::link(&LocalSymlink, &root, &agent_rules_proposal::snapshot(expected)?, content, approved, synchronized)
}

pub fn start_agent_rules_chat(
    chat: &crate::agent_chat::ChatService,
    project_id: &str,
    agent: &str,
    model: Option<&str>,
    proposal: &str,
) -> Result<RulesChat, String> {
    use application::usecases::note_workflow::DECLARATION;
    rules_chat::open(
        chat, project_id, agent, model,
        format!(
            "Ayúdame a ajustar las reglas de lectura y escritura del Vault para los agentes y muéstrame la propuesta. Cuando yo la apruebe en este chat, escríbela tú con tus herramientas de edición. {} Si la propuesta también define las reglas propias del Vault, identifica su archivo y muestra ese cambio por separado para que lo apruebe. {DECLARATION} No escribas nada antes de mi aprobación, no modifiques otros archivos y no hagas commit.\n\nPropuesta actual:\n{proposal}",
            application::usecases::start_rules_chat::AGENT_FILES,
        ),
    )
}

pub fn read_rules(
    projects: &ProjectConfigService,
    project_id: &str,
) -> Result<Option<RulesView>, String> {
    rules::read(&ProjectVaultConfig(projects), &LocalFs, project_id)
}

pub fn save_rules(
    projects: &ProjectConfigService,
    project_id: &str,
    expected: &RulesView,
    content: &str,
    approved: bool,
    confirm_reviewed: bool,
) -> Result<RulesView, String> {
    let _operation = LINK_OPERATION
        .lock()
        .map_err(|_| "No se pudo iniciar el guardado de las reglas.".to_owned())?;
    rules::save(
        &ProjectVaultConfig(projects), &LocalFs, project_id, expected, content,
        approved, confirm_reviewed,
    )
}

pub fn start_rules_chat(
    projects: &ProjectConfigService,
    chat: &crate::agent_chat::ChatService,
    project_id: &str,
    agent: &str,
    model: Option<&str>,
    proposal: &str,
) -> Result<RulesChat, String> {
    let rules = read_rules(projects, project_id)?
        .ok_or("Vincula el Vault antes de definir sus reglas.")?;
    let repository = ProjectVaultConfig(projects);
    let root = repository.project_root(project_id)?;
    let config = repository
        .read(&root)?
        .ok_or("Vincula el Vault antes de definir sus reglas.")?;
    let rules_file = config.location.join(&rules.path);
    rules_chat::execute(
        chat, project_id, agent, model, &rules,
        &rules_file.to_string_lossy(), proposal,
    )
}

pub fn scan_structure(
    projects: &ProjectConfigService,
    project_id: &str,
    location: &Path,
    url: Option<&str>,
    token: Option<&str>,
    emit: impl FnMut(ScanEvent) -> bool,
) -> Result<(), String> {
    scanning::execute(
        &ProjectVaultConfig(projects),
        &Git(token),
        &LocalFs,
        &LocalScanner,
        project_id,
        location,
        url,
        emit,
    )
}

pub fn cancel_scan(id: &str) -> Option<EstructuraDetectada> {
    scanning::cancel_scan(id)
}

pub fn get_saved_structure(
    projects: &ProjectConfigService,
    project_id: &str,
) -> Result<Option<EstructuraDetectada>, String> {
    let repository = ProjectVaultConfig(projects);
    let root = repository.project_root(project_id)?;
    Ok(repository
        .read(&root)?
        .and_then(|config| config.estructura_detectada))
}

pub fn link_recognized_vault(
    projects: &ProjectConfigService,
    project_id: &str,
    repository_url: &str,
    location: &Path,
    summary: EstructuraDetectada,
    draft: bool,
    token: Option<&str>,
) -> Result<(), String> {
    link_vault(
        projects,
        &Git(token),
        project_id,
        LinkSource::Recognized(repository_url, summary, draft),
        location,
    )
}

/// Filters repository-relative feed candidates before reading them.
/// For a root Vault, pass the known Vault-owned files and directories.
pub fn filter_feed_sources(
    projects: &ProjectConfigService,
    project_id: &str,
    mut candidates: Vec<PathBuf>,
    vault_owned_paths: &[PathBuf],
) -> Result<Vec<PathBuf>, String> {
    let repository = ProjectVaultConfig(projects);
    let root = repository.project_root(project_id)?;
    if let Some(config) = repository.read(&root)? {
        candidates.retain(|path| !config.excludes_feed_source(path, vault_owned_paths));
    }
    Ok(candidates)
}

#[cfg(test)]
fn test_git() -> impl domain::ports::GitPort + domain::ports::SubmoduleRemoval {
    Git::default()
}

#[cfg(test)]
fn test_fs() -> impl domain::ports::RulesFiles {
    LocalFs
}

#[cfg(test)]
fn test_template(git: &dyn domain::ports::GitPort) -> impl domain::ports::TemplatePort + '_ {
    KarpathyTemplate(git)
}

#[cfg(test)]
fn test_symlink() -> impl domain::ports::SymlinkPort {
    LocalSymlink
}

#[cfg(test)]
fn test_scanner() -> impl domain::ports::StructureScanner {
    LocalScanner
}

pub fn link_existing_vault(
    projects: &ProjectConfigService,
    project_id: &str,
    repository_url: &str,
    location: &Path,
    token: Option<&str>,
) -> Result<(), String> {
    link_vault(
        projects,
        &Git(token),
        project_id,
        LinkSource::Existing(repository_url),
        location,
    )
}

pub fn link_same_repo_vault(
    projects: &ProjectConfigService,
    project_id: &str,
    location: &Path,
) -> Result<(), String> {
    link_vault(projects, &Git::default(), project_id, LinkSource::SameRepo, location)
}

/// Agrega un repositorio recién creado como submódulo y lo inicializa.
pub fn link_new_repository_vault(
    projects: &ProjectConfigService,
    project_id: &str,
    repository_url: &str,
    location: &Path,
    use_template: bool,
    token: Option<&str>,
) -> Result<(), String> {
    let git = Git(token);
    link_vault(
        projects,
        &git,
        project_id,
        LinkSource::NewRepository {
            url: repository_url,
            use_template,
            template: &KarpathyTemplate(&git),
        },
        location,
    )
}

pub fn link_new_vault(
    projects: &ProjectConfigService,
    project_id: &str,
    location: &Path,
    use_template: bool,
) -> Result<(), String> {
    let git = Git::default();
    link_vault(
        projects,
        &git,
        project_id,
        LinkSource::New { use_template, template: &KarpathyTemplate(&git) },
        location,
    )
}

fn link_vault(
    projects: &ProjectConfigService,
    git: &Git<'_>,
    project_id: &str,
    source: LinkSource<'_>,
    location: &Path,
) -> Result<(), String> {
    let _operation = LINK_OPERATION
        .lock()
        .map_err(|_| "No se pudo iniciar la vinculación del Vault.".to_owned())?;
    link_vault::execute(
        &ProjectVaultConfig(projects),
        git,
        &LocalFs,
        project_id,
        source,
        location,
    )?;
    Ok(())
}
