def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        assert old in s, (path, old[:70])
        s = s.replace(old, new, 1)
    open(path, 'w', encoding='utf-8', newline='\n').write(s)

B = 'crates/tinystore/src/blobs/'

edit(B + 'list.rs', [
("""pub struct List<'f> {
    files: &'f Files,
    prefix: String,
    after: Option<String>,
    limit: usize,
}
""",
"""pub struct List<'f> {
    files: &'f Files,
    /// The transaction whose writes the page sees, for a list made inside one.
    #[cfg(feature = "sql")]
    tx: Option<&'f crate::Transaction<'f>>,
    prefix: String,
    after: Option<String>,
    limit: usize,
}
"""),
("""    pub fn list(&self) -> List<'_> {
        List { files: self, prefix: String::new(), after: None, limit: PAGE_FILES }
    }
""",
"""    pub fn list(&self) -> List<'_> {
        List {
            files: self,
            #[cfg(feature = "sql")]
            tx: None,
            prefix: String::new(),
            after: None,
            limit: PAGE_FILES,
        }
    }

    /// [`Files::list`] inside a transaction of the database the files are
    /// kept in: its page sees what the transaction wrote.
    #[cfg(feature = "sql")]
    pub(super) fn list_in<'f>(&'f self, tx: &'f crate::Transaction<'f>) -> List<'f> {
        List { tx: Some(tx), ..self.list() }
    }
"""),
("""    /// The folder as an error names it, and what its clear writes in its
    /// transaction: the files deleted, or past [`CLEAR_AT_ONCE`] a mark that
    /// hides them until maintenance deletes them.
    fn clearing(&self) -> Result<(String, Writing<()>)> {""",
"""    /// The folder as an error names it, and what its clear writes in its
    /// transaction: the files deleted, or past [`CLEAR_AT_ONCE`] a mark that
    /// hides them until maintenance deletes them.
    pub(super) fn clearing(&self) -> Result<(String, Writing<()>)> {"""),
("""    fn page(&self, prefix: &str, after: Option<&str>, limit: usize) -> Result<Page> {
        if limit == 0 || limit > PAGE_FILES {
            return Err(Error::invalid(format!("a page of {limit} files; 1 to {PAGE_FILES}")));
        }
        let (mut from, to) = self.bounds(prefix)?;
        if let Some(after) = after {
            let (past_after, _) = self.folder.range(after)?;
            from = from.max(format!("{past_after}\\u{0}"));
        }
        let now = self.blobs.now();
        let wanted = i64::try_from(limit + 1).unwrap_or(i64::MAX);
        let rows = self.blobs.file.read(|connection| {
            let mut statement =
                connection.prepare_cached(SELECT_PAGE).map_err(|error| sql_error("blobs: a folder's page", error))?;
            let rows = statement
                .query_map(params![self.set, from, to, now, wanted], FileRow::read)
                .map_err(|error| sql_error("blobs: a folder's page", error))?;
            rows.collect::<rusqlite::Result<Vec<FileRow>>>().map_err(|error| sql_error("blobs: a folder's page", error))
        })?;
        let more = rows.len() > limit;""",
"""    /// A page of the folder as `list` asks for it, read from a snapshot of
    /// the file, or on the writer of the transaction a list was made in.
    fn page(&self, list: &List<'_>) -> Result<Page> {
        let limit = list.limit;
        if limit == 0 || limit > PAGE_FILES {
            return Err(Error::invalid(format!("a page of {limit} files; 1 to {PAGE_FILES}")));
        }
        let (mut from, to) = self.bounds(&list.prefix)?;
        if let Some(after) = &list.after {
            let (past_after, _) = self.folder.range(after)?;
            from = from.max(format!("{past_after}\\u{0}"));
        }
        let now = self.blobs.now();
        let wanted = i64::try_from(limit + 1).unwrap_or(i64::MAX);
        let read = |connection: &rusqlite::Connection| {
            let mut statement =
                connection.prepare_cached(SELECT_PAGE).map_err(|error| sql_error("blobs: a folder's page", error))?;
            let rows = statement
                .query_map(params![self.set, from, to, now, wanted], FileRow::read)
                .map_err(|error| sql_error("blobs: a folder's page", error))?;
            rows.collect::<rusqlite::Result<Vec<FileRow>>>().map_err(|error| sql_error("blobs: a folder's page", error))
        };
        #[cfg(feature = "sql")]
        let rows = match list.tx {
            Some(tx) => super::tx::on_file(tx, self, |sql| read(sql))?,
            None => self.blobs.file.read(read)?,
        };
        #[cfg(not(feature = "sql"))]
        let rows = self.blobs.file.read(read)?;
        let more = rows.len() > limit;"""),
("""        let folder = self.files.whole_folder()?;
        self.files
            .page(&self.prefix, self.after.as_deref(), self.limit)
            .map_err(|error| self.files.fail(&folder, error))
    }
""",
"""        let folder = self.files.whole_folder()?;
        self.files.page(&self).map_err(|error| self.files.fail(&folder, error))
    }
"""),
])

edit(B + 'tx.rs', [
("""    /// A call on one path inside the transaction, its options before its
    /// verb:""",
"""    /// A page of this folder's files and of the folders in it, as the
    /// transaction sees them: with what it wrote, without what it deleted.
    pub fn list(&self) -> List<'a> {
        self.files.list_in(self.tx)
    }

    /// Removes this folder and every folder in it once the transaction
    /// commits, with the files it wrote there before; what it writes there
    /// after stays. A folder is replaced whole by a `clear` and the puts of
    /// what it holds next: `tx.with(&files.folder("brands")).clear()`.
    pub fn clear(&self) -> Result<()> {
        let (folder, clearing) = self.files.clearing()?;
        // the bytes it leaves unnamed are maintenance's to remove, as a delete's are
        let cleared = on_file(self.tx, self.files, |sql| clearing(sql).map(drop));
        cleared.map_err(|error| self.files.fail(&folder, error))
    }

    /// A call on one path inside the transaction, its options before its
    /// verb:"""),
("""use super::info::FileInfo;
""",
"""use super::info::FileInfo;
use super::list::List;
"""),
("""//! A set of files kept in a database's file, inside the database's
//! transaction: a file written commits with the rows the transaction writes,
//! or neither does.
""",
"""//! A set of files kept in a database's file, inside the database's
//! transaction: a file written commits with the rows the transaction writes,
//! or neither does, and a list or a clear of a folder sees what it wrote.
"""),
])

edit('crates/tinystore/src/wire/blobs.rs', [
("""        other => Err(Failure::invalid(format!(
            "method {other:#06x} does not run inside a transaction: files join one with put, head, delete, copy \\
             and rename"
        ))),""",
"""        method::BLOBS_LIST => {
            let asked = BlobsList::decode(body)?;
            let files = handles.at(asked.handle, &asked.folder)?;
            let mut list = files.in_tx(tx).list().prefix(asked.prefix);
            if let Some(after) = asked.after {
                list = list.after(after);
            }
            if let Some(limit) = asked.limit {
                list = list.limit(usize::try_from(limit).unwrap_or(usize::MAX));
            }
            let page = list.page()?;
            Ok(BlobsPage { files: page.files.into_iter().map(info_of).collect(), next: page.next }.encode())
        }
        method::BLOBS_CLEAR => {
            let asked = BlobsFolder::decode(body)?;
            handles.at(asked.handle, &asked.folder)?.in_tx(tx).clear()?;
            Ok(Empty {}.encode())
        }
        other => Err(Failure::invalid(format!(
            "method {other:#06x} does not run inside a transaction: files join one with put, head, delete, copy, \\
             rename, list and clear"
        ))),"""),
])

edit('protocol/blobs.wire', [
("the files live in its file, and put, head, delete, copy and rename join its transactions; blobs.db when absent",
 "the files live in its file, and put, head, delete, copy, rename, list and clear join its transactions; blobs.db when absent"),
])
print('ok')
