# Tables and queries

Use `db.table` when a query changes based on request filters, or when you want typed inserts and upserts. For fixed SQL or complex window functions, use `db.all`, `db.one`, and `db.scalar`.

```ts
interface Order {
	id: number
	user_id: number
	total: number
	status: string
	created_at: number
}

const orders = db.table<Order>('orders')
const open = await orders.where({ user_id: userId, status: ['pending', 'paid'] }).orderBy('id', 'desc').limit(20).all()
```

```python
@dataclass
class Order:
    id: int
    user_id: int
    total: int
    status: str
    created_at: int


orders = db.table("orders", Order)
open_orders = await orders.where(user_id=user_id, status=["pending", "paid"]).order_by("id", "desc").limit(20).all()
```

```go
type Order struct {
	ID        int64
	UserID    int64
	Total     int64
	Status    string
	CreatedAt int64
}

orders := sqldb.OpenTable[Order](db, "orders")
open, err := orders.Where(sqldb.Eq{"user_id": userID, "status": []string{"pending", "paid"}}).
	OrderBy("id", sqldb.Desc).Limit(20).All(ctx)
```

```rust
#[derive(Serialize, Deserialize)]
struct Order {
    id: i64,
    user_id: i64,
    total: i64,
    status: String,
    created_at: i64,
}

let orders = db.table::<Order>("orders");
let open = orders
    .filter(sql::eq("user_id", &user_id))
    .filter(sql::is_in("status", &["pending", "paid"]))
    .order_by("id", Direction::Desc)
    .limit(20)
    .all()?;
```

## Insert and upsert rows

```ts
const user = await users.insert({ email: 'ada@example.com', plan: 'pro' }) // as the file keeps it: id, defaults
await users.insert([{ email: 'bob@example.com' }, { email: 'eve@example.com' }]) // one write, all or none

await users.upsert({ id: 1, email: 'ada@example.com', plan: 'team' }, { conflict: 'id', update: ['plan'] })
await users.upsert(fromBilling, { conflict: 'id', update: ['plan', 'seats'] }) // one statement, all or none
```

```python
user = await users.insert({"email": "ada@example.com", "plan": "pro"})  # as the file keeps it: id, defaults
await users.insert([{"email": "bob@example.com"}, {"email": "eve@example.com"}])  # one write, all or none

await users.upsert(User(id=1, email="ada@example.com", plan="team"), conflict="id", update=["plan"])
await users.upsert(from_billing, conflict="id", update=["plan", "seats"])  # one statement, all or none
```

```go
user, err := users.Insert(ctx, User{Email: "ada@example.com", Plan: "pro"}) // as the file keeps it
_, err = users.InsertMany(ctx, []User{{Email: "bob@example.com"}, {Email: "eve@example.com"}})

_, err = users.Upsert(ctx, User{ID: 1, Email: "ada@example.com", Plan: "team"}, sqldb.Conflict("id"), sqldb.Update("plan"))
_, err = users.UpsertMany(ctx, fromBilling, sqldb.Conflict("id"), sqldb.Update("plan", "seats"))
```

```rust
let user = users.insert(&User { id: 1, email: "ada@example.com".into(), plan: "pro".into() })?;
users.insert_all(&[bob, eve])?; // one write, all or none

users.upsert(&User { id: 1, email: "ada@example.com".into(), plan: "team".into() }, Upsert::on(["id"]).update(["plan"]))?;
users.upsert_all(&from_billing, Upsert::on(["id"]).update(["plan", "seats"]))?; // one statement, all or none
```

Multi-row inserts and upserts run as one statement, all or none. If a key repeats in an upsert's list, the last row wins. A statement holds at most 32,766 values, so split large lists.

Pass `where` to `upsert` to check ownership, so a request with someone else's id cannot overwrite their row.

## Filter, join, update, and delete

`where` (`filter` in Rust) chains conditions with `and` and returns a new query.

| Condition             | TypeScript                        | SQL written                                    |
|-----------------------|-----------------------------------|------------------------------------------------|
| equal                 | `{ status: 'paid' }`              | `"status" = ?`                                 |
| one of a list         | `{ status: ['paid', 'pending'] }` | `"status" in (select value from json_each(?))` |
| null                  | `{ deleted_at: null }`            | `"deleted_at" is null`                         |
| any SQL               | `` sql`total >= ${1000}` ``       | `total >= ?`                                   |
| or                    | `sql.or(sql`…`, { user_id: 1 })`  | `(… or "user_id" = ?)`                         |
| JSON list holds value | `sql.has('tags', 'urgent')`       | `exists (select 1 from json_each(…))`          |

In TypeScript, `undefined` in a condition fails instead of matching all rows. Lists of any length send one parameter via `json_each`. `orderBy` and `groupBy` quote column names so request input cannot inject SQL.

```ts
const totals = await orders
	.select<{ user_id: number; total: number }>('user_id, sum(total) as total')
	.groupBy('user_id')
	.having(sql`sum(total) > ${1000}`)
	.all()

const withEmail = await db
	.table('orders as o')
	.join('users as u', 'u.id = o.user_id')
	.select<{ id: number; email: string }>('o.id, u.email')
	.where({ 'o.status': 'paid' })
	.all()
```

```python
totals = await (
    orders.select("user_id, sum(total) as total").group_by("user_id").having(sql("sum(total) > ?", 1000)).all()
)

with_email = await (
    db.table("orders as o").join("users as u", "u.id = o.user_id").select("o.id, u.email").where({"o.status": "paid"}).all()
)
```

```go
type Total struct {
	UserID int64
	Total  int64
}

totals, err := sqldb.Select[Total](orders, "user_id, sum(total) as total").
	GroupBy("user_id").Having(sqldb.SQL("sum(total) > ?", 1000)).All(ctx)
```

```rust
#[derive(Deserialize)]
struct Total {
    user_id: i64,
    total: i64,
}

let totals = orders
    .select::<Total>("user_id, sum(total) as total")
    .group_by(["user_id"])
    .having(sql!("sum(total) > ?", 1000))
    .all()?;
```

`join` takes a table name or handle. A handle respects `deleted` and `visible` rules. A name also reads deleted rows, and fails for a table opened with `visible`.

```ts
await orders.where({ id: orderId, user_id: userId }).update({ status: 'paid' })
await orders.where(sql`created_at < ${cutoff}`).delete()
```

```python
await orders.where(id=order_id, user_id=user_id).update(status="paid")
await orders.where("created_at < ?", cutoff).delete()
```

```go
_, err = orders.Where(sqldb.Eq{"id": orderID, "user_id": userID}).Update(ctx, sqldb.Set{"status": "paid"})
_, err = orders.Where(sqldb.SQL("created_at < ?", cutoff)).Delete(ctx)
```

```rust
orders
    .filter(sql::eq("id", &order_id))
    .filter(sql::eq("user_id", &user_id))
    .update([("status", sql::value("paid"))])?;
orders.filter(sql!("created_at < ?", cutoff)).delete()?;
```

`update` and `delete` refuse calls with no condition, or with `limit`, `offset`, `orderBy`, `groupBy`, `select`, or `include`. Use raw SQL when you intend to change every row.

## Page results and stream with each

Use `list` for cursor paging, passing the returned `next` bookmark as `after` for the next page. Always end your sort with a unique column, such as `created_at` then `id`, so pages never skip or repeat rows.

```ts
const newest = orders.where({ user_id: userId }).orderBy('id', 'desc')
const page = await newest.list({ limit: 50 })
const next = await newest.list({ limit: 50, after: page.next }) // page.next is undefined after the last page
```

```python
newest = orders.where(user_id=user_id).order_by("id", "desc")
page = await newest.list(limit=50)
nxt = await newest.list(limit=50, after=page.next)  # page.next is None after the last page
```

```go
newest := orders.Where(sqldb.Eq{"user_id": userID}).OrderBy("id", sqldb.Desc)
page, err := newest.List(ctx, sqldb.Limit(50))
next, err := newest.List(ctx, sqldb.Limit(50), sqldb.After(page.Next)) // page.Next is "" after the last page
```

```rust
let newest = orders.filter(sql::eq("user_id", &user_id)).order_by("id", Direction::Desc);
let page = newest.list(50, None)?;
let next = newest.list(50, page.next.as_deref())?; // page.next is None after the last page
```

`list` refuses queries that already have `limit` or `offset`.

Use `each` to export large tables without loading every row into memory.

```ts
for await (const order of orders.orderBy('id').each()) {
	await exportRow(order)
}
```

```python
async for order in orders.order_by("id").each():
    await export_row(order)
```

```go
for order, err := range orders.OrderBy("id", sqldb.Asc).Each(ctx) {
	if err != nil {
		return err
	}
	if err := exportRow(order); err != nil {
		return err
	}
}
```

```rust
for order in orders.order_by("id", Direction::Asc).each()? {
    export_row(&order?)?;
}
```

One read snapshot (a fixed view of the database) lasts at most 5 seconds.

| Walk kind                                           | Past 5 seconds                               |
|-----------------------------------------------------|----------------------------------------------|
| ordered by column names with a unique column last   | opens a new snapshot after the last row sent |
| ordered by SQL, unordered, or raw `db.each`         | fails with `limit`, use `list` instead       |
| ends on a value shared by many rows at snapshot end | fails with `limit` to avoid skipping rows    |

Inside a transaction, `each` loads rows like `all`. Break out of the loop to free the reader.

## Include child rows

`include` loads a short list of child rows for each parent row in one statement.

```ts
const latest = db
	.table('orders as o')
	.select<{ id: number; total: number }>('o.id, o.total')
	.where('o.user_id = u.id')
	.orderBy('o.id', 'desc')
	.limit(3)

const customers = await db.table<User & { orders: { id: number; total: number }[] }>('users as u')
	.include('orders', latest)
	.where({ 'u.plan': 'team' })
	.all()
// [{ id: 1, email: 'ada@example.com', plan: 'team', orders: [{ id: 2, total: 300 }, { id: 1, total: 1200 }] }]
```

```python
latest = (
    db.table("orders as o")
    .select("o.id, o.total")
    .where("o.user_id = u.id")
    .order_by("o.id", "desc")
    .limit(3)
)

customers = await db.table("users as u").include("orders", latest).where({"u.plan": "team"}).all()
# [{'id': 1, 'email': 'ada@example.com', 'plan': 'team', 'orders': [{'id': 2, 'total': 300}, {'id': 1, 'total': 1200}]}]
```

```go
type OrderLine struct {
	ID    int64
	Total int64
}

type Customer struct {
	User
	Orders []OrderLine
}

latest := sqldb.Select[OrderLine](sqldb.OpenTable[Order](db, "orders as o"), "o.id, o.total").
	Where(sqldb.SQL("o.user_id = u.id")).OrderBy("o.id", sqldb.Desc).Limit(3)

customers, err := sqldb.OpenTable[Customer](db, "users as u").
	Include("orders", latest).Where(sqldb.Eq{"u.plan": "team"}).All(ctx)
```

```rust
#[derive(Serialize, Deserialize)]
struct OrderLine {
    id: i64,
    total: i64,
}

#[derive(Deserialize)]
struct Customer {
    id: i64,
    email: String,
    orders: Vec<OrderLine>,
}

let latest = db
    .table::<Order>("orders as o")
    .select::<OrderLine>("o.id, o.total")
    .filter("o.user_id = u.id")
    .order_by("o.id", Direction::Desc)
    .limit(3);

let customers = db.table::<Customer>("users as u").include("orders", &latest).filter(sql::eq("u.plan", "team")).all()?;
```

The included query must correlate to the outer alias in `where`, name its columns in `select`, and set a `limit`. Values stay exact via SQLite `quote()`. Add an index on `(user_id, id)` so it does not scan.

## Read across several databases

`store.reader` joins up to 10 databases in one read-only statement. Qualify tables as `db.table`, or quote names like `"my-app".notes`.

```ts
const lms = await store.database('lms', { migrations: lmsMigrations })
const university = await store.database('university')
const both = store.reader([lms, university])

const enrolled = await both.all<{ title: string; since: number }>`
	select c.title, e.created_at as since
	from lms.enrolments e
	join university.courses c on c.id = e.course_id
	where e.user_id = ${userId}
	order by since desc`
```

```python
lms = await store.database("lms", migrations=lms_migrations)
university = await store.database("university")
both = store.reader([lms, university])

enrolled = await both.all(
    Enrolled,
    """
    select c.title, e.created_at as since
    from lms.enrolments e
    join university.courses c on c.id = e.course_id
    where e.user_id = ?
    order by since desc
    """,
    user_id,
)
```

```go
lms, err := sqldb.Open(ctx, store, "lms", sqldb.Migrations(lmsMigrations))
university, err := sqldb.Open(ctx, store, "university")
both, err := sqldb.OpenReader(ctx, store, lms, university)

enrolled, err := sqldb.All[Enrolled](ctx, both, `
	select c.title, e.created_at as since
	from lms.enrolments e
	join university.courses c on c.id = e.course_id
	where e.user_id = ?
	order by since desc`, userID)
```

```rust
let lms = store.database("lms").migrations(lms_migrations).open()?;
let university = store.database("university").open()?;
let both = store.reader([&lms, &university])?;

let enrolled: Vec<Enrolled> = both.all(sql!(
    "select c.title, e.created_at as since
     from lms.enrolments e
     join university.courses c on c.id = e.course_id
     where e.user_id = ?
     order by since desc",
    user_id
))?;
```

`store.reader` cannot write, cannot join a transaction, and does not read `kv.db` or `jobs.db`. Each database is read at the moment the statement touches it, not one shared commit. A database named `temp` cannot join a reader.

## Use FTS5 and R*Tree

Each database includes SQLite's FTS5 full-text index and R*Tree spatial index. Create them with virtual tables and triggers in a migration.

Quote user input before passing it to FTS5 `match`, or text like `wine AND (` fails with a syntax error.

```ts
const phrase = (text: string) =>
	text.split(/\s+/).filter(Boolean).map(word => `"${word.replaceAll('"', '""')}"`).join(' ')
phrase('cafe lisbon') // '"cafe" "lisbon"': both words, anywhere
```

```python
def phrase(text: str) -> str:
    return " ".join('"' + word.replace('"', '""') + '"' for word in text.split())
```

```go
func phrase(text string) string {
	words := strings.Fields(text)
	for i, word := range words {
		words[i] = `"` + strings.ReplaceAll(word, `"`, `""`) + `"`
	}
	return strings.Join(words, " ")
}
```

```rust
fn phrase(text: &str) -> String {
    text.split_whitespace().map(|word| format!("\"{}\"", word.replace('"', "\"\""))).collect::<Vec<_>>().join(" ")
}
```

Use FTS5 for small tables, snippets, or `NEAR`. Use [Search](../search/README.md) for typos, vectors, fast top-k on millions of rows, or pre-ranking filters. R*Tree stores 32-bit floats rounded outwards, so compare the table's exact `lat` and `lon` when edges matter.

## Limits and defaults

| What                        | Limit or default                                  |
|-----------------------------|---------------------------------------------------|
| Values in one SQL statement | 32,766                                            |
| `each` snapshot duration    | 5 seconds max                                     |
| Databases in `store.reader` | 10 max                                            |
| Reader pool connections     | 1 per CPU core (4 to 16), idle closed after 1 min |
| `include` child query       | must set `where` link, `select`, and `limit`      |

## See also

- [SQL](README.md): opening databases, transactions, and errors.
- [History, undo, and forks](history-and-undo.md): `deleted`, `version`, and `history`.
- [Row visibility](visibility.md): restrict rows per viewer on a handle.
- [Search](../search/README.md): fast full-text and vector search.
