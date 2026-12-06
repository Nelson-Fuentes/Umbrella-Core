use super::super::TerminalService;
use std::io;

fn paste_bytes(text: &str, bracketed: bool, confirmed_multiline: bool) -> io::Result<String> {
    let cleaned: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter_map(|c| match c {
            '\n' => Some('\n'),
            '\t' => Some(if bracketed { '\t' } else { ' ' }),
            c if !c.is_control() => Some(c),
            _ => None,
        })
        .collect();
    let command = cleaned.trim_end_matches('\n');
    if command.contains('\n') && !(bracketed && confirmed_multiline) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "multiline_paste_unconfirmed",
        ));
    }
    if command.trim().is_empty() {
        return Ok(String::new());
    }
    Ok(if bracketed {
        format!("\x1b[200~{command}\x1b[201~")
    } else {
        command.into()
    })
}

impl TerminalService {
    pub fn paste_command(
        &self,
        project: &str,
        id: &str,
        text: &str,
        bracketed: bool,
        confirmed_multiline: bool,
    ) -> io::Result<()> {
        let bytes = paste_bytes(text, bracketed, confirmed_multiline)?;
        self.write(project, id, bytes.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strips_control_bytes_and_newlines_that_would_submit() {
        assert_eq!(
            paste_bytes("a\x1b\x03\r\n", true, false).unwrap(),
            "\x1b[200~a\x1b[201~"
        );
        assert_eq!(
            paste_bytes("echo test\n", false, false).unwrap(),
            "echo test"
        );
        assert!(paste_bytes("one\ntwo", false, true).is_err());
        assert!(paste_bytes("one\ntwo", true, false).is_err());
        assert_eq!(
            paste_bytes("one\ntwo\n", true, true).unwrap(),
            "\x1b[200~one\ntwo\x1b[201~"
        );
        assert_eq!(
            paste_bytes("printf '\ta'\n", true, false).unwrap(),
            "\x1b[200~printf '\ta'\x1b[201~"
        );
        assert_eq!(
            paste_bytes("printf '\ta'\n", false, false).unwrap(),
            "printf ' a'"
        );
    }
}
