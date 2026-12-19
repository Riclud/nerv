//! JSON text from the engine's WTF-8 bytes. A JS string may hold a lone
//! surrogate, which QuickJS keeps as WTF-8 and a Rust `String` cannot hold at
//! all; escaping it as `JSON.stringify` does keeps such a key distinct from
//! the empty string and from its neighbour.

/// Appends `bytes` (WTF-8, as the engine hands strings over) as a JSON string
/// literal: quotes, backslashes and control characters are escaped, a lone
/// surrogate becomes its `\u` escape as `JSON.stringify` writes it, and only
/// truly invalid bytes are replaced.
pub fn push_json_bytes(bytes: &[u8], out: &mut String) {
    out.push('"');

    let mut index = 0;

    while index < bytes.len() {
        let rest = &bytes[index..];

        match std::str::from_utf8(rest) {
            Ok(text) => {
                push_escaped_chars(text, out);

                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();

                push_escaped_chars(std::str::from_utf8(&rest[..valid]).unwrap_or(""), out);

                index += valid;

                let rest = &bytes[index..];

                if rest.len() >= 3
                    && rest[0] == 0xED
                    && (0xA0..=0xBF).contains(&rest[1])
                    && (0x80..=0xBF).contains(&rest[2])
                {
                    let code =
                        0xD000 | ((u32::from(rest[1]) & 0x3F) << 6) | (u32::from(rest[2]) & 0x3F);

                    out.push_str(&format!("\\u{code:04x}"));
                    index += 3;

                    continue;
                }

                out.push('\u{FFFD}');
                index += error.error_len().unwrap_or(rest.len()).max(1);
            }
        }
    }

    out.push('"');
}

/// The JSON string literal for `bytes`.
pub fn json_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 2);

    push_json_bytes(bytes, &mut out);

    out
}

/// The engine's bytes of a string, WTF-8 kept: converting to a Rust `String`
/// would fail on a lone surrogate and lose it.
pub fn wtf8(text: &rquickjs::String<'_>) -> Option<Vec<u8>> {
    let cstring = text.clone().to_cstring().ok()?;

    Some(cstring.as_bytes().to_vec())
}

fn push_escaped_chars(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::json_bytes;

    #[test]
    fn a_lone_surrogate_is_escaped_not_dropped() {
        // "\ud800" as WTF-8: the surrogate's three-byte sequence.
        assert_eq!(json_bytes(&[0xED, 0xA0, 0x80]), "\"\\ud800\"");
    }

    #[test]
    fn text_around_it_stays() {
        assert_eq!(json_bytes(b"a\"\n\xED\xA0\x80b"), "\"a\\\"\\n\\ud800b\"");
    }

    #[test]
    fn a_valid_pair_stays_one_character() {
        assert_eq!(json_bytes("\u{1F600}".as_bytes()), "\"\u{1F600}\"");
    }
}
