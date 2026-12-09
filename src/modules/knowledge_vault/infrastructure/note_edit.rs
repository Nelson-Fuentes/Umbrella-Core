use std::{mem::MaybeUninit, ops::Range, slice};

use unsafe_libyaml as yaml;

use crate::shared_kernel::note_frontmatter::{fields, header_range};

pub(super) fn with_status(content: &str, key: &str, status: &str) -> Result<String, String> {
    let header = header_range(content)
        .map_err(|error| error.to_string())?
        .ok_or("Frontmatter ausente")?;
    let mut expected = fields(content).map_err(|error| error.to_string())?;
    let value = expected.get_mut(key).ok_or("Campo de estado ausente")?;
    *value = status.into();
    let source = &content[header.clone()];
    let span = status_span(source, key)?.ok_or("No se encontró el valor del campo de estado.")?;
    let range = header.start + span.start..header.start + span.end;
    let previous = &content[range.clone()];
    let end = previous.trim_end_matches(['\r', '\n']).len();
    let quoted = serde_json::to_string(status).map_err(|error| error.to_string())?;
    let styled = match previous.as_bytes().first() {
        Some(b'\'') if !status.contains(['\r', '\n']) => format!("'{}'", status.replace('\'', "''")),
        Some(b'"') => quoted.clone(),
        _ => status.to_owned(),
    };
    for value in [styled, quoted] {
        let mut output = content.to_owned();
        output.replace_range(range.clone(), &format!("{value}{}", &previous[end..]));
        if fields(&output).is_ok_and(|actual| actual == expected) {
            return Ok(output);
        }
    }
    Err("No se pudo cambiar el estado conservando el frontmatter.".into())
}

fn status_span(source: &str, field: &str) -> Result<Option<Range<usize>>, String> {
    let mut parser = MaybeUninit::<yaml::yaml_parser_t>::uninit();
    let mut document = MaybeUninit::<yaml::yaml_document_t>::uninit();
    let parser = parser.as_mut_ptr();
    let document = document.as_mut_ptr();
    // libyaml borrows source until the parser is deleted. Node pointers belong
    // to the loaded document and only their byte offsets leave this block.
    unsafe {
        if yaml::yaml_parser_initialize(parser).fail {
            return Err("No se pudo iniciar el lector YAML.".into());
        }
        yaml::yaml_parser_set_input_string(parser, source.as_ptr(), source.len() as u64);
        let loaded = yaml::yaml_parser_load(parser, document);
        yaml::yaml_parser_delete(parser);
        if loaded.fail {
            return Err("No se pudo leer el frontmatter.".into());
        }
        let mut span = None;
        let root = yaml::yaml_document_get_root_node(document);
        if let Some(root) = root.as_ref().filter(|node| node.type_ == yaml::YAML_MAPPING_NODE) {
            let pairs = root.data.mapping.pairs;
            let pairs = slice::from_raw_parts(pairs.start, pairs.top.offset_from(pairs.start) as usize);
            for pair in pairs {
                let key = &*yaml::yaml_document_get_node(document, pair.key);
                if key.type_ != yaml::YAML_SCALAR_NODE {
                    continue;
                }
                let scalar = key.data.scalar;
                let name = slice::from_raw_parts(scalar.value, scalar.length as usize);
                if field.as_bytes() == name {
                    let value = &*yaml::yaml_document_get_node(document, pair.value);
                    if value.start_mark.index >= key.end_mark.index {
                        span = Some(value.start_mark.index as usize..value.end_mark.index as usize);
                    }
                    break;
                }
            }
        }
        yaml::yaml_document_delete(document);
        Ok(span)
    }
}
