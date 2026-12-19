//! `OpenUI` 1.0 source preprocessing: `]]>openui:` wire framing, markdown code
//! fence extraction, comment stripping, streaming `auto_close`, and
//! multi-line statement splitting (§1.2, §1.4, §4.2).

use alloc::{string::String, vec::Vec};

/// Strips optional `OpenUI` wire/storage framing markers (`]]>openui:content`,
/// `]]>openui:context`, `]]>openui:end`) per spec §4 and returns only the
/// content section.
#[must_use]
pub fn strip_message_framing(input: &str) -> String {
    if !input.contains("]]>openui:") {
        return String::from(input);
    }
    let mut out = String::new();
    let mut in_content = true;
    let mut saw_marker = false;
    for line in input.split('\n') {
        let trimmed = line.trim_end_matches('\r');
        if let Some(rest) = trimmed.strip_prefix("]]>openui:") {
            saw_marker = true;
            let section = rest.split(['?', ' ', '\t']).next().unwrap_or("");
            in_content = section == "content";
            continue;
        }
        if in_content {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
        }
    }
    if saw_marker {
        out
    } else {
        String::from(input)
    }
}

/// Prepares raw model text per spec §1.2: framing strip, markdown fence
/// extraction, comment stripping, and trimming.
#[must_use]
pub fn prepare_source(input: &str) -> String {
    let unframed = strip_message_framing(input);
    let extracted = extract_fences(&unframed);
    let uncommented = strip_comments(&extracted);
    String::from(uncommented.trim())
}

/// Extracts `OpenUI` Lang code from markdown code fences per spec §1.2.
#[must_use]
pub fn extract_fences(input: &str) -> String {
    if !input.contains("```") {
        return String::from(input);
    }

    let mut blocks: Vec<(String, Vec<String>)> = Vec::new();
    let mut outside: Vec<String> = Vec::new();
    let mut in_block = false;
    let mut current_tag = String::new();
    let mut current_lines: Vec<String> = Vec::new();
    let mut in_double_str = false;

    for raw_line in input.split('\n') {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim_start();

        if !in_double_str
            && let Some(after_ticks) = trimmed.strip_prefix("```")
            && !after_ticks.contains("```")
        {
            if in_block {
                blocks.push((
                    core::mem::take(&mut current_tag),
                    core::mem::take(&mut current_lines),
                ));
                in_block = false;
            } else {
                in_block = true;
                let (tag, inline_code) = split_fence_header(after_ticks.trim_start());
                current_tag = tag;
                if !inline_code.is_empty() {
                    update_double_quote_state(&inline_code, &mut in_double_str);
                    current_lines.push(inline_code);
                }
            }
            continue;
        }

        if in_block {
            update_double_quote_state(line, &mut in_double_str);
            current_lines.push(String::from(line));
        } else {
            if in_double_str || looks_like_statement_line(line) {
                update_double_quote_state(line, &mut in_double_str);
            }
            outside.push(String::from(line));
        }
    }

    if in_block {
        blocks.push((current_tag, current_lines));
    }

    let program_blocks: Vec<String> = blocks
        .into_iter()
        .filter(|(tag, _)| !tag.eq_ignore_ascii_case("openui-js"))
        .map(|(_, lines)| lines.join("\n"))
        .collect();

    if program_blocks
        .iter()
        .any(|block| first_code_line_starts_statement(block))
    {
        return program_blocks.join("\n");
    }

    let outside_text = outside.join("\n");
    if outside_text.lines().any(looks_like_statement_line) {
        return outside_text;
    }

    if !program_blocks.is_empty() {
        program_blocks.join("\n")
    } else {
        String::from(input)
    }
}

fn split_fence_header(after_trim: &str) -> (String, String) {
    if after_trim.is_empty() {
        return (String::new(), String::new());
    }
    let tag_end = after_trim
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(after_trim.len());
    let head = &after_trim[..tag_end];
    let rest = after_trim[tag_end..].trim_start();
    if rest.starts_with('=') {
        return (String::new(), String::from(after_trim));
    }
    (String::from(head), String::from(rest))
}

fn first_code_line_starts_statement(block: &str) -> bool {
    for line in block.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") || t.starts_with('#') {
            continue;
        }
        return looks_like_statement_line(t);
    }
    false
}

/// Checks whether `line` begins with `ident =` or `$ident =` (and not `==`).
#[must_use]
pub fn looks_like_statement_line(line: &str) -> bool {
    let bytes = line.trim_start().as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let mut i = usize::from(bytes[0] == b'$');
    if i >= bytes.len() || !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
        return false;
    }
    i += 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    i < bytes.len() && bytes[i] == b'=' && bytes.get(i + 1) != Some(&b'=')
}

fn update_double_quote_state(line: &str, in_double_str: &mut bool) {
    let mut esc = false;
    for c in line.chars() {
        if esc {
            esc = false;
            continue;
        }
        if *in_double_str {
            if c == '\\' {
                esc = true;
            } else if c == '"' {
                *in_double_str = false;
            }
        } else if c == '"' {
            *in_double_str = true;
        }
    }
}

/// Strips `//` and `#` line comments outside single- and double-quoted strings (§1.2).
#[must_use]
pub fn strip_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut in_str: Option<char> = None;
    let mut esc = false;

    while i < chars.len() {
        let c = chars[i];
        if let Some(quote) = in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == quote {
                in_str = None;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            in_str = Some(c);
            out.push(c);
            i += 1;
            continue;
        }
        if c == '#' || (c == '/' && chars.get(i + 1) == Some(&'/')) {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Replaces unknown punctuation outside string literals (e.g. `;`) with spaces
/// so forgiving `OpenUI` §1.3 lexing skips stray characters without failing.
#[must_use]
pub fn sanitize_unknown_chars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_str: Option<char> = None;
    let mut esc = false;

    for c in input.chars() {
        if let Some(q) = in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == q {
                in_str = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            in_str = Some(c);
            out.push(c);
        } else if c.is_ascii_alphanumeric()
            || matches!(
                c,
                '_' | '$'
                    | '@'
                    | '='
                    | '!'
                    | '>'
                    | '<'
                    | '+'
                    | '-'
                    | '*'
                    | '/'
                    | '%'
                    | '&'
                    | '|'
                    | '?'
                    | ':'
                    | '.'
                    | ','
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | ' '
                    | '\t'
                    | '\r'
                    | '\n'
            )
        {
            out.push(c);
        } else {
            out.push(' ');
        }
    }
    out
}

/// Implicitly closes unterminated strings and unclosed `()`, `[]`, `{}` brackets
/// for streaming input (§4.2). Returns `(closed_text, was_incomplete)`.
#[must_use]
pub fn auto_close(input: &str) -> (String, bool) {
    let mut stack: Vec<char> = Vec::new();
    let mut in_str: Option<char> = None;
    let mut esc = false;

    for c in input.chars() {
        if esc {
            esc = false;
            continue;
        }
        if let Some(quote) = in_str {
            if c == '\\' {
                esc = true;
            } else if c == quote {
                in_str = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => in_str = Some(c),
            '(' | '[' | '{' => stack.push(c),
            ')' if stack.last() == Some(&'(') => {
                stack.pop();
            }
            ']' if stack.last() == Some(&'[') => {
                stack.pop();
            }
            '}' if stack.last() == Some(&'{') => {
                stack.pop();
            }
            _ => {}
        }
    }

    if in_str.is_none() && stack.is_empty() {
        return (String::from(input), false);
    }

    let mut out = String::with_capacity(input.len() + stack.len() + 2);
    out.push_str(input);
    if let Some(quote) = in_str {
        if esc {
            out.push('\\');
        }
        out.push(quote);
    }
    for open in stack.into_iter().rev() {
        out.push(match open {
            '(' => ')',
            '[' => ']',
            _ => '}',
        });
    }
    (out, true)
}

/// Splits prepared `OpenUI` source text into individual statement strings,
/// obeying bracket depth, raw string newlines, and multi-line ternary rules (§1.4).
#[must_use]
pub fn split_statement_sources(prepared: &str) -> Vec<String> {
    if prepared.is_empty() {
        return Vec::new();
    }
    let lines: Vec<&str> = prepared.split('\n').collect();
    let mut out = Vec::new();
    let mut current = String::new();
    let mut depth: i32 = 0;
    let mut in_str: Option<char> = None;
    let mut esc = false;
    let mut open_ternaries: i32 = 0;
    let mut awaiting_else_operand = false;

    for (idx, line) in lines.iter().enumerate() {
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(line);

        for c in line.chars() {
            if esc {
                esc = false;
                continue;
            }
            if let Some(q) = in_str {
                if c == '\\' {
                    esc = true;
                } else if c == q {
                    in_str = None;
                }
                continue;
            }
            match c {
                '"' | '\'' => {
                    in_str = Some(c);
                    if awaiting_else_operand && depth == 0 {
                        awaiting_else_operand = false;
                    }
                }
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth = (depth - 1).max(0);
                    if awaiting_else_operand && depth == 0 {
                        awaiting_else_operand = false;
                    }
                }
                '?' if depth == 0 => {
                    open_ternaries += 1;
                    awaiting_else_operand = false;
                }
                ':' if depth == 0 && open_ternaries > 0 => {
                    open_ternaries -= 1;
                    awaiting_else_operand = true;
                }
                ' ' | '\t' | '\r' => {}
                _ if awaiting_else_operand && depth == 0 => awaiting_else_operand = false,
                _ => {}
            }
        }

        let next_continues = lines.get(idx + 1).is_some_and(|next| {
            let t = next.trim_start();
            t.starts_with('?') || t.starts_with(':')
        });
        if !(in_str.is_some()
            || depth > 0
            || open_ternaries > 0
            || awaiting_else_operand
            || next_continues)
        {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                out.push(String::from(trimmed));
            }
            current.clear();
        }
    }

    let tail = current.trim();
    if !tail.is_empty() {
        out.push(String::from(tail));
    }
    out
}
