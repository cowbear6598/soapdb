use std::time::Instant;

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::session::{ResultSet, Session, SessionInfo};
use crate::{Error, Result, script};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Info,
    Error,
}

#[derive(Debug, Serialize)]
pub struct Message {
    pub kind: Kind,
    pub text: String,
    /// Editor line (0-based) an error points at.
    pub line: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct Executed {
    /// The SQL that produced it, for the result tab's tooltip.
    pub sql: String,
    #[serde(flatten)]
    pub set: ResultSet,
}

#[derive(Debug, Serialize, Default)]
pub struct RunOutput {
    /// What ran, in editor (UTF-16) positions, to flash it.
    pub range: Option<(usize, usize)>,
    pub results: Vec<Executed>,
    pub messages: Vec<Message>,
    /// The run stopped on an error.
    pub failed: bool,
    /// Where the session ended up; None if it broke.
    pub info: Option<SessionInfo>,
}

fn info(text: String) -> Message {
    Message { kind: Kind::Info, text, line: None }
}

fn plural(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn short(sql: &str) -> String {
    let one_line = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    match one_line.char_indices().nth(80) {
        Some((i, _)) => format!("{}…", &one_line[..i]),
        None => one_line,
    }
}

/// Runs what a console asks for. `from`/`to` is the editor selection in UTF-16
/// positions; an empty selection runs the statement at the caret, or the whole
/// text when `all` is set. Batches split at `GO` run in turn until one fails.
pub async fn run(
    session: &mut Session,
    text: &str,
    (from, to): (usize, usize),
    all: bool,
    max_rows: usize,
    cancel: &CancellationToken,
) -> Result<RunOutput> {
    let (from, to) = (script::utf16_to_byte(text, from.min(to)), script::utf16_to_byte(text, from.max(to)));
    let region = if from != to {
        from..to
    } else if all {
        0..text.len()
    } else {
        script::statement_at(text, from).ok_or_else(|| Error::Invalid("Nothing to run at the caret.".into()))?
    };
    let region_text = &text[region.clone()];
    let batches = script::batches(region_text);
    if batches.is_empty() {
        return Err(Error::Invalid("Nothing to run.".into()));
    }
    let mut out = RunOutput {
        range: Some((script::byte_to_utf16(text, region.start), script::byte_to_utf16(text, region.end))),
        ..Default::default()
    };

    'batches: for batch in &batches {
        let sql = &region_text[batch.span.clone()];
        let first_line = script::line_of(text, region.start + batch.span.start);
        for _ in 0..batch.repeat {
            let started = Instant::now();
            let (result, err) = session.run(sql, max_rows, cancel).await;
            let ms = started.elapsed().as_millis();
            let produced = !result.results.is_empty() || result.affected.is_some();
            for set in result.results {
                let shown = set.rows.len() as u64;
                out.messages.push(info(match set.total > shown {
                    true => format!("{} rows retrieved in {ms} ms (showing the first {shown})", set.total),
                    false => format!("{} row{} retrieved in {ms} ms", set.total, plural(set.total)),
                }));
                out.results.push(Executed { sql: short(sql), set });
            }
            if let Some(n) = result.affected {
                out.messages.push(info(format!("{n} row{} affected in {ms} ms", plural(n))));
            }
            if let Some(e) = err {
                let line = match &e {
                    Error::Server { line, .. } if *line > 0 => Some(first_line + line - 1),
                    _ => None,
                };
                let text = match line {
                    Some(l) => format!("{e} (line {})", l + 1),
                    None => e.to_string(),
                };
                out.messages.push(Message { kind: Kind::Error, text, line });
                out.failed = true;
                break 'batches;
            }
            if !produced {
                out.messages.push(info(format!("completed in {ms} ms: {}", short(sql))));
            }
        }
    }
    if !session.is_broken() {
        out.info = session.info().await.ok();
    }
    Ok(out)
}
