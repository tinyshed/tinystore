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
