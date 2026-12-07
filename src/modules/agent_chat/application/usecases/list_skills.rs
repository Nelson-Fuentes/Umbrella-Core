use std::{collections::BTreeMap, path::Path};
use super::super::ChatService;
use super::super::super::domain::{entities::AgentKind, ports::{Skill, SkillLevel}};

fn priority(skill: &Skill, active: AgentKind) -> (bool, bool, u8) {
    let order = match skill.origin_agent { AgentKind::ClaudeCode => 0, AgentKind::Codex => 1, AgentKind::Antigravity => 2 };
    (skill.level != SkillLevel::Project, skill.origin_agent != active, order)
}

impl ChatService {
    pub fn list_skills(&self, project: &Path, agent: AgentKind) -> Vec<Skill> {
        let mut resolved = BTreeMap::<String, Skill>::new();
        for skill in self.skills.scan(project) {
            if resolved.get(&skill.name).is_none_or(|known| priority(&skill, agent) < priority(known, agent)) {
                resolved.insert(skill.name.clone(), skill);
            }
        }
        resolved.into_values().collect()
    }

    pub(super) fn skill_prompt(&self, project: &Path, agent: AgentKind, text: &str) -> String {
        let Some(name) = text.strip_prefix('/').and_then(|t| t.split_whitespace().next()) else { return text.to_owned() };
        let Some(skill) = self.list_skills(project, agent).into_iter().find(|s| s.name == name) else { return text.to_owned() };
        if skill.origin_agent == agent { return text.to_owned(); }
        let folder = skill.path.parent().unwrap_or(&skill.path);
        format!("El usuario invocó la skill /{name}. Carpeta: {}\n\n{}\n\nMensaje: {text}", folder.display(), skill.instructions)
    }
}
