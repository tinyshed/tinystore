//! What a schema declares of its tables' columns, as SQLite's own pragmas
//! say it.

use rusqlite::{Connection, OptionalExtension as _, Row, params};

use crate::sqlite::quote_ident;

/// A column as its table declares it.
#[derive(Clone, Debug)]
pub(crate) struct Declared {
    pub(crate) name: String,
    /// Its type as written; none where the table gives it none.
    pub(crate) declared: Option<String>,
    /// SQLite refuses a null there: the column says `not null`, or is the
    /// rowid, or is a key of a strict table or of one without a rowid.
    pub(crate) not_null: bool,
    /// Part of the primary key.
    pub(crate) key: bool,
    pub(crate) generated: bool,
    /// It is the table's rowid under a name of its own.
    pub(crate) is_rowid: bool,
    /// It holds integers and nothing else, so that no infinity is there.
    pub(crate) finite: bool,
}

/// What a name in a `from` is to the schema.
pub(super) enum Found {
    Table {
        name: String,
        columns: Vec<Declared>,
        rowid: bool,
    },
    View {
        create: String,
    },
    /// A virtual table, whose module answers what it likes.
    Other {
        columns: Vec<String>,
    },
}

/// Where the tables a statement names are looked for.
pub(super) struct Schema<'c> {
    connection: &'c Connection,
}

/// A table by its name, the first of several databases as SQLite looks for
/// one: the connection's temporary tables, then each file in its order.
const FIND: &str = "select l.schema, l.name, l.type, l.wr
    from pragma_table_list(?1) l left join pragma_database_list d on d.name = l.schema
    where ?2 is null or l.schema = ?2 collate nocase
    order by l.schema <> 'temp', d.seq limit 1";

/// A table's columns as `select *` gives them: a generated one among them,
/// and a virtual table's hidden ones not. A key that is the rowid has no
/// index of its own, which an `integer primary key desc`, no rowid, has.
const COLUMNS: &str = "select name, type, \"notnull\", pk > 0, hidden in (2, 3), strict,
        pk = 1 and upper(type) = 'INTEGER' and not wr and alone and not indexed
    from (
        select c.*, l.strict, l.wr,
            (select count(*) from pragma_table_xinfo(?1, ?2) where pk > 0) = 1 as alone,
            exists (select 1 from pragma_index_list(?1, ?2) where origin = 'pk') as indexed
        from pragma_table_xinfo(?1, ?2) c, pragma_table_list(?1) l
        where l.schema = ?2 collate nocase
    )
    where hidden <> 1 order by cid";

/// The columns of `table` in the file SQLite calls `schema`.
pub(crate) fn columns_of(connection: &Connection, schema: &str, table: &str) -> rusqlite::Result<Vec<Declared>> {
    connection.prepare(COLUMNS)?.query_map([table, schema], declared)?.collect()
}

fn declared(row: &Row<'_>) -> rusqlite::Result<Declared> {
    let (strict, is_rowid): (bool, bool) = (row.get(5)?, row.get(6)?);
    let declared = row.get::<_, Option<String>>(1)?.filter(|declared| !declared.is_empty());
    let integer = declared.as_ref().is_some_and(|declared| declared.to_ascii_uppercase().starts_with("INT"));
    Ok(Declared {
        name: row.get(0)?,
        declared,
        not_null: row.get::<_, bool>(2)? || is_rowid,
        key: row.get(3)?,
        generated: row.get(4)?,
        is_rowid,
        finite: is_rowid || strict && integer,
    })
}

impl<'c> Schema<'c> {
    pub(super) fn of(connection: &'c Connection) -> Schema<'c> {
        Schema { connection }
    }

    /// What `name` is, in the file `schema` names or the first that has it;
    /// none where nothing is, or it could not be read.
    pub(super) fn find(&self, schema: Option<&str>, name: &str) -> Option<Found> {
        let read = |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?));
        let found: Option<(String, String, String, bool)> =
            self.connection.query_row(FIND, params![name, schema], read).optional().ok()?;
        let Some((schema, name, kind, without_rowid)) = found else {
            // a virtual table of no file, named without arguments, or the schema's own old name
            return Some(Found::Other { columns: self.function(name, 0)? });
        };
        match kind.as_str() {
            "view" => Some(Found::View { create: self.create_of_view(&schema, &name)? }),
            "virtual" => {
                let columns = columns_of(self.connection, &schema, &name).ok()?;
                Some(Found::Other { columns: columns.into_iter().map(|column| column.name).collect() })
            }
            _ => {
                let columns = columns_of(self.connection, &schema, &name).ok()?;
                // a reader of several databases names each table by its database
                let name = if schema == "main" { name } else { format!("{schema}.{name}") };
                Some(Found::Table { name, columns, rowid: !without_rowid })
            }
        }
    }

    fn create_of_view(&self, schema: &str, view: &str) -> Option<String> {
        let select = format!("select sql from {}.sqlite_schema where type = 'view' and name = ?1", quote_ident(schema));
        self.connection.query_row(&select, [view], |row| row.get(0)).ok()
    }

    /// The columns a table-valued function lists, as `json_each(?)` does.
    pub(super) fn function(&self, name: &str, arguments: usize) -> Option<Vec<String>> {
        let given = vec!["?"; arguments].join(", ");
        let given = if arguments == 0 { String::new() } else { format!("({given})") };
        let prepared = self.connection.prepare(&format!("select * from {}{given}", quote_ident(name))).ok()?;
        Some(prepared.column_names().map(str::to_owned).collect())
    }
}
