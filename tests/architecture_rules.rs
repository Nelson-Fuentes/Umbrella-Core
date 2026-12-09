use std::{fs, path::Path};
use syn::{Path as RustPath, UseTree, visit::Visit};

const MODULES: [&str; 6] = [
    "agent_chat",
    "authentication",
    "knowledge_vault",
    "project_config",
    "terminal",
    "workspace",
];

struct Imports<'a> {
    module: &'a str,
    layer: Option<&'a str>,
    violations: Vec<String>,
}

impl Imports<'_> {
    fn check(&mut self, path: &[String]) {
        let contains = |name: &str| path.iter().any(|part| part == name);
        let forbidden = match self.layer {
            Some("domain") => [
                "reqwest",
                "keyring",
                "serde_json",
                "rusqlite",
                "portable_pty",
                "directories",
                "tokio",
                "async_std",
                "url",
                "infrastructure",
                "application",
            ]
            .into_iter()
            .any(contains),
            Some("application") => [
                "infrastructure",
                "reqwest",
                "keyring",
                "rusqlite",
                "portable_pty",
            ]
            .into_iter()
            .any(contains),
            _ => false,
        };
        let cross_module = MODULES
            .iter()
            .any(|&module| module != self.module && contains(module))
            && ["domain", "application", "infrastructure"]
                .into_iter()
                .any(contains);
        if forbidden || cross_module {
            self.violations.push(path.join("::"));
        }
    }

    fn check_use(&mut self, tree: &UseTree, mut prefix: Vec<String>) {
        match tree {
            UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.check_use(&path.tree, prefix);
            }
            UseTree::Name(name) => {
                prefix.push(name.ident.to_string());
                self.check(&prefix);
            }
            UseTree::Rename(rename) => {
                prefix.push(rename.ident.to_string());
                self.check(&prefix);
            }
            UseTree::Glob(_) => self.check(&prefix),
            UseTree::Group(group) => {
                for tree in &group.items {
                    self.check_use(tree, prefix.clone());
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for Imports<'_> {
    fn visit_use_tree(&mut self, tree: &'ast UseTree) {
        self.check_use(tree, Vec::new());
    }

    fn visit_path(&mut self, path: &'ast RustPath) {
        let segments: Vec<_> = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        self.check(&segments);
        syn::visit::visit_path(self, path);
    }
}

fn scan(path: &Path, module_root: &Path, module: &str, violations: &mut Vec<String>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            scan(&entry.unwrap().path(), module_root, module, violations);
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        let relative = path.strip_prefix(module_root).unwrap();
        let layer = relative
            .components()
            .next()
            .and_then(|part| part.as_os_str().to_str());
        let source = fs::read_to_string(path).unwrap();
        let file =
            syn::parse_file(&source).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut imports = Imports {
            module,
            layer,
            violations: Vec::new(),
        };
        imports.visit_file(&file);
        violations.extend(
            imports
                .violations
                .into_iter()
                .map(|import| format!("{}: {import}", path.display())),
        );
    }
}

#[test]
fn module_dependencies_point_inward() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/modules");
    let mut violations = Vec::new();
    for module in MODULES {
        let module_root = root.join(module);
        scan(&module_root, &module_root, module, &mut violations);
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}
