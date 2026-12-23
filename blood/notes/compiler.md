# What the compiler gets wrong

Blood 0.0.21, Linux x86-64. Each with the way round we use.

## A lock around a call that is generic over the same types

In a function with `<W: Portable + Storable, R: …>`, a closure given to
`Mutex.with` cannot call another function with those same parameters:
`mutex.with { mut c => f<W, R>(mut c) }` is refused with `block_expand`, "a
function whose body cannot be expanded here". What `f` takes does not matter,
a call generic over one plain `T` passes, and the message names no reason.

**Way round:** no closure. Keep the value in a `Channel` of one, take it out
with `recv` and send it back after.

## A handle a C call leaves at zero is a trap

A `@repr(transparent)` struct over one `priv raw: u64`, passed as `mut` to an
`extern service`, traps with `assertion_failed` if it is 0 after the call. The
trap names the calling function, its first line and nothing else. Seen with
`sqlite3_prepare_v3`, which gives no statement when the SQL has a mistake.
The guide says it of `CStr` only.

**Way round:** `mut raw: u64`, and wrap it once the call succeeded.

## A view of a string inside a list

Putting views of a list's strings into a `Vec<view str>` passes the checker and
then fails while lowering, with "BIR ownership rule LenderKilled":

    fn views(strings: Vec<str>) -> Vec<view str> {
        let views: Vec<view str> = []
        for i in 0..strings.len() {
            let one: view str = strings[i]
            views.push(one)
        }
        views
    }

`strings[i][..]`, a field `rows[i].text`, `for one in strings` and binding the
payload of an `Option<str>` with `is .Some(one)` all fail the same way. The
message points at the right line but does not say what to do.

**Way round:** a function that returns the view: `fn lent(text: str) -> view str
{ text }`, then `views.push(lent(strings[i]))`. For an `Option<str>` the function
must take the whole option. `records/columns/lent.blood` has both.

## A nested closure in a loop loses what the function around it uses later

`for … { answers.push(if alone { … } else { c.nested { mut inner => apply(mut inner, writes[i]) } }) }`
followed by a call of another closure parameter, `finish(mut c)?`, passes
`check` and is then refused by every test: "UseUninit: reading from an
uninitialized or already-moved slot" at `finish`.

**Way round:** put the call with the closure in a function of its own.
**Worth knowing:** a green `check` is not enough, the refusal comes from the
step after it.

## A function that returns views and also changes a parameter

    fn narrowed(shared: Shared, body: [u8], mut expander: Expander) -> Block { … }

    let block = narrowed(shared, body, mut expander)?
    block.events(mut expander)?

`Block` holds views of `shared` and `body` only, and the checker sees that. The
lowering believes it also borrows `expander` and refuses the second line with
"LenderKilled". `from { shared, body }` on the function does not help.

**Way round:** a function that returns views takes nothing `mut`. Open the block
in one function and change the expander in the next.

## A test that reads the real clock may be refused

`std.perf.now_ns` in a test ends with "a foreign call answers only a program
run, not compile-time evaluation", whatever the test provides, `std.sys.Host`
included. The checker decides by itself where a test runs, and one without
tasks or C runs in its own machine. **Way round:** have such a test start tasks,
or give the time as an argument.

## A generic type that holds itself checks but does not build

`Turn<W, R>` with a `Vec<Answered<W, R>>` in it, and in `Answered` a
`Sink<Turn<W, R>>`: `blood check` is green, `blood test` and `blood build` end
with "unsupported link: generic_in_concrete" for every function near it.
**Way round:** none that keeps the shape. It cost us a faster way to wake the
callers of a commit, see `gaps.md`.
