use serde::{Deserialize, Serialize};
use tinystore::jobs::Run;
use tinystore::{Options, Store, sql};

#[derive(Serialize, Deserialize)]
struct Order {
    id: i64,
    item: String,
}

#[derive(Serialize, Deserialize)]
struct Email {
    order: i64,
}

const ORDERS: &str = "create table orders (id integer primary key, item text not null)";

fn main() -> tinystore::Result<()> {
    let store = Store::open("data", Options::default())?; // one process holds a directory: open once, clone the store
    let db = store.database("app").migrations([("0001_orders.sql", ORDERS)]).open()?;
    let emails = db.queue::<Email>("emails").open()?; // from db, so that it commits with db's rows

    db.tx(|tx| -> tinystore::Result<()> {
        let id: i64 = tx.scalar(sql!("insert into orders (item) values (?) returning id", "book"))?;
        tx.with(&emails).add(&Email { order: id })?; // both are saved, or neither
        Ok(())
    })?;

    let send = |email: Email, _run: &Run| -> tinystore::Result<()> {
        let order: Option<Order> = db.one(sql!("select * from orders where id = ?", email.order))?;
        println!("sent {}", order.map(|order| order.item).unwrap_or_default());
        Ok(())
    };
    emails.run_due(send)?; // a script or a test: runs what is due, then goes on
    // a server: let worker = emails.work(send)?, and worker.stop() at its end
    store.close()
}
