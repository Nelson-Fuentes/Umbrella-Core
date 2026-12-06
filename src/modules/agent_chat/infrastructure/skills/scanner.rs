use std::{fs, io::{Read, BufRead, BufReader}, path::{Path, PathBuf}};
use directories::BaseDirs;
use super::super::super::domain::{entities::AgentKind, ports::{Skill, SkillCatalog, SkillLevel}};

pub struct SkillScanner;
const MAX_SKILL: u64 = 64 * 1024;

fn local_root(base: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = base.to_path_buf();
    for component in Path::new(relative).components() {
        path.push(component);
        if !fs::symlink_metadata(&path).ok()?.is_dir() { return None; }
    }
    Some(path)
}

fn read_skill(path: &Path, level: SkillLevel, origin_agent: AgentKind) -> Option<Skill> {
    if !fs::symlink_metadata(path).ok()?.is_file() { return None; }
    let mut text = String::new();
    fs::File::open(path).ok()?.take(MAX_SKILL + 1).read_to_string(&mut text).ok()?;
    if text.len() as u64 > MAX_SKILL { return None; }
    let mut lines = BufReader::new(text.as_bytes()).lines().map_while(Result::ok);
    if lines.next()?.trim() != "---" { return None; }
    let (mut name, mut description, mut closed) = (None, None, false);
    for line in lines {
        if line.trim() == "---" { closed = true; break; }
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim().trim_matches(['"', '\'']).trim().to_owned();
        match key { "name" => name = Some(value), "description" => description = Some(value), _ => {} }
    }
    let name = name?;
    if !closed || name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) { return None; }
    Some(Skill { name, description: description.unwrap_or_default(), level, origin_agent,
        path: path.to_owned(), instructions: text })
}

fn scan_roots(project: &Path, home: Option<&Path>) -> Vec<Skill> {
    let mut skills = Vec::new();
    for (base, level) in [(Some(project), SkillLevel::Project), (home, SkillLevel::User)] {
        let Some(base) = base else { continue };
        for (relative, agent) in [
            (".claude/skills", AgentKind::ClaudeCode), (".codex/skills", AgentKind::Codex),
            (".agents/skills", AgentKind::Codex), (".agent/skills", AgentKind::Antigravity),
        ] {
            let Some(root) = local_root(base, relative) else { continue };
            let Ok(entries) = fs::read_dir(root) else { continue };
            let mut dirs: Vec<_> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
            dirs.sort();
            skills.extend(dirs.into_iter().filter_map(|dir| read_skill(&dir.join("SKILL.md"), level, agent)));
        }
    }
    skills
}

impl SkillCatalog for SkillScanner {
    fn scan(&self, project: &Path) -> Vec<Skill> {
        let dirs = BaseDirs::new();
        scan_roots(project, dirs.as_ref().map(|d| d.home_dir()))
    }
}
