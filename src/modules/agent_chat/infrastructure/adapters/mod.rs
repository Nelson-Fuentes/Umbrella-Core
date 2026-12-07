pub(crate) mod antigravity;
pub(crate) mod claude_code;
pub(crate) mod codex;
#[cfg(test)]
mod permissions_tests;
fn version_banner(line: &str) -> bool {
    line.split_whitespace().any(|word| {
        let version = word.trim_start_matches('v').split(['-', '+']).next().unwrap_or("");
        let parts = version.split('.');
        parts.clone().count() == 3
            && parts.into_iter().all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    })
}
