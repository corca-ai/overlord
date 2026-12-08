fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..70).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return Some(value);
        }
    }
    None
}

fn wire_length(wire_type: u64, bytes: &mut &[u8]) -> Option<Option<usize>> {
    match wire_type {
        0 => {
            varint(bytes)?;
            Some(None)
        }
        1 => Some(Some(8)),
        2 => Some(Some(usize::try_from(varint(bytes)?).ok()?)),
        5 => Some(Some(4)),
        _ => None,
    }
}

/// Bounded protobuf wire reader: skip unknown fields without recursively searching
/// their contents, and reject invalid lengths, unsupported groups and overflows.
pub(super) fn byte_fields(mut bytes: &[u8], number: u64) -> Option<Vec<&[u8]>> {
    let mut result = Vec::new();
    let mut fields = 0;
    while !bytes.is_empty() {
        fields += 1;
        if fields > 4096 {
            return None;
        }
        let key = varint(&mut bytes)?;
        let field = key >> 3;
        if field == 0 || field > 536_870_911 {
            return None;
        }
        let Some(length) = wire_length(key & 7, &mut bytes)? else {
            continue;
        };
        if length > bytes.len() {
            return None;
        }
        let (value, rest) = bytes.split_at(length);
        bytes = rest;
        if key & 7 == 2 && field == number {
            result.push(value);
        }
    }
    Some(result)
}

pub(super) fn request_text(payload: &[u8]) -> Option<String> {
    let input = *byte_fields(payload, 19)?.last()?;
    let plain = byte_fields(input, 2)?;
    if let Some(plain) = plain.last() {
        if let Some(text) = crate::file_state::request_prefix(std::str::from_utf8(plain).ok()?) {
            return Some(text);
        }
    }
    let mut parts = Vec::new();
    for part in byte_fields(input, 3)? {
        if let Some(text) = byte_fields(part, 1)?.last() {
            parts.push(std::str::from_utf8(text).ok()?);
        }
    }
    crate::file_state::request_prefix(&parts.join("\n"))
}
