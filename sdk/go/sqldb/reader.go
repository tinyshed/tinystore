package sqldb

import (
	"context"
	"iter"
	"strings"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Reader reads several databases in one statement, each by its name as SQL's
// schema, from [OpenReader]. All, One, Scalar, Each, Columns and Describe take
// it as they take a database; a write goes through a database of its own.
type Reader struct{ joined *DB }

// Source is what Columns and Describe read: a database, or a reader of several.
type Source interface{ source() *DB }

func (db *DB) source() *DB { return db }

func (r *Reader) source() *DB { return r.joined }

// OpenReader reads several of the store's databases in one statement, up to
// ten. It only reads, and no transaction is over two. Each is read as it
// stood when the statement first read it, which is no one moment of them all.
//
//	both, err := sqldb.OpenReader(ctx, store, lms, university)
//	enrolled, err := sqldb.All[Enrolled](ctx, both, `
//		select e.user_id, c.title from lms.enrolments e
//		join university.courses c on c.id = e.course_id where e.user_id = ?`, userID)
//
// A name SQL reads as something else is quoted, "my-app".notes. Open it once,
// beside the databases.
func OpenReader(ctx context.Context, store *tinystore.Store, databases ...*DB) (*Reader, error) {
	home := core.HomeIn(store).Store
	names := make([]string, len(databases))
	for i, db := range databases {
		names[i] = db.name
	}
	name := strings.Join(names, ", ")
	for _, db := range databases {
		if db.store != home {
			return nil, core.Errorf(core.Invalid, "sql %s: a reader reads its own store's databases, and %s is another's", name, db.name)
		}
	}
	opener := &core.Opener{Method: wire.MethodSqlReader, Make: func(ctx context.Context, c *core.Connection) ([]byte, error) {
		handles := make([]uint64, len(databases))
		for i, db := range databases {
			handle, err := db.handle(ctx, c)
			if err != nil {
				return nil, err
			}
			handles[i] = handle
		}
		return wire.Encode(&wire.SqlReader{Databases: handles}), nil
	}}
	reader := &Reader{&DB{store: home, name: name, describe: "sql " + name, opener: opener, guests: map[string]*core.Opener{}}}
	err := home.Link.Run(ctx, core.Reading, func(c *core.Connection) error {
		_, err := reader.joined.handle(ctx, c)
		return err
	})
	if err != nil {
		return nil, err
	}
	return reader, nil
}

func (r *Reader) rows(ctx context.Context, statement Piece, want string) (answered, error) {
	return r.joined.rows(ctx, statement, want)
}

func (r *Reader) exec(ctx context.Context, statement Piece) (Result, error) {
	return r.joined.exec(ctx, statement)
}

func (r *Reader) each(ctx context.Context, statement Piece, order []wire.SqlOrder) iter.Seq2[[]any, error] {
	return r.joined.each(ctx, statement, order)
}

func (r *Reader) track(wire.SqlTracked) {}

func (r *Reader) describeIt() string { return r.joined.describe }
