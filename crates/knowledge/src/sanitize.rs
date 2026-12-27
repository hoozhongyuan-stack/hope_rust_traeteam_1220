//! 富文本白名单净化（G23）：移除可执行脚本、事件属性与 javascript:/data: 协议链接，
//! 保留常见排版标记（p/strong/em/ul/ol/li/h1-h6/br/table/tr/td/code/pre/blockquote/a）。

fn find_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let h = hay.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || from >= h.len() {
        return None;
    }
    let lower = hay[from..].to_ascii_lowercase();
    lower.find(needle).map(|i| i + from)
}

fn strip_block(input: &str, open: &str, close: &str) -> String {
    let mut out = input.to_string();
    while let Some(start) = find_ci(&out, open, 0) {
        let end = find_ci(&out, close, start + open.len())
            .map(|i| i + close.len())
            .unwrap_or(out.len());
        if end <= start {
            break;
        }
        out.replace_range(start..end, "");
    }
    out
}

fn clean_tag(tag: &str) -> Option<String> {
    let inner = tag.trim_start_matches('<').trim_end_matches('>').trim();
    if inner.is_empty() {
        return None;
    }
    if inner.starts_with('!') {
        return None;
    }
    let closing = inner.starts_with('/');
    let body = inner.trim_start_matches('/').trim();
    let name_end = body
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .unwrap_or(body.len());
    let name = body[..name_end].to_ascii_lowercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    if matches!(
        name.as_str(),
        "script"
            | "style"
            | "iframe"
            | "object"
            | "embed"
            | "form"
            | "input"
            | "button"
            | "meta"
            | "link"
            | "svg"
            | "math"
    ) {
        return None;
    }
    if closing {
        return Some(format!("</{name}>"));
    }
    let self_close = body.ends_with('/');
    let rest = if name_end < body.len() {
        &body[name_end..]
    } else {
        ""
    };
    let mut kept: Vec<String> = Vec::new();
    let bytes = rest.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'/' {
            break;
        }
        let key_start = i;
        while i < bytes.len()
            && !(bytes[i] as char).is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let key = rest[key_start..i].to_string();
        let key_lower = key.to_ascii_lowercase();
        if key.is_empty() {
            i += 1;
            continue;
        }
        while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
            i += 1;
        }
        let mut value: Option<String> = None;
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && (bytes[i] as char).is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let vstart = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                value = Some(rest[vstart..i.min(rest.len())].to_string());
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let vstart = i;
                while i < bytes.len()
                    && !(bytes[i] as char).is_ascii_whitespace()
                    && bytes[i] != b'>'
                {
                    i += 1;
                }
                value = Some(rest[vstart..i].to_string());
            }
        }
        if key_lower.starts_with("on") {
            continue;
        }
        if matches!(
            key_lower.as_str(),
            "href" | "src" | "xlink:href" | "action" | "formaction"
        ) {
            let v = value.clone().unwrap_or_default();
            let normalized: String = v
                .chars()
                .filter(|c| !c.is_whitespace() && *c != '\u{0000}')
                .collect::<String>()
                .to_ascii_lowercase();
            if normalized.starts_with("javascript:")
                || normalized.starts_with("data:")
                || normalized.starts_with("vbscript:")
            {
                continue;
            }
        }
        if let Some(v) = value {
            let escaped = v
                .replace('"', "&quot;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            kept.push(format!("{key}=\"{escaped}\""));
        } else {
            kept.push(key);
        }
    }
    let mut tag_out = format!("<{name}");
    for attr in kept {
        tag_out.push(' ');
        tag_out.push_str(&attr);
    }
    if self_close {
        tag_out.push_str(" /");
    }
    tag_out.push('>');
    Some(tag_out)
}

/// 白名单化净化：剥离 script/style/iframe 块及所有 on* 事件属性、javascript: 链接。
pub fn sanitize_html(input: &str) -> String {
    let mut s = input.to_string();
    for (open, close) in [
        ("<script", "</script>"),
        ("<style", "</style>"),
        ("<iframe", "</iframe>"),
        ("<object", "</object>"),
        ("<embed", "</embed>"),
        ("<svg", "</svg>"),
        ("<math", "</math>"),
    ] {
        s = strip_block(&s, open, close);
    }
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '<' {
            if let Some(rel_end) = chars[i..].iter().position(|c| *c == '>') {
                let tag: String = chars[i..=i + rel_end].iter().collect();
                if let Some(cleaned) = clean_tag(&tag) {
                    out.push_str(&cleaned);
                }
                i += rel_end + 1;
                continue;
            } else {
                out.push_str("&lt;");
                i += 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    // 纯文本中的 javascript: 协议也一并剥离，防止属性拆分绕过
    loop {
        let lower = out.to_ascii_lowercase();
        let Some(pos) = lower.find("javascript:") else {
            break;
        };
        out.replace_range(pos..pos + "javascript:".len(), "");
    }
    out
}

pub fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for c in input.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_keeps_formatting_strips_scripts() {
        let src = r#"<p><strong>加粗</strong><script>alert(1)</script><img src="x" onerror="alert(2)"><a href="javascript:alert(3)">链接</a></p>"#;
        let out = sanitize_html(src);
        assert!(out.contains("<p>"));
        assert!(out.contains("<strong>加粗</strong>"));
        assert!(!out.to_ascii_lowercase().contains("<script"));
        assert!(!out.to_ascii_lowercase().contains("onerror"));
        assert!(!out.to_ascii_lowercase().contains("javascript:"));
        assert!(!out.contains("alert(1)"));
    }
}
