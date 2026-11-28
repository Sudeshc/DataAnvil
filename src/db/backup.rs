// Copyright (c) 2026 Sudesh
// SPDX-License-Identifier: MIT

//! Database Backup (SQL Dump / JSON Archive), Restore Script Runner, and smart SQL splitter.

/// Splits a multi-statement SQL script into executable statements, respecting
/// single/double quoted strings, `--` line comments, `/* ... */` block comments,
/// and PostgreSQL `$$ ... $$` dollar-quoted bodies.
pub fn split_sql_statements(script: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = script.chars().collect();
    let len = chars.len();
    let mut i = 0usize;

    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut dollar_tag: Option<String> = None;

    while i < len {
        let ch = chars[i];
        let next = chars.get(i + 1).copied();

        if in_line_comment {
            current.push(ch);
            if ch == '\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            current.push(ch);
            if ch == '*' && next == Some('/') {
                current.push('/');
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(ref tag) = dollar_tag.clone() {
            if ch == '$' {
                let remaining: String = chars[i..].iter().take(tag.len()).collect();
                if remaining == *tag {
                    current.push_str(tag);
                    i += tag.len();
                    dollar_tag = None;
                    continue;
                }
            }
            current.push(ch);
            i += 1;
            continue;
        }
        if in_single {
            current.push(ch);
            if ch == '\'' {
                if next == Some('\'') {
                    current.push('\'');
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            current.push(ch);
            if ch == '"' {
                if next == Some('"') {
                    current.push('"');
                    i += 2;
                    continue;
                }
                in_double = false;
            }
            i += 1;
            continue;
        }

        // Start of comment / string / dollar-quote
        if ch == '-' && next == Some('-') {
            current.push('-');
            current.push('-');
            in_line_comment = true;
            i += 2;
            continue;
        }
        if ch == '/' && next == Some('*') {
            current.push('/');
            current.push('*');
            in_block_comment = true;
            i += 2;
            continue;
        }
        if ch == '\'' {
            in_single = true;
            current.push(ch);
            i += 1;
            continue;
        }
        if ch == '"' {
            in_double = true;
            current.push(ch);
            i += 1;
            continue;
        }
        if ch == '$' {
            // Check for `$$` or `$tag$`
            let mut j = i + 1;
            while j < len && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            if j < len && chars[j] == '$' {
                let tag: String = chars[i..=j].iter().collect();
                current.push_str(&tag);
                dollar_tag = Some(tag);
                i = j + 1;
                continue;
            }
        }

        if ch == ';' {
            let trimmed = strip_leading_comments(&current);
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            current.clear();
            i += 1;
            continue;
        }

        current.push(ch);
        i += 1;
    }

    let tail = strip_leading_comments(&current);
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

fn strip_leading_comments(s: &str) -> &str {
    let mut rest = s.trim();
    loop {
        if let Some(after) = rest.strip_prefix("--") {
            if let Some(nl) = after.find('\n') {
                rest = after[nl + 1..].trim();
                continue;
            } else {
                return "";
            }
        }
        if let Some(after) = rest.strip_prefix("/*") {
            if let Some(end) = after.find("*/") {
                rest = after[end + 2..].trim();
                continue;
            } else {
                return "";
            }
        }
        break;
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_multi_statement_sql_preserving_strings_comments_and_dollar_quotes() {
        let sql = r#"
            -- header comment; not a split
            CREATE TABLE t (id INT, note TEXT);
            INSERT INTO t VALUES (1, 'hello; world');
            CREATE FUNCTION f() RETURNS void AS $$
            BEGIN
                PERFORM 1;
            END;
            $$ LANGUAGE plpgsql;
            SELECT * FROM t;
        "#;
        let parts = split_sql_statements(sql);
        assert_eq!(parts.len(), 4);
        assert!(parts[0].starts_with("CREATE TABLE t"));
        assert!(parts[1].contains("'hello; world'"));
        assert!(parts[2].contains("PERFORM 1;"));
        assert_eq!(parts[3], "SELECT * FROM t");
    }
}
