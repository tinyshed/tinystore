package sqldb

import (
	"context"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
)

// coreDB is a database as this module's packages reach it, which keeps what a
// program has no use for out of DB's own calls. Two are equal when they are
// of one *DB.
type coreDB struct{ db *DB }

func (c coreDB) Kept() *core.Store { return c.db.store }

func (c coreDB) Describe() string { return c.db.describe }

func (c coreDB) Handle(ctx context.Context, conn *core.Connection) (uint64, error) {
	return c.db.handle(ctx, conn)
}

func (c coreDB) Keep(method uint16, body []byte, make func(ctx context.Context, c *core.Connection) ([]byte, error)) *core.Opener {
	return c.db.keep(method, body, make)
}

func (c coreDB) Via() core.Via { return c.db.via() }

func init() {
	core.Statements.Piece = func(piece any) (string, []any, error) { return asSent(piece.(Piece)) }
	core.Statements.Bound = func(statement any) (core.Database, string, []any, error) {
		return statement.(BoundStatement).asSent()
	}
	core.Statements.Lent = lentStatement
}

// asSent is a piece's text and values, or why it could not be made.
func asSent(p Piece) (text string, values []any, err error) {
	if p.lent != nil {
		return "", nil, p.err
	}
	return p.text, p.values, p.err
}

func (s BoundStatement) asSent() (db core.Database, text string, values []any, err error) {
	if s.db == nil {
		return nil, "", nil, core.Errorf(core.Invalid, "a statement of no database: make it with db.Statement")
	}
	text, values, err = asSent(s.piece)
	return coreDB{s.db}, text, values, err
}

// coreTx is a database's transaction as a handle taken into it sees it,
// behind In.
type coreTx struct{ tx *Tx }

func (c coreTx) Database() core.Database { return coreDB{c.tx.db} }

func (c coreTx) Via() core.Via { return txVia{c.tx} }

func (c coreTx) Nested(ctx context.Context, method uint16, body []byte) ([]byte, error) {
	return c.tx.nested(ctx, method, body)
}

// own is tx when it is a transaction of this database, and nil when it is
// another database's or the store's.
func (db *DB) own(tx tinystore.InTx) *Tx {
	if of, ok := core.TxIn(tx).Database.(coreTx); ok && of.tx.db == db {
		return of.tx
	}
	return nil
}
