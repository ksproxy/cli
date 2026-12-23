//! src/start-table.js: the table of the opening part. `ksproxy portforward` prints the same.

use std::sync::Arc;

use ksp_base::Object;
use ksp_base::traits::Boxed;

/// One chosen target or port, as `setNames` of the log printer and the table take it.
#[derive(Debug, Clone)]
pub struct ChosenName {
    pub project: Option<String>,
    pub target: String,
    /// The label of the kind.
    pub kind: String,
    pub description: Option<String>,
}

/// `shownDescription`: cleaned for the terminal and cut; empty without one.
pub fn shown_description(description: Option<&str>) -> String {
    todo!()
}

/// The table of one run; a clone is the same table.
#[derive(Clone)]
pub struct StartTable(Arc<()>);

impl StartTable {
    pub fn new(targets: &[ChosenName], projects: &[Option<String>], several: bool) -> StartTable {
        todo!()
    }

    /// True from the header until the end.
    pub fn running(&self) -> bool {
        todo!()
    }

    /// The header the first time, else None.
    pub fn header(&self, width: Option<usize>) -> Option<String> {
        todo!()
    }

    /// The row of a lifecycle entry of a target.
    pub fn row(&self, entry: &Object, project: Option<&str>, width: Option<usize>, color: bool) -> String {
        todo!()
    }

    /// A line that a target says, while the table runs; cut at `width` when one is given.
    pub(crate) fn said(
        &self,
        kind: &str,
        target: &str,
        text: &str,
        project: Option<&str>,
        width: Option<usize>,
    ) -> String {
        todo!()
    }

    /// Ends once every project finished, or the table was closed; the one that finishes last writes the summary.
    pub fn finish<'a>(&'a self, project: Option<&'a str>, write: &'a (dyn Fn(&str) + Send + Sync)) -> Boxed<'a, ()> {
        todo!()
    }

    /// Ends the table without a summary and frees every wait.
    pub fn close(&self) {
        todo!()
    }
}
