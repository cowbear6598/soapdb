use std::collections::HashSet;

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::session::Session;
use crate::{Error, Result};

mod ddl;
mod diff;
mod model;
mod sync;

pub use diff::{Change, Difference, Kind};
pub use model::{Snapshot, read};
pub use sync::{Level, Script, Warning};

/// Both sides as they were when compared. Scripts are made from this, so they
/// match the differences the user looked at.
#[derive(Serialize)]
pub struct Comparison {
    #[serde(skip)]
    pub source: Snapshot,
    #[serde(skip)]
    pub target: Snapshot,
    pub differences: Vec<Difference>,
    pub identical: usize,
}

impl Comparison {
    pub fn new(source: Snapshot, target: Snapshot) -> Self {
        let (differences, identical) = diff::diff(&source, &target);
        Comparison { source, target, differences, identical }
    }

    pub fn script(&self, selected: &[String]) -> Script {
        let selected: HashSet<String> = selected.iter().cloned().collect();
        sync::script(&self.source, &self.target, &self.differences, &selected)
    }
}

#[derive(Debug, Serialize)]
pub struct Failure {
    /// Index of the batch that failed; None when it was the BEGIN or the COMMIT.
    pub batch: Option<usize>,
    pub message: String,
    /// False when the connection was lost, so the rollback couldn't be confirmed
    /// (the server rolls back a transaction whose connection goes away).
    pub rolled_back: bool,
}

/// Runs the batches in `database` as one transaction: all of them, or none.
/// `Err` means nothing was started; `Ok(Some(_))` that the script failed part-way.
pub async fn apply(session: &mut Session, database: &str, batches: &[String], cancel: &CancellationToken) -> Result<Option<Failure>> {
    // A session can land in its default database when the one asked for is gone.
    session.use_database(database).await?;
    let info = session.info().await?;
    if !info.database.eq_ignore_ascii_case(database) {
        return Err(Error::Invalid(format!("connected to {} instead of {database}", info.database)));
    }
    if info.transactions != 0 {
        return Err(Error::Invalid("the session already has an open transaction".into()));
    }

    // XACT_ABORT: any error ends the transaction instead of leaving it half done.
    let steps = std::iter::once((None, "SET XACT_ABORT ON;\nBEGIN TRANSACTION;"))
        .chain(batches.iter().enumerate().map(|(i, b)| (Some(i), b.as_str())))
        .chain(std::iter::once((None, "COMMIT TRANSACTION;")));
    for (batch, sql) in steps {
        let (_, err) = session.run(sql, 0, cancel).await;
        let Some(e) = err else { continue };
        let rolled_back = !e.is_fatal() && {
            let (_, err) = session.run("IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION;", 0, &CancellationToken::new()).await;
            err.is_none()
        };
        return Ok(Some(Failure { batch, message: e.to_string(), rolled_back }));
    }
    Ok(None)
}
