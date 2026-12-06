Arrival order for events of one time, as migration 0002 of records.db.

KEY. arrival = the head row id an event was appended in x 1024 + its place in that row.
- Head ids are AUTOINCREMENT. They are never reused, are shared by every stream and both heads, and are taken in the order commits write rows.
- A row holds at most 1024 events (ROW_EVENTS). So the key is unique and orders every event of records.db by when the store wrote it.
- An append writes its on-time rows before its late ones. For events of one time this is still the append's order. Within one append the newest on-time time only grows, so once an event of a time goes late, every later event of that time in the same append goes late too.
- The key exists in every head row today, so an append writes nothing new. Ids reach 2^53 before x1024 overflows an i64.

WHERE IT IS STORED.
- Heads: nothing new. A read or a packing knows each event's row id and its place in the row (head::parse), and makes the key from them.
- Blocks: a new 'arrivals' column in the block body, after 'times', written with put_ints. Block VERSION goes 2 -> 3. Packing sorts by (at, arrival), which is today's stable sort, and writes the column.
- Merges join what they join today. A merge keeps putting its members' events one member after another, in run order, and writes each event's arrival with it. Members do not overlap except at one shared time on a boundary, so run order is time order. Each member's events stay one contiguous range [start, start + held) of the holder's, and its place and a poll's cursor name that range (merge.rs publish_merge `begins`, MOVE_PLACES, MAKE_PLACE; poll.rs NEXT_SEGMENT, from = start + skip). So REC-07 keeps holding.
- A merge must not sort its members' events by (at, arrival). Take A = [.., x@T], on time and packed first, and B = [y@T, ..], late with an earlier arrival and packed later. Sorted, y lands in A's range and x in B's. A consumer that had polled A and holds cursor B:0 then gets x twice and never gets y.
- What can go. Equal times at a member boundary may lie out of arrival order inside the merged blocks. Reads put them right, because they sort by arrival, not by block id. So the waits a merge keeps today for order can go: merge.rs `passed`, `beside`, WRITTEN_AFTER, and the block-id condition in `in_time_order` (they came with dcc1376b and c790b5a0). A member is then left out of a run only when it overlaps the one before.
- Reads: Found.place becomes (at, arrival), and Kind leaves the order. That covers list/page and all/read_ahead, which share found(). Counts, top and aggregate do not depend on order.
- Polls: unchanged. A batch is part of one packed segment's own events. Packing sorted them by (at, arrival) and no merge reorders them, so within a batch equal times already come in arrival order. Batches still come in segment order.
- Tail: unchanged, and the key does not change it. A tail gives events as appends hand them to it after their commits: an append's on-time events before its late ones, which is also the key's order for one append. Two appends at once may reach a tail in another order than their commits. A tail cannot take back what it has given, so holding events by key would not fix that.
- REC-04 then goes back to arrival order for events of one time, across streams too, for every event appended after the upgrade, and it no longer needs to say which events are late. NOT-12 shrinks to what 0.1.0 packed.

HOW 0.1.0's FILES GET IT. Migration 0002 changes no table: its SQL is a comment, which SQLite runs as nothing. Its job is to make 0.1.0 refuse a file a newer program migrated (sqlite/migrate.rs: 'a newer program migrated it'). Otherwise 0.1.0 would read a version-3 block as corrupt and list it as damage, which a drop would then remove.
- Version-2 blocks stay as they are. Their events get a key made from where they lie: block id x 1024 + place - 2^62. A block also holds at most 1024 events.
- That key is below every new key, and among version-2 blocks it gives today's (block id, place) order. That is the order 0.1.0's reads give, because its merges only wrote blocks in that order.
- Heads waiting at the upgrade keep id x 1024 + place, so they come after old blocks for equal times, as today.
- So a read after the upgrade gives what 0.1.0 packed in exactly today's order, and everything appended after it in arrival order.
- A merge that takes a version-2 member writes those made-up keys into version-3 blocks, so their order does not move when the merge gives them new block ids. Nothing is rewritten at the upgrade, and old blocks leave with their keep (14 days unless the stream says).

TESTS IT NEEDS beside today's REC-04 and REC-07 tests.
- The case above: A polled to its end, then A and B merged, then a poll from B:0. It gives y once and never x again.
- A merge whose run shares a boundary time with a member packed earlier, with the block-id condition gone. The read gives the equal times in arrival order.
- A store of version-2 blocks and waiting heads, upgraded. It reads in today's order before any new append and after a merge that takes a version-2 member.

COST.
Setup: a throwaway test. 16,384 access-log events of one stream (a path with an id, a status, ms, a 16-hex request id, a message) made into one segment by pack::made_of. The arrival column is encoded per block with put_ints, plus 2 bytes for its length in the block header. These are payload bytes, not file bytes. Windows 11 Pro 10.0.26300, main 36b8b43d, debug build (it counts bytes, not time). Command: cargo test -p tinystore --lib records::block::tests::arrival_column -- --ignored --nocapture, with the scratchpad file arrival_column_measure.rs appended to records/block_tests.rs.

Bytes per event, in this order: the block payload; the arrival column as row id x 1024 + place; a dense sequence for comparison.
- A logger alone, rows of 64 in time order: 16.95; 0.14; 0.01.
- Four loggers, their rows interleaved: 16.94; 0.14; 0.14.
- A logger's threads, times off by up to 50 ms: 19.93; 1.33; 0.50.
- Audit, one event per append, three streams: 16.80; 0.01; 0.01.
- A backfill, times in no order: 17.90; 1.83; 1.83.

So the column adds 0.1-1% to a block for events appended in time order, about 7% when threads' times interleave, and about 10% for a backfill in no order.
- Appends: no extra byte and no extra statement.
- Packing: one more integer column per block of up to 1024 values, and the sort it already does. Merging: the same column carried through, with no sort added.
- Reads: one more integer column decoded per block fetched. Head rows are unchanged.

ALTERNATIVE. A dense per-event sequence: a counter in memory, started at open from the largest key in heads and blocks, plus a heads.arrival column added by 0002. It costs 8 bytes per head row and a query at open. It saves about 0.8 B per event, and only when threads' times interleave. So it is not worth it unless a round shows that such logs dominate.

Before deciding: a research round should measure file bytes b-tree by b-tree, and the packing, merging and read time with the extra column.