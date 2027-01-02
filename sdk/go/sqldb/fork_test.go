package sqldb_test

import (
	"errors"
	"strings"
	"testing"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/sqldb"
)

const forkOrders = `create table orders (id integer primary key, paid integer not null)`

// contract: SQL-90, SQL-91, SQL-92
func TestAForkIsItsOwnDatabaseUntilItIsDropped(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		first := sqldb.MigrationFiles(map[string]string{"0001_orders.sql": forkOrders})
		app := ways.Must(sqldb.Open(ctx, store, "app", first))
		exec(ctx, app, `insert into orders (paid) values (0), (1)`)
		orders := func(db *sqldb.DB) int64 {
			return ways.Must(sqldb.Scalar[int64](ctx, db, `select count(*) from orders`))
		}
		mail := ways.Must(jobs.OpenQueue[string](app, "mail"))
		ways.Must(mail.Add(ctx, "copied"))

		trial := ways.Must(app.Fork(ctx, "app-trial", sqldb.ForkOptions{TTL: 2 * time.Hour}))
		exec(ctx, trial, `delete from orders where paid = 0`)
		if app, trial := orders(app), orders(trial); app != 2 || trial != 1 {
			t.Fatalf("the database has %d orders and its fork %d", app, trial)
		}
		if _, err := app.Fork(ctx, "app-trial", sqldb.ForkOptions{}); !errors.Is(err, tinystore.ErrConflict) {
			t.Fatalf("a name the store holds: %v", err)
		}
		if again := ways.Must(sqldb.Open(ctx, store, "app-trial", first, sqldb.Backup(false))); orders(again) != 1 {
			t.Fatal("the fork opened by its name is another")
		}
		waiting := ways.Must(ways.Must(jobs.OpenQueue[string](trial, "mail")).Counts(ctx)).Waiting
		if waiting != 1 {
			t.Fatalf("%d jobs wait in the fork as they lay", waiting)
		}
		if err := trial.Drop(ctx); err != nil {
			t.Fatal(err)
		}
		if _, err := sqldb.Scalar[int64](ctx, trial, `select 1`); !errors.Is(err, tinystore.ErrClosed) {
			t.Fatalf("a dropped fork answered: %v", err)
		}
		if err := app.Drop(ctx); !errors.Is(err, tinystore.ErrInvalid) {
			t.Fatalf("a database that is no fork: %v", err)
		}
	})
}

// contract: SQL-94, SQL-96
func TestAnOpenKeepsACopyAndAnAdditiveMigrationIsNoWall(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := patient(t)
		files := map[string]string{"0001_orders.sql": forkOrders}
		ways.Must(sqldb.Open(ctx, store, "shop", sqldb.MigrationFiles(files)))
		week := "-- additive\nalter table orders add column week integer"
		more := map[string]string{"0001_orders.sql": forkOrders, "0002_week.sql": week}
		ways.Must(sqldb.Open(ctx, store, "shop", sqldb.MigrationFiles(more), sqldb.MigrationCopies(2)))
		ways.Must(sqldb.Open(ctx, store, "shop", sqldb.MigrationFiles(files)))
		more["0003_drop.sql"] = "-- additive\ndrop table orders"
		_, err := sqldb.Open(ctx, store, "shop", sqldb.MigrationFiles(more))
		if err == nil || !strings.Contains(err.Error(), "it drops the table orders") {
			t.Fatalf("a mark that is not so: %v", err)
		}
	})
}
