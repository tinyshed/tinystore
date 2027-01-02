package sqldb

import (
	"context"
	"time"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// ForkOptions are how a fork is kept; the zero value keeps it until Drop.
type ForkOptions struct {
	// TTL is how long the fork is kept: once it is over the store removes it
	// within a minute, in use or not. Zero keeps it until Drop.
	TTL time.Duration
	// Backup has backups take the fork, which they do not otherwise.
	Backup bool
	// RunJobs has the fork's queues run their jobs. Without it a worker on
	// one takes nothing: the jobs were copied, and run in the database they
	// were added to as well.
	RunJobs bool
}

// Fork copies this database whole, as it stands at one moment, and opens the
// copy under name, one the store does not hold yet, ErrConflict otherwise: to
// try something on real data and throw it away. What is written to either
// after that, the other does not see.
//
//	trial, err := db.Fork(ctx, "app-trial", sqldb.ForkOptions{TTL: 2 * time.Hour})
//	_, err = trial.Exec(ctx, "delete from orders where paid = 0")
//	err = trial.Drop(ctx)
//
// It is a full copy, made while the database is read and written as before:
// at once on a disk that shares blocks between files, and else as long as
// writing the database once takes. All
// that lives in the file comes along, its buckets, answers of Once, files,
// logs and tables' indexes. There is no merge: to keep what was tried, run
// the same statements on the database. After a restart it is opened with
// Backup(false).
func (db *DB) Fork(ctx context.Context, name string, opts ForkOptions) (*DB, error) {
	if err := core.CheckName(name, "database"); err != nil {
		return nil, err
	}
	asked := wire.SqlFork{Name: name, Backup: opts.Backup, RunJobs: opts.RunJobs}
	if opts.TTL != 0 {
		if opts.TTL < time.Millisecond {
			return nil, core.Errorf(core.Invalid, "%s: a fork kept for %s: a millisecond at least", db.describe, opts.TTL)
		}
		kept := uint64(opts.TTL.Milliseconds())
		asked.Ttl = &kept
	}
	err := db.store.Link.Run(ctx, core.Writing, func(c *core.Connection) (err error) {
		if asked.Handle, err = db.handle(ctx, c); err != nil {
			return err
		}
		_, err = c.Session.Call(ctx, wire.MethodSqlFork, wire.Encode(&asked))
		return err
	})
	if err != nil {
		return nil, err
	}
	// on another connection it is opened again, and not made
	again := wire.SqlOpen{Name: name, Fork: true}
	if !opts.Backup {
		again.Backup = new(bool)
	}
	return openedBy(db.store, &again), nil
}

// Drop removes this fork at once, its files with it: every handle of it is
// ErrClosed from then on, and the database it was made of is as it was. A
// database that is no fork is ErrInvalid, and stays.
func (db *DB) Drop(ctx context.Context) error {
	return db.store.Link.Run(ctx, core.Writing, func(c *core.Connection) error {
		handle, err := db.handle(ctx, c)
		if err != nil {
			return err
		}
		_, err = c.Session.Call(ctx, wire.MethodSqlForkDrop, wire.Encode(&wire.SqlDropFork{Handle: handle}))
		return err
	})
}
