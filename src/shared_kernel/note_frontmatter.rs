use std::{io, ops::Range};

use serde_yaml::Mapping;

pub(crate) fn header_range(text: &str) -> io::Result<Option<Range<usize>>> {
    let mut lines = text.split_inclusive('\n');
    let Some(opening) = lines.next() else {
        return Ok(None);
    };
    if opening.trim_start_matches('\u{feff}').trim_end_matches(['\r', '\n']) != "---" {
        return Ok(None);
    }
    let mut end = opening.len();
    for line in lines {
        if matches!(line.trim_end_matches(['\r', '\n']), "---" | "...") {
            return Ok(Some(opening.len()..end));
        }
        end += line.len();
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "Frontmatter sin cierre",
    ))
}

pub(crate) fn fields(text: &str) -> io::Result<Mapping> {
    header_range(text)?
        .map(|range| serde_yaml::from_str::<Option<Mapping>>(&text[range]))
        .transpose()
        .map(|fields| fields.flatten().unwrap_or_default())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
