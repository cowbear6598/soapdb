//! A statement ends at `;`, at a blank line, or at a `GO` line, except inside
//! `BEGIN … END` / `CASE … END` blocks and in the body of `CREATE PROCEDURE`
//! (and functions, triggers and views), which runs to the next `GO` like it
//! does on the server. Offsets are byte offsets into the script.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    /// An identifier or keyword, unquoted.
    Word,
    Semicolon,
    /// A `GO` batch separator line; the span covers the whole line.
    Go(u32),
    BlankLine,
    /// Anything else that is not whitespace: strings, quoted names, comments, operators.
    Other,
    Comment,
}

#[derive(Debug, Clone)]
struct Token {
    tok: Tok,
    span: Range<usize>,
}

fn is_word_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'@' || b == b'#' || b >= 0x80
}

fn is_word_char(b: u8) -> bool {
    is_word_start(b) || b.is_ascii_digit() || b == b'$'
}

/// `GO` or `GO 5` alone on a line (a trailing `--` comment is allowed).
fn go_line(line: &str) -> Option<u32> {
    let line = line.split("--").next().unwrap_or("").trim();
    let rest = line.get(..2).filter(|g| g.eq_ignore_ascii_case("go")).map(|_| line[2..].trim())?;
    if rest.is_empty() { Some(1) } else { rest.parse().ok().filter(|n| *n > 0) }
}

fn tokenize(text: &str) -> Vec<Token> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line_start = 0;
    let mut line_has_content = false;
    while i < b.len() {
        if i == line_start {
            let end = text[i..].find('\n').map_or(b.len(), |n| i + n);
            if let Some(n) = go_line(&text[i..end]) {
                out.push(Token { tok: Tok::Go(n), span: i..end });
                i = end;
                line_has_content = true;
                continue;
            }
        }
        let c = b[i];
        let start = i;
        match c {
            b'\n' => {
                if !line_has_content {
                    out.push(Token { tok: Tok::BlankLine, span: line_start..i });
                }
                i += 1;
                line_start = i;
                line_has_content = false;
                continue;
            }
            c if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                i = text[i..].find('\n').map_or(b.len(), |n| i + n);
                out.push(Token { tok: Tok::Comment, span: start..i });
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                // T-SQL block comments nest.
                let mut depth = 0;
                while i < b.len() {
                    if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                        depth += 1;
                        i += 2;
                    } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                out.push(Token { tok: Tok::Comment, span: start..i });
            }
            b'\'' | b'"' | b'[' => {
                let close = if c == b'[' { b']' } else { c };
                i += 1;
                while i < b.len() {
                    if b[i] == close {
                        // A doubled closing character is an escaped one.
                        if b.get(i + 1) == Some(&close) {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                out.push(Token { tok: Tok::Other, span: start..i });
            }
            b';' => {
                i += 1;
                out.push(Token { tok: Tok::Semicolon, span: start..i });
            }
            c if is_word_start(c) => {
                while i < b.len() && is_word_char(b[i]) {
                    i += 1;
                }
                // `x.end` is a column, not a keyword.
                let after_dot = text[..start].trim_end().ends_with('.');
                out.push(Token { tok: if after_dot { Tok::Other } else { Tok::Word }, span: start..i });
            }
            _ => {
                i += 1;
                out.push(Token { tok: Tok::Other, span: start..i });
            }
        }
        // Lines inside a multi-line string or comment are content too.
        if text[start..i].contains('\n') {
            line_start = text[..i].rfind('\n').map_or(0, |n| n + 1);
        }
        line_has_content = true;
    }
    if !line_has_content && line_start < b.len() {
        out.push(Token { tok: Tok::BlankLine, span: line_start..b.len() });
    }
    out
}

fn word<'a>(text: &'a str, t: &Token) -> Option<&'a str> {
    (t.tok == Tok::Word).then(|| &text[t.span.clone()])
}

/// The words a statement starts with and where they are, comments skipped.
pub(crate) fn leading_words(text: &str) -> impl Iterator<Item = (&str, Range<usize>)> {
    let toks = tokenize(text).into_iter().filter(|t| !matches!(t.tok, Tok::Comment | Tok::BlankLine));
    toks.map_while(move |t| word(text, &t).map(|w| (w, t.span)))
}

fn is(w: Option<&str>, kw: &str) -> bool {
    w.is_some_and(|w| w.eq_ignore_ascii_case(kw))
}

pub fn statements(text: &str) -> Vec<Range<usize>> {
    let toks = tokenize(text);
    let mut out = Vec::new();
    let mut cur: Option<Range<usize>> = None;
    let mut has_code = false;
    let mut depth = 0u32;
    let mut words: Vec<&str> = Vec::new();
    let mut routine_body = false;

    let flush = |cur: &mut Option<Range<usize>>, has_code: &mut bool, out: &mut Vec<Range<usize>>| {
        if let Some(r) = cur.take()
            && *has_code
        {
            out.push(r);
        }
        *has_code = false;
    };

    for (n, t) in toks.iter().enumerate() {
        match t.tok {
            Tok::Go(_) => {
                flush(&mut cur, &mut has_code, &mut out);
                depth = 0;
                words.clear();
                routine_body = false;
                continue;
            }
            Tok::Semicolon | Tok::BlankLine if depth == 0 && !routine_body => {
                flush(&mut cur, &mut has_code, &mut out);
                words.clear();
                continue;
            }
            Tok::BlankLine => continue,
            _ => {}
        }
        cur = Some(cur.map_or(t.span.clone(), |r| r.start..t.span.end));
        if t.tok == Tok::Comment {
            continue;
        }
        has_code = true;
        let Some(w) = word(text, t) else { continue };
        if words.len() < 4 {
            words.push(w);
            routine_body |= starts_routine(&words);
        }
        if w.eq_ignore_ascii_case("BEGIN") {
            let next = toks[n + 1..].iter().find(|t| t.tok != Tok::Comment && t.tok != Tok::BlankLine);
            let next = next.and_then(|t| word(text, t));
            let tran = ["TRAN", "TRANSACTION", "DISTRIBUTED", "DIALOG", "CONVERSATION"].iter().any(|k| is(next, k));
            if !tran {
                depth += 1;
            }
        } else if w.eq_ignore_ascii_case("CASE") {
            depth += 1;
        } else if w.eq_ignore_ascii_case("END") {
            depth = depth.saturating_sub(1);
        }
    }
    flush(&mut cur, &mut has_code, &mut out);
    out
}

/// `CREATE [OR ALTER] PROC…`, `ALTER FUNCTION` etc.: the body runs to the next `GO`.
fn starts_routine(words: &[&str]) -> bool {
    let mut w = words.iter().map(|w| w.to_ascii_uppercase());
    let first = w.next();
    if !matches!(first.as_deref(), Some("CREATE" | "ALTER")) {
        return false;
    }
    let mut next = w.next();
    if next.as_deref() == Some("OR") {
        w.next(); // ALTER
        next = w.next();
    }
    matches!(next.as_deref(), Some("PROC" | "PROCEDURE" | "FUNCTION" | "TRIGGER" | "VIEW"))
}

/// The statement the caret is in, or right after on the same stretch of
/// non-blank text, or right before.
pub fn statement_at(text: &str, cursor: usize) -> Option<Range<usize>> {
    let all = statements(text);
    if let Some(r) = all.iter().find(|r| r.start <= cursor && cursor <= r.end) {
        return Some(r.clone());
    }
    let gap_ok = |gap: &str| {
        let gap = gap.strip_prefix(';').unwrap_or(gap);
        gap.trim().is_empty() && !gap.contains("\n\n")
    };
    if let Some(r) = all.iter().rev().find(|r| r.end <= cursor)
        && gap_ok(&text[r.end..cursor])
    {
        return Some(r.clone());
    }
    all.into_iter().find(|r| r.start >= cursor && gap_ok(&text[cursor..r.start]))
}

/// A batch to send to the server, with how many times `GO n` repeats it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    pub span: Range<usize>,
    pub repeat: u32,
}

/// Splits on `GO` lines. Batches with nothing but whitespace and comments are skipped.
pub fn batches(text: &str) -> Vec<Batch> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut has_code = false;
    for t in tokenize(text) {
        match t.tok {
            Tok::Go(n) => {
                if has_code {
                    out.push(Batch { span: trim(text, start..t.span.start), repeat: n });
                }
                start = t.span.end;
                has_code = false;
            }
            Tok::Comment | Tok::BlankLine => {}
            _ => has_code = true,
        }
    }
    if has_code {
        out.push(Batch { span: trim(text, start..text.len()), repeat: 1 });
    }
    out
}

fn trim(text: &str, r: Range<usize>) -> Range<usize> {
    let s = &text[r.clone()];
    let lead = s.len() - s.trim_start().len();
    let tail = s.len() - s.trim_end().len();
    r.start + lead..r.end - tail
}

/// Whether the text is one INSERT/UPDATE/DELETE/MERGE that returns no rows,
/// so it can run in a way that reports the affected row count.
pub fn is_plain_dml(text: &str) -> bool {
    let toks = tokenize(text);
    let code: Vec<&Token> = toks.iter().filter(|t| !matches!(t.tok, Tok::Comment | Tok::BlankLine)).collect();
    let Some(first) = code.first().and_then(|t| word(text, t)) else {
        return false;
    };
    let dml = ["INSERT", "UPDATE", "DELETE", "MERGE"].iter().any(|k| first.eq_ignore_ascii_case(k));
    let semis = code.iter().filter(|t| t.tok == Tok::Semicolon).count();
    let ends_with_semi = code.last().is_some_and(|t| t.tok == Tok::Semicolon);
    let single = semis == 0 || (semis == 1 && ends_with_semi);
    // MERGE requires a terminating semicolon; other DML can't contain one mid-statement.
    let output = code.iter().any(|t| is(word(text, t), "OUTPUT"));
    dml && single && !output && statements(text).len() == 1
}

pub fn line_of(text: &str, offset: usize) -> u32 {
    text[..offset.min(text.len())].matches('\n').count() as u32
}

/// CodeMirror positions are UTF-16 code units.
pub fn utf16_to_byte(text: &str, pos: usize) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= pos {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}

pub fn byte_to_utf16(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].encode_utf16().count()
}
