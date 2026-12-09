use super::*;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, (std::time::SystemTime, Option<Vec<u8>>)> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let metadata = path.metadata().unwrap();
            let contents = if metadata.is_dir() {
                pending.push(path.clone());
                None
            } else {
                Some(fs::read(&path).unwrap())
            };
            files.insert(path, (metadata.modified().unwrap(), contents));
        }
    }
    files
}

#[test]
fn samples_notes_using_the_declared_field_and_values() {
    let root = Fixture::new();
    fs::write(
        root.0.join("REGLAS.md"),
        "---\ncampo_estado: revisión\nvalor_pendiente: borrador\nvalor_aprobado: aprobado\n---\n",
    ).unwrap();
    fs::write(root.0.join("a.md"), "---\nrevisión: borrador\nstatus: approved\n---\n").unwrap();
    fs::write(root.0.join("b.md"), "---\nrevisión: aprobado\nstatus: draft\n---\n").unwrap();
    let summary = scan(&root.0, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(summary.estados.draft, 1);
    assert_eq!(summary.estados.approved, 1);
    assert_eq!(summary.estados.sin_estado, 1);
}

#[test]
fn recognizes_500_notes_in_under_ten_seconds_without_writing() {
    let root = Fixture::new();
    fs::create_dir(root.0.join(".obsidian")).unwrap();
    fs::write(root.0.join(".obsidian/app.json"), "{}").unwrap();
    fs::write(root.0.join("AGENTS.md"), "# Reglas").unwrap();
    for folder in ["Conceptos", "Fuentes"] {
        let directory = root.0.join(folder);
        fs::create_dir(&directory).unwrap();
        for note in 0..249 {
            fs::write(
                directory.join(format!("nota-{note}.md")),
                "---\nstatus: draft\n---\n[[Otra nota]]",
            )
            .unwrap();
        }
    }
    fs::write(
        root.0.join("Inicial.md"),
        "---\nstatus: approved\n---\n[Fuente](Conceptos/nota-0.md)",
    )
    .unwrap();
    let before = snapshot(&root.0);
    let start = std::time::Instant::now();
    let result = scan(&root.0, &AtomicBool::new(false), |_| {}).unwrap();
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
    assert_eq!(result.muestreo.leidas, 500);
    assert_eq!(result.muestreo.total, 500);
    assert_eq!(result.estados.draft, 498);
    assert_eq!(result.estados.approved, 1);
    assert_eq!(result.estados.sin_estado, 1);
    assert_eq!(result.carpetas["Conceptos"], 249);
    assert_eq!(result.reglas_encontradas, [PathBuf::from("AGENTS.md")]);
    assert_eq!(
        result.convencion_enlaces.as_deref(),
        Some("Mixta (Markdown, Wikilinks)")
    );
    assert!(result.es_obsidian_valido);
    assert_eq!(before, snapshot(&root.0));
}

#[test]
fn samples_across_folders_and_cancels_with_partial_counts() {
    let root = Fixture::new();
    let folder = root.0.join("Large");
    fs::create_dir(&folder).unwrap();
    for note in 0..510 {
        fs::write(folder.join(format!("{note}.md")), "Note").unwrap();
    }
    fs::write(root.0.join("Approved.md"), "---\nstatus: approved\n---\n").unwrap();
    let token = AtomicBool::new(false);
    let result = scan(&root.0, &token, |_| {}).unwrap();
    assert_eq!(result.muestreo.total, 511);
    assert_eq!(result.muestreo.leidas, 500);
    assert_eq!(result.estados.approved, 1);

    let partial = scan(&root.0, &token, |summary| {
        if summary.muestreo.leidas > 0 {
            token.store(true, Ordering::Relaxed);
        }
    })
    .unwrap();
    assert_eq!(partial.muestreo.total, 511);
    assert!((1..500).contains(&partial.muestreo.leidas));
}

#[test]
fn describes_empty_and_non_obsidian_vaults() {
    let root = Fixture::new();
    let scan_local = || scan(&root.0, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(scan_local(), EstructuraDetectada::default());
    fs::write(root.0.join(".obsidian"), "Not a directory").unwrap();
    fs::write(root.0.join("Note.md"), "# Note").unwrap();
    let result = scan_local();
    assert!(!result.es_obsidian_valido);
    assert_eq!(result.muestreo.leidas, 1);
}
