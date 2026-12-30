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
            // If `current` is an Oracle PL/SQL block (`DECLARE` / `BEGIN` / `CREATE [OR REPLACE] PROCEDURE|FUNCTION|TRIGGER|PACKAGE`),
            // only split on `;` once `BEGIN`/`CASE`/`LOOP`/`IF` nesting reaches its closing `END;`!
            if !trimmed.is_empty() && is_incomplete_plsql_block(trimmed) {
                current.push(';');
                i += 1;
                continue;
            }
            if !trimmed.is_empty() {
                if crate::db::oracle::is_plsql_block(trimmed) {
                    out.push(format!("{};", trimmed));
                } else {
                    out.push(trimmed.to_string());
                }
            }
            current.clear();
            i += 1;
            continue;
        }

        current.push(ch);
        i += 1;
    }

    let tail = strip_leading_comments(&current);
    if !tail.is_empty() && tail != "/" {
        out.push(tail.to_string());
    }
    out
}

/// Checks whether a PL/SQL block currently being accumulated has not yet closed its outer `END`.
fn is_incomplete_plsql_block(s: &str) -> bool {
    if !crate::db::oracle::is_plsql_block(s) {
        return false;
    }
    // Tokenize uppercase identifier words outside quotes/comments
    let mut words: Vec<String> = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut idx = 0;
    while idx < chars.len() {
        let c = chars[idx];
        if c == '\'' {
            idx += 1;
            while idx < chars.len() {
                if chars[idx] == '\'' {
                    idx += 1;
                    if idx < chars.len() && chars[idx] == '\'' {
                        idx += 1;
                        continue;
                    }
                    break;
                }
                idx += 1;
            }
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = idx;
            while idx < chars.len() && (chars[idx].is_ascii_alphanumeric() || chars[idx] == '_') {
                idx += 1;
            }
            let w: String = chars[start..idx].iter().collect();
            words.push(w.to_ascii_uppercase());
            continue;
        }
        idx += 1;
    }

    let mut depth: i32 = 0;
    let mut seen_begin_or_pkg = false;
    let mut wi = 0;
    while wi < words.len() {
        let w = words[wi].as_str();
        let prev = if wi > 0 { words[wi - 1].as_str() } else { "" };
        if w == "BEGIN" || (w == "PACKAGE" && prev != "END") {
            depth += 1;
            seen_begin_or_pkg = true;
        } else if (w == "IF" || w == "LOOP" || w == "CASE") && prev != "END" {
            depth += 1;
        } else if w == "END" {
            depth -= 1;
        }
        wi += 1;
    }
    !seen_begin_or_pkg || depth > 0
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

        // Oracle PL/SQL blocks with inner semicolons must NOT split mid-block and must retain trailing `;`
        let ora_script = r#"
            BEGIN
                INSERT INTO logs VALUES (1, 'start');
                IF 1 = 1 THEN
                    COMMIT;
                END IF;
            END;
            SELECT * FROM logs;
        "#;
        let ora_parts = split_sql_statements(ora_script);
        assert_eq!(ora_parts.len(), 2);
        assert!(ora_parts[0].starts_with("BEGIN"));
        assert!(ora_parts[0].ends_with("END;"));
        assert_eq!(ora_parts[1], "SELECT * FROM logs");
    }
}
