p='GATES.md'
s=open(p,encoding='utf-8').read()
anchor="## Jobs\n"
assert s.count(anchor)==1
block='''## Locks

- a key is held by one holder at a time and given to the next in line when it is let go, a later lease's fence larger — `a_key_is_held_by_one_holder_at_a_time_and_given_on_when_let_go` in `kv::locks`; `a key is held by one holder at a time, the next in line given it when it is let go` in `sdk/js/test/locks.test.ts`
- waiters are served in the order they came — `waiters_are_served_in_the_order_they_came` in `kv::locks`
- a key still held past a hold's wait is `in use`, and a hold that would not wait says the key is held — `a_key_still_held_after_the_wait_is_in_use` in `kv::locks`, `a_hold_answers_once_the_key_is_given_and_a_hold_that_would_not_wait_says_it_is_held` in `wire::locks`
- `max_hold` revokes a lease, gives the key on and fails the hold `lost`, though its function succeeded — `max_hold_revokes_a_lease_gives_the_key_on_and_fails_the_hold_lost` in `kv::locks`; `maxHold revokes a lease, gives the key on and fails the hold LostError` in `sdk/js/test/locks.test.ts`
- a hold inside its own hold of the key, or inside a transaction, is refused at once — `a_hold_inside_its_own_hold_or_inside_a_transaction_is_invalid` in `kv::locks`; `a hold inside its own hold of the key, or inside a transaction, is InvalidError` in `sdk/js/test/locks.test.ts`
- fences grow with every lease and across a restart, whatever the clock does — `fences_grow_with_every_lease_and_across_a_restart` in `kv::locks`
- a semaphore admits its limit a key, and its lease has no fence — `a_semaphore_admits_its_limit_a_key_and_a_lock_of_its_name_is_another` in `kv::locks`, `a_semaphore_held_over_the_wire_has_no_fence_and_names_are_checked` in `wire::locks`
- a panic lets the key go — `a_panic_lets_the_key_go` in `kv::locks`
- closing the store ends every lease and answers every waiter `closed` — `closing_the_store_ends_every_lease_and_answers_every_waiter` in `kv::locks`
- a lease through a connection lasts its ttl from its last renewal, and one that ran out is never renewed nor lets go of the key another holds — `a_lease_through_a_connection_lasts_its_ttl_from_its_last_renewal` in `kv::locks`; `a lease renewed by this program outlives its ttl` in `sdk/js/test/locks.test.ts`
- a request asked again answers the lease it was given, or takes over its place in line — `a_request_asked_again_answers_its_lease_or_takes_over_its_place_in_line` in `kv::locks`, `a_lease_outlives_its_connection_and_its_request_asked_again_answers_it` in `wire::locks`
- a cancelled hold leaves its line and takes nothing — `a_cancelled_waiter_leaves_its_line` in `kv::locks`, `a_cancelled_hold_leaves_the_line_and_is_answered_cancelled` in `wire::locks`

'''
s=s.replace(anchor, block+anchor)
open(p,'w',encoding='utf-8',newline='\n').write(s)
print('ok')
