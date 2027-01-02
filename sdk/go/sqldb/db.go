// Package sqldb is the application's own SQLite databases, sql/<name>.db, as
// docs/guides/sql/README.md has them. The application writes its SQL, or builds it
// with a table's queries, and the store owns the file, its connections and
// its migrations, which every open applies and checks. A statement leaves as
// its text and the values of its ?s, each as SQLite keeps it.
//
//	db, err := sqldb.Open(ctx, store, "app", sqldb.Migrations(migrations))
//	mine, err := sqldb.All[Note](ctx, db, `select * from notes where author_id = ?`, userID)
//	result, err := db.Exec(ctx, `update notes set done = 1 where id = ?`, id)
package sqldb

import (
	"context"
	"encoding/binary"
	"io/fs"
	"iter"
	"math"
	"reflect"
	"regexp"
	"sort"
	"strings"
	"sync"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Option is how a database opens.
type Option interface{ open(*openOptions) }

type openOptions struct {
	migrations fs.FS
	files      map[string]string
	durability string
	// local keeps the file in local/, where no backup looks
	local  bool
	copies int
}

type migrations struct{ fsys fs.FS }

// Migrations are a database's migrations: the .sql files at the root of
// fsys, named 0001_notes.sql, applied in the order of their names and checked
// at every open. An embed.FS of migrations/*.sql is fs.Sub(migrations, "migrations").
func Migrations(fsys fs.FS) Option { return migrations{fsys} }

func (m migrations) open(o *openOptions) { o.migrations = m.fsys }

type files map[string]string

// MigrationFiles are a database's migrations as their text by their names,
// each its number and what it does; "0001" alone is Invalid.
//
//	sqldb.MigrationFiles(map[string]string{"0001_notes.sql": "create table notes (id text primary key) strict"})
func MigrationFiles(byName map[string]string) Option { return files(byName) }

func (f files) open(o *openOptions) { o.files = f }

type durability string

// Durability is how far a commit of the database goes before it returns:
// "full" or "os"; the store's own unless given.
func Durability(level string) Option { return durability(level) }

func (d durability) open(o *openOptions) { o.durability = string(d) }

type backup bool

// Backup says whether backups take the database. Backup(false) keeps its
// file and the bytes of its files in local/<name>.db rather than sql/, where
// no backup looks, open or not, and no node copies it: each node that opens
// it writes its own. A name lives in one folder: one whose file lies in the
// other is ErrInvalid, naming both.
func Backup(taken bool) Option { return backup(taken) }

func (b backup) open(o *openOptions) { o.local = !bool(b) }

type migrationCopies int

// MigrationCopies keeps a copy of the database as it was before an open
// applies migrations that shipped, and of those copies the newest so many:
// sql/<name>.before-0007. tinystore migrate <store> <database> --take-back
// takes the database back to the newest, and loses what was written since.
// Each is a full copy, made while nothing else writes the database; one the
// disk has no room for is ErrLimit, with nothing applied.
func MigrationCopies(newest int) Option { return migrationCopies(newest) }

func (m migrationCopies) open(o *openOptions) { o.copies = int(m) }

// DB is an application's database. The verb says what comes back: all the
// rows, one or none, one value, or what a write changed. A write with
// returning goes through a read's verb and runs on the writer, its rows given
// once it is durable.
type DB struct {
	home
	store    *core.Store
	name     string
	describe string
	opener   *core.Opener
	mu       sync.Mutex
	// guests are the buckets, queues and indexes kept in the file, by their
	// open: a transaction opens them first
	guests map[string]*core.Opener
	// tracked is what the database's tables declared, each once, and told how
	// many of them the connection toldTo was told of
	tracked  []wire.SqlTracked
	declared map[string]bool
	toldTo   *core.Connection
	told     int
	ruled    ruled
}

// Open opens the application's database name, sql/<name>.db, once its
// migrations are applied and checked: a migration that fails, or one changed
// after it was applied, is told here, at the start. Without migrations the
// file opens as it is, an empty one when there is none.
func Open(ctx context.Context, store *tinystore.Store, name string, opts ...Option) (*DB, error) {
	var o openOptions
	for _, opt := range opts {
		opt.open(&o)
	}
	if err := core.CheckName(name, "database"); err != nil {
		return nil, err
	}
	if o.durability != "" && o.durability != "full" && o.durability != "os" {
		return nil, core.Errorf(core.Invalid, "sql %s: durability %q: it is \"full\" or \"os\"", name, o.durability)
	}
	message := wire.SqlOpen{Name: name}
	if o.durability != "" {
		message.Durability = &o.durability
	}
	if o.local {
		taken := false
		message.Backup = &taken
	}
	if o.copies < 0 {
		return nil, core.Errorf(core.Invalid, "sql %s: MigrationCopies(%d): a count, 0 or more", name, o.copies)
	}
	if o.copies > 0 {
		copies := uint64(o.copies)
		message.MigrationCopies = &copies
	}
	migrated, err := migrationsOf(o)
	if err != nil {
		return nil, core.Wrap(core.Invalid, err, "sql %s: its migrations", name)
	}
	if migrated != nil {
		message.Migrations = &migrated
	}
	db := openedBy(core.HomeIn(store).Store, &message)
	if err := db.store.Link.Run(ctx, core.Reading, func(c *core.Connection) error {
		_, err := db.handle(ctx, c)
		return err
	}); err != nil {
		return nil, err
	}
	return db, nil
}

// openedBy is the database that message opens, once a call needs it.
func openedBy(store *core.Store, message *wire.SqlOpen) *DB {
	db := &DB{
		store: store, name: message.Name, describe: "sql " + message.Name,
		opener: &core.Opener{Method: wire.MethodSqlOpen, Body: wire.Encode(message)},
		guests: map[string]*core.Opener{},
	}
	db.home = core.AtHome(core.HomeOf{Store: store, Database: coreDB{db}})
	return db
}

func migrationsOf(o openOptions) ([]wire.SqlMigration, error) {
	var out []wire.SqlMigration
	switch {
	case o.files != nil:
		for name, text := range o.files {
			out = append(out, wire.SqlMigration{Name: name, Sql: text})
		}
	case o.migrations != nil:
		entries, err := fs.ReadDir(o.migrations, ".")
		if err != nil {
			return nil, err
		}
		for _, entry := range entries {
			if entry.IsDir() || !strings.HasSuffix(entry.Name(), ".sql") {
				continue
			}
			text, err := fs.ReadFile(o.migrations, entry.Name())
			if err != nil {
				return nil, err
			}
			out = append(out, wire.SqlMigration{Name: entry.Name(), Sql: string(text)})
		}
	default:
		return nil, nil
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Name < out[j].Name })
	if out == nil {
		out = []wire.SqlMigration{}
	}
	return out, nil
}

// Name is the database's name.
func (db *DB) Name() string { return db.name }

// home is how this module's packages reach the database as a handle's home,
// embedded by a name of this package's own, so that a program sees no field
// of it.
type home = core.At

// handle is the database's handle on a connection, opened there first.
func (db *DB) handle(ctx context.Context, c *core.Connection) (uint64, error) {
	handle, err := core.HandleOn(ctx, c, db.opener)
	if err != nil {
		return 0, err
	}
	return handle, db.tellTracked(ctx, c, handle)
}

// keep is the opener of a handle kept in the database's file: the one made
// first for the same open, so that its transaction opens each once, before
// it holds the writer.
func (db *DB) keep(method uint16, body []byte, make func(ctx context.Context, c *core.Connection) ([]byte, error)) *core.Opener {
	db.mu.Lock()
	defer db.mu.Unlock()
	key := string(rune(method)) + "\x00" + string(body)
	if found, ok := db.guests[key]; ok {
		return found
	}
	opener := &core.Opener{Method: method, Body: body, Make: make}
	db.guests[key] = opener
	return opener
}

// via is how a handle kept in the database's file reaches the store outside a transaction.
func (db *DB) via() core.Via { return core.ViaLink{Link: db.store.Link} }

// Result is what a write changed: the rows, and SQLite's rowid of the row it
// inserted, 0 when none.
type Result struct {
	Changes         int64
	LastInsertRowid int64
}

func resultOf(done wire.SqlDone) Result {
	return Result{int64(done.Changes), done.LastInsertRowid}
}

// Runner reads and writes a database: the database itself, or a transaction of it.
type Runner interface {
	rows(ctx context.Context, statement Piece, want string) (answered, error)
	exec(ctx context.Context, statement Piece) (Result, error)
	// each walks a statement's rows; ordered by order, a unique column last, it reads on past one snapshot.
	each(ctx context.Context, statement Piece, order []wire.SqlOrder) iter.Seq2[[]any, error]
	describeIt() string
	track(table wire.SqlTracked)
	// ruledTables are the tables whose rows a rule hides from some.
	ruledTables() *ruled
}

// answered is what one query answered: its columns, and its rows' values.
type answered struct {
	columns []string
	rows    [][]any
}

func (db *DB) describeIt() string { return db.describe }

var writes = regexp.MustCompile(`(?i)\b(insert|update|delete|replace|returning|create|drop|alter|vacuum|reindex|analyze)\b`)

// idempotenceOf is whether a statement may write, which says whether a lost
// connection may send it again.
func idempotenceOf(text string) core.Idempotence {
	if writes.MatchString(text) {
		return core.Writing
	}
	return core.Reading
}

func (db *DB) rows(ctx context.Context, statement Piece, want string) (answered, error) {
	if statement.err != nil {
		return answered{}, statement.err
	}
	parts, err := db.download(ctx, statement, wire.MethodSqlQuery, func(handle uint64) []byte {
		return wire.Encode(&wire.SqlQuery{Handle: handle, Text: statement.text, Values: statement.values, Want: want, History: statement.history})
	})
	if err != nil {
		return answered{}, err
	}
	return joined(parts)
}

func joined(parts [][]byte) (answered, error) {
	var out answered
	for _, body := range parts {
		var part wire.SqlRows
		if err := core.Decode(body, &part); err != nil {
			return out, err
		}
		if out.columns == nil {
			out.columns = part.Columns
		}
		for _, row := range part.Rows {
			out.rows = append(out.rows, row)
		}
	}
	return out, nil
}

func (db *DB) download(ctx context.Context, statement Piece, method uint16, body func(handle uint64) []byte) ([][]byte, error) {
	var parts [][]byte
	err := db.store.Link.Run(ctx, idempotenceOf(statement.text), func(c *core.Connection) error {
		handle, err := db.handle(ctx, c)
		if err != nil {
			return err
		}
		_, items, trailer, err := core.Download(ctx, c, method, body(handle))
		parts = append(items, trailer)
		return err
	})
	return parts, err
}

func (db *DB) exec(ctx context.Context, statement Piece) (Result, error) {
	if statement.err != nil {
		return Result{}, statement.err
	}
	var done wire.SqlDone
	err := db.store.Link.Run(ctx, core.Writing, func(c *core.Connection) error {
		handle, err := db.handle(ctx, c)
		if err != nil {
			return err
		}
		values, now := stamped(c, statement)
		// a history leaves whatever the server's release: an older one refuses the
		// write, where one sent without it would lose the old rows unsaid
		body := wire.SqlStatement{Handle: handle, Text: statement.text, Values: values, Now: now, History: statement.history}
		answer, err := c.Session.Call(ctx, wire.MethodSqlExec, wire.Encode(&body))
		if err != nil {
			return err
		}
		return core.Decode(answer, &done)
	})
	return resultOf(done), err
}

// stamped is a statement's values and its now as they leave on a
// connection: the server reads the store's time for the first ? from its
// clock, a test's clock among them; a server older than 0.13.1, which
// reads no now, takes this process's time first among the values.
func stamped(c *core.Connection, statement Piece) ([]wire.Cell, *string) {
	switch {
	case statement.now == "":
		return statement.values, nil
	case c.Knows(core.Now):
		unit := string(statement.now)
		return statement.values, &unit
	case statement.now == Seconds:
		return append([]wire.Cell{time.Now().Unix()}, statement.values...), nil
	}
	return append([]wire.Cell{time.Now().UnixMilli()}, statement.values...), nil
}

func (db *DB) each(ctx context.Context, statement Piece, order []wire.SqlOrder) iter.Seq2[[]any, error] {
	return func(yield func([]any, error) bool) {
		if statement.err != nil {
			yield(nil, statement.err)
			return
		}
		stream, err := db.openQuery(ctx, statement, order)
		if err != nil {
			yield(nil, err)
			return
		}
		defer stream.Cancel()
		head, err := stream.Next(ctx)
		if err != nil {
			yield(nil, err)
			return
		}
		read := yieldingParts(yield)
		if head.End {
			read(head.Body)
			return
		}
		for {
			event, err := stream.Next(ctx)
			if err != nil {
				yield(nil, err)
				return
			}
			stream.Consumed(len(event.Body))
			if !read(event.Body) || event.End {
				return
			}
		}
	}
}

// openQuery asks for a statement's rows as the server reads them, a part at
// a time from one snapshot, on the store's connection now; ordered by order,
// the server reads on past the snapshot's five seconds.
func (db *DB) openQuery(ctx context.Context, statement Piece, order []wire.SqlOrder) (*core.Stream, error) {
	c, err := db.store.Link.Connection(ctx)
	if err != nil {
		return nil, err
	}
	handle, err := db.handle(ctx, c)
	if err != nil {
		return nil, err
	}
	query := wire.SqlQuery{Handle: handle, Text: statement.text, Values: statement.values, Want: "each"}
	if order != nil {
		query.Order = &order
	}
	return c.Session.Open(ctx, wire.MethodSqlQuery, wire.Encode(&query), true)
}

// yieldingParts reads each part of a query's rows to yield: the columns
// first, behind columnsMark, then the rows. It says false once yield stops
// or a part does not read.
func yieldingParts(yield func([]any, error) bool) func(body []byte) bool {
	var columns []string
	return func(body []byte) bool {
		var part wire.SqlRows
		if err := core.Decode(body, &part); err != nil {
			yield(nil, err)
			return false
		}
		if columns == nil {
			columns = part.Columns
			if err := checkColumns(columns); err != nil {
				yield(nil, err)
				return false
			}
			if !yield(append([]any{columnsMark{}}, toAny(columns)...), nil) {
				return false
			}
		}
		for _, row := range part.Rows {
			if !yield(row, nil) {
				return false
			}
		}
		return true
	}
}

// columnsMark heads the first item each yields: the columns, before the rows.
type columnsMark struct{}

func toAny(names []string) []any {
	out := make([]any, len(names))
	for i, n := range names {
		out[i] = n
	}
	return out
}

// statementOf is a statement as a piece: its text and the values of its ?s,
// a piece or a query in a ?'s place written in.
func statementOf(text string, args []any) Piece { return SQL(text, args...) }

// All is every row a statement gives, read into T: a struct, a map, or one
// column's value.
func All[T any](ctx context.Context, r Runner, text string, args ...any) ([]T, error) {
	got, err := r.rows(ctx, statementOf(text, args), "all")
	if err != nil {
		return nil, err
	}
	return readAll[T](got)
}

func readAll[T any](got answered) ([]T, error) {
	if err := checkColumns(got.columns); err != nil {
		return nil, err
	}
	out := make([]T, 0, len(got.rows))
	for _, values := range got.rows {
		row, err := readRow[T](got.columns, values)
		if err != nil {
			return nil, err
		}
		out = append(out, row)
	}
	return out, nil
}

// One is the one row a statement gives, and whether it gave one; two are
// Invalid, and a write that gave them rolls back.
func One[T any](ctx context.Context, r Runner, text string, args ...any) (T, bool, error) {
	var zero T
	got, err := r.rows(ctx, statementOf(text, args), "one")
	if err != nil || len(got.rows) == 0 {
		return zero, false, err
	}
	rows, err := readAll[T](answered{got.columns, got.rows[:1]})
	if err != nil {
		return zero, false, err
	}
	return rows[0], true, nil
}

// Scalar is the one value of the one row a statement gives, as count(*) does;
// T's zero for NULL.
func Scalar[T any](ctx context.Context, r Runner, text string, args ...any) (T, error) {
	var out T
	got, err := r.rows(ctx, statementOf(text, args), "scalar")
	if err != nil || len(got.rows) == 0 || len(got.rows[0]) == 0 {
		return out, err
	}
	column := "the value"
	if len(got.columns) > 0 {
		column = got.columns[0]
	}
	err = readValue(reflect.ValueOf(&out).Elem(), got.rows[0][0], column)
	return out, err
}

// Each is the rows a statement gives, one at a time as their parts arrive:
// an export holds a part, not every row, however many there are. The server
// reads them a part at a time from one snapshot, which lasts five seconds at
// most: a walk that takes longer fails Limit, and is read a page at a time
// with a table's List, or ordered by its key with a table's Each, which
// reads on past it. Inside a transaction it reads all of them at once.
func Each[T any](ctx context.Context, r Runner, text string, args ...any) iter.Seq2[T, error] {
	return func(yield func(T, error) bool) {
		var zero T
		var columns []string
		for values, err := range r.each(ctx, statementOf(text, args), nil) {
			if err != nil {
				yield(zero, err)
				return
			}
			if len(values) > 0 {
				if _, mark := values[0].(columnsMark); mark {
					columns = make([]string, len(values)-1)
					for i, v := range values[1:] {
						columns[i] = v.(string)
					}
					continue
				}
			}
			row, err := readRow[T](columns, values)
			if !yield(row, err) || err != nil {
				return
			}
		}
	}
}

// Columns is what All gives, by its columns: T is a struct whose fields are
// slices, one a column, by the column's name; a nil pointer where a row holds
// NULL. For rows by the thousand, a chart's points: they come faster, and
// nobody turns rows into columns after.
func Columns[T any](ctx context.Context, from Source, text string, args ...any) (T, error) {
	var out T
	statement := statementOf(text, args)
	if statement.err != nil {
		return out, statement.err
	}
	parts, err := from.source().download(ctx, statement, wire.MethodSqlColumns, func(handle uint64) []byte {
		return wire.Encode(&wire.SqlStatement{Handle: handle, Text: statement.text, Values: statement.values})
	})
	if err != nil {
		return out, err
	}
	names, columns, err := columnsOf(parts)
	if err != nil {
		return out, err
	}
	into := reflect.ValueOf(&out).Elem()
	if into.Kind() != reflect.Struct {
		return out, core.Errorf(core.Invalid, "columns read into a struct of slices, not %s", into.Type())
	}
	f := fieldsOf(into.Type())
	for i, name := range names {
		index, ok := f.byColumn[name]
		if !ok {
			continue
		}
		field := into.FieldByIndex(index)
		if field.Kind() != reflect.Slice {
			return out, core.Errorf(core.Invalid, "column %s reads into a slice, not %s", name, field.Type())
		}
		slice := reflect.MakeSlice(field.Type(), len(columns[i]), len(columns[i]))
		for row, value := range columns[i] {
			if err := readValue(slice.Index(row), value, name); err != nil {
				return out, err
			}
		}
		field.Set(slice)
	}
	return out, nil
}

// Column is a column a statement answers.
type Column struct {
	// Name is its name as the statement's rows name it.
	Name string
	// Type is the type its table declares for it where it is a table's own
	// column, as SQLite keeps it, INTEGER or varchar(80); empty for an
	// expression.
	Type string
	// Nullable says whether a row may hold null there: false where none can,
	// true where the table's column takes it or the statement may make it, as
	// a left join that finds no row does, and nil where the statement does not
	// tell, as of a ?.
	Nullable *bool
	// Table is the table whose own column it is, through any view or
	// subquery; empty for an expression.
	Table string
	// Column is the column of that table, whatever the statement calls it.
	Column string
}

// Describe is the columns a statement answers, in its order, whether or not
// it answers a row: the server compiles it and runs nothing. Text alone is
// described with its ?s left without values; a statement that writes is
// invalid.
//
//	columns, err := sqldb.Describe(ctx, db, "select id, title from notes where author_id = ?")
func Describe(ctx context.Context, from Source, text string, args ...any) ([]Column, error) {
	db := from.source()
	statement := Piece{text: text}
	if len(args) > 0 {
		statement = statementOf(text, args)
	}
	if statement.err != nil {
		return nil, statement.err
	}
	var described wire.SqlDescribed
	err := db.store.Link.Run(ctx, core.Reading, func(c *core.Connection) error {
		handle, err := db.handle(ctx, c)
		if err != nil {
			return err
		}
		body := wire.Encode(&wire.SqlStatement{Handle: handle, Text: statement.text, Values: statement.values})
		answer, err := c.Session.Call(ctx, wire.MethodSqlDescribe, body)
		if err != nil {
			return err
		}
		return core.Decode(answer, &described)
	})
	if err != nil {
		return nil, err
	}
	columns := make([]Column, len(described.Columns))
	for i, column := range described.Columns {
		columns[i] = Column{
			Name:     column.Name,
			Type:     orEmpty(column.Declared),
			Nullable: column.Nullable,
			Table:    orEmpty(column.Table),
			Column:   orEmpty(column.Column),
		}
	}
	return columns, nil
}

// orEmpty is a text an answer may leave out, empty when it does.
func orEmpty(text *string) string {
	if text == nil {
		return ""
	}
	return *text
}

// columnsOf is a statement's rows by their columns, from the parts of its answer.
func columnsOf(parts [][]byte) ([]string, [][]any, error) {
	var names []string
	var columns [][]any
	for _, body := range parts {
		var part wire.SqlColumns
		if err := core.Decode(body, &part); err != nil {
			return nil, nil, err
		}
		for index, held := range part.Columns {
			if len(columns) <= index {
				names = append(names, held.Name)
				columns = append(columns, nil)
			}
			switch {
			case held.Reals != nil:
				for at := 0; at+8 <= len(*held.Reals); at += 8 {
					real := math.Float64frombits(binary.LittleEndian.Uint64((*held.Reals)[at:]))
					if math.IsNaN(real) {
						// SQLite keeps no NaN: the store writes one where a row holds NULL
						columns[index] = append(columns[index], nil)
					} else {
						columns[index] = append(columns[index], real)
					}
				}
			case held.Integers != nil:
				for row, at := 0, 0; at+8 <= len(*held.Integers); row, at = row+1, at+8 {
					if held.Nulls != nil && (*held.Nulls)[row>>3]>>(row&7)&1 == 1 {
						columns[index] = append(columns[index], nil)
					} else {
						columns[index] = append(columns[index], int64(binary.LittleEndian.Uint64((*held.Integers)[at:])))
					}
				}
			case held.Values != nil:
				columns[index] = append(columns[index], *held.Values...)
			}
		}
	}
	return names, columns, checkColumns(names)
}

// BoundStatement is a statement bound to the database that runs it, from
// DB.Statement: what a stream's Where keeps a key to, as SQL's in (select …)
// does. A stream lives in records.db and belongs to no database, so the
// statement says whose it is. Nothing runs until a query reads it.
type BoundStatement struct {
	db    *DB
	piece Piece
}

// Statement is a statement bound to this database, for a stream's Where,
// which keeps a key to the values its one column gives: nothing runs until
// a query reads it, once as the query starts, on a reader of this file.
//
//	teachers := db.Statement("select id from teachers")
//	n, err := events.Count(ctx, records.Query{Since: 24 * time.Hour, Where: records.Where{"userId": teachers}})
func (db *DB) Statement(text string, args ...any) BoundStatement {
	return BoundStatement{db: db, piece: statementOf(text, args)}
}

// Exec runs a write once it is durable; writes from many callers share a
// commit, each failing alone.
func (db *DB) Exec(ctx context.Context, text string, args ...any) (Result, error) {
	return db.exec(ctx, statementOf(text, args))
}

// Batch runs writes known before they run as one: all of them or none, in a
// shared commit. A write is a statement, or a job's add of a queue opened
// from the database, its Adding, which commits with the rows.
//
//	err = db.Batch(ctx, sqldb.SQL(`update notes set body = ? where id = ?`, body, id), indexing.Adding(Index{NoteID: id}))
func (db *DB) Batch(ctx context.Context, statements ...Statement) error {
	for _, each := range statements {
		if each.lent != nil {
			if err := db.takes(each.lent); err != nil {
				return err
			}
		} else if each.err != nil {
			return each.err
		}
	}
	return db.store.Link.Run(ctx, core.Writing, func(c *core.Connection) error {
		handle, err := db.handle(ctx, c)
		if err != nil {
			return err
		}
		texts := make([]wire.SqlText, len(statements))
		for i, each := range statements {
			if texts[i], err = textOf(ctx, c, each); err != nil {
				return err
			}
		}
		_, err = c.Session.Call(ctx, wire.MethodSqlBatch, wire.Encode(&wire.SqlBatch{Handle: handle, Statements: texts}))
		return err
	})
}

// takes refuses a write that cannot be made, and one of a handle kept
// outside the database, whose write would not commit with its rows.
func (db *DB) takes(lent *core.Lent) error {
	if lent.Err != nil {
		return lent.Err
	}
	if lent.Home != core.Database(coreDB{db}) {
		kept := lent.File
		if lent.Home != nil {
			kept = lent.Home.Describe()
		}
		return core.Mistake(core.ReasonTxOtherFile, "%s: %s: kept in %s, outside this batch of %s", db.describe, lent.What, kept, db.describe)
	}
	return nil
}

// textOf is a write of a batch as it goes on c: a statement's text and
// values, or another engine's call, its handle opened on c first.
func textOf(ctx context.Context, c *core.Connection, write Statement) (wire.SqlText, error) {
	if write.lent == nil {
		return wire.SqlText{Text: write.text, Values: write.values}, nil
	}
	handle, err := core.HandleOn(ctx, c, write.lent.Opener)
	if err != nil {
		return wire.SqlText{}, err
	}
	method, body := uint64(write.lent.Method), write.lent.Body(handle)
	return wire.SqlText{Method: &method, Body: &body}, nil
}
