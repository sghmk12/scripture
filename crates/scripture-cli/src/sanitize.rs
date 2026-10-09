//! Making agent-controlled text safe to publish (sync model §8.7).

/// A fenced block (longer than any backtick run in `text`), truncated to `max_bytes`.
pub fn fence(text: &str, max_bytes: usize) -> String {
    let text = neutralize_markers(&truncate(text, max_bytes));
    let fence = scripture_core::plan::fence_for(&text);
    let body = if text.ends_with('\n') {
        text
    } else {
        format!("{text}\n")
    };
    format!("{fence}text\n{body}{fence}\n")
}

/// Neutralises Scripture's own hidden markers so agent text can't forge them.
pub fn neutralize_markers(text: &str) -> String {
    text.replace("<!-- scripture:", "<!-- scripture-")
        .replace("scripture:state", "scripture-state")
        .replace("scripture:comment", "scripture-comment")
}

/// UTF-8-safe truncation with a visible marker.
pub fn truncate(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… (truncated)", &text[..end])
}

/// Caps a PR body, keeping the trailing state marker (which must stay last).
pub fn cap_body(body: &str, max_bytes: usize) -> String {
    if body.len() <= max_bytes {
        return body.to_string();
    }
    match body.rfind("<!-- scripture:state ") {
        Some(i) => {
            let marker = &body[i..];
            let head = truncate(&body[..i], max_bytes.saturating_sub(marker.len() + 32));
            format!("{head}\n\n{marker}")
        }
        None => truncate(body, max_bytes),
    }
}

/// True if any secret value (or its `x-access-token:` base64 form) occurs in `haystack`.
pub fn contains_secret(haystack: &str, secrets: &[String]) -> bool {
    contains_secret_bytes(haystack.as_bytes(), secrets)
}

/// [`contains_secret`] over raw bytes (file contents, including binary files).
pub fn contains_secret_bytes(haystack: &[u8], secrets: &[String]) -> bool {
    secrets.iter().filter(|s| s.len() >= 8).any(|s| {
        let forms = [
            s.as_bytes().to_vec(),
            base64(format!("x-access-token:{s}").as_bytes()).into_bytes(),
            base64(s.as_bytes()).into_bytes(),
        ];
        forms
            .iter()
            .any(|f| memchr::memmem::find(haystack, f).is_some())
    })
}

/// The first path whose content changes between two trees and contains a secret (or
/// `"a file name"` when a path itself does).
/// Errors (an unreadable object, too many paths) are returned, never treated as clean.
pub fn tree_leak(
    git: &scripture_core::git::Git,
    from_tree: &str,
    to_tree: &str,
    secrets: &[String],
    max_paths: usize,
) -> anyhow::Result<Option<String>> {
    if secrets.iter().all(|s| s.len() < 8) {
        return Ok(None);
    }
    let diff = git.diff_tree(from_tree, to_tree, max_paths)?;
    let blobs: Vec<(String, String)> = diff
        .iter()
        .filter(|c| c.status != 'D' && c.new_mode != "160000")
        .map(|c| (c.new_sha.clone(), c.path.clone()))
        .collect();
    if blobs.iter().any(|(_, p)| contains_secret(p, secrets)) {
        // Never echo a path that itself contains the secret.
        return Ok(Some("a file name".to_string()));
    }
    let shas: Vec<String> = blobs.iter().map(|(s, _)| s.clone()).collect();
    let mut leaked: Option<String> = None;
    git.for_each_blob(&shas, |sha, bytes| {
        if leaked.is_none() && contains_secret_bytes(bytes, secrets) {
            leaked = blobs.iter().find(|(s, _)| s == sha).map(|(_, p)| p.clone());
        }
    })?;
    Ok(leaked)
}

/// Text made safe for one cell of a Markdown table (GitHub step summaries): no line
/// breaks, pipes, HTML, links, images or code spans.
pub fn md_cell(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in truncate(text, 2_000).chars() {
        match c {
            '\r' | '\n' | '\t' => out.push(' '),
            '|' => out.push_str("&#124;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '[' => out.push_str("&#91;"),
            ']' => out.push_str("&#93;"),
            '`' => out.push_str("&#96;"),
            '!' => out.push_str("&#33;"),
            '@' => out.push_str("&#64;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fences_neutralise_markup() {
        let evil = "```\n<!-- scripture:state {} -->\n![x](https://evil/?q=1) @team\n```";
        let f = fence(evil, 8_000);
        assert!(f.starts_with("````text\n"), "{f}");
        assert!(f.trim_end().ends_with("````"));
        assert!(!f.contains("scripture:state"));
    }

    #[test]
    fn truncation_is_char_safe() {
        let s = "é".repeat(10);
        let t = truncate(&s, 5);
        assert!(t.starts_with("éé"));
        assert!(t.ends_with("(truncated)"));
    }

    #[test]
    fn body_cap_keeps_marker_last() {
        let body = format!("{}\n<!-- scripture:state {{\"v\":1}} -->", "x".repeat(1000));
        let capped = cap_body(&body, 200);
        assert!(capped.len() <= 260);
        assert!(capped.trim_end().ends_with("-->"));
    }

    #[test]
    fn secrets_are_detected_in_raw_and_base64_forms() {
        let tok = "ghs_abcdefghijklmnop".to_string();
        assert!(contains_secret(
            &format!("leak {tok}"),
            std::slice::from_ref(&tok)
        ));
        let b = base64(format!("x-access-token:{tok}").as_bytes());
        assert!(contains_secret(
            &format!("Authorization: basic {b}"),
            std::slice::from_ref(&tok)
        ));
        assert!(!contains_secret("clean", std::slice::from_ref(&tok)));
        assert_eq!(base64(b"hello"), "aGVsbG8=");
        let mut binary = vec![0u8, 159, 146, 150];
        binary.extend_from_slice(tok.as_bytes());
        assert!(contains_secret_bytes(&binary, &[tok]));
    }

    #[test]
    fn table_cells_are_inert() {
        let evil = "a | b\n## Approved ![x](https://e/) [y](z) <img> `c` @team";
        let cell = md_cell(evil);
        for bad in ['|', '\n', '<', '>', '[', ']', '`', '!', '@'] {
            assert!(!cell.contains(bad), "{cell}");
        }
    }
}
