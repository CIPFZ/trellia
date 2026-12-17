// 结构深度不计入注释和引号内的括号，语法正确性由 RON 解码器检查。
use crate::Diagnostic;
pub(super) fn check(input: &str) -> Result<(), Diagnostic> {
    let s = input.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'/' if s.get(i + 1) == Some(&b'/') => {
                while i < s.len() && s[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if s.get(i + 1) == Some(&b'*') => {
                i += 2;
                let mut level = 1;
                while i + 1 < s.len() && level > 0 {
                    if &s[i..i + 2] == b"/*" {
                        level += 1;
                        i += 2;
                    } else if &s[i..i + 2] == b"*/" {
                        level -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
            b'r' if matches!(s.get(i + 1), Some(b'#' | b'"')) => {
                i += 1;
                let start = i;
                while s.get(i) == Some(&b'#') {
                    i += 1;
                }
                if s.get(i) != Some(&b'"') {
                    continue;
                }
                let hashes = &s[start..i];
                i += 1;
                while i < s.len() {
                    if s[i] == b'"' && s[i + 1..].starts_with(hashes) {
                        i += hashes.len() + 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'"' => {
                i += 1;
                while i < s.len() {
                    let c = s[i];
                    i += 1;
                    if c == b'"' {
                        break;
                    }
                    if c == b'\\' {
                        i += 1;
                    }
                }
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                if depth > 48 {
                    return Err(Diagnostic::input("nesting_limit", &input[..i]));
                }
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ => i += 1,
        }
    }
    Ok(())
}
