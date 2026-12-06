# Review findings, batch blobs

Found at f2c639f8 by a reader and confirmed by a skeptic. 7 findings.

## jobs-blobs-3 [high] Blobs' revision counter is never reloaded when a copy becomes home: clears stop hiding old files and new writes into a marked folder vanish
`crates/tinystore/src/blobs/engine.rs:320`

**Scenario.** Node B opens files while blobs.db is a copy, so `recover()` is skipped and `revision` stays 0. The old home had a marked clear of `users/42/` at revision 90,000 (a folder over 10,000 files, still being deleted by maintenance). B takes over, and a user uploads `users/42/new.png`. next_revision gives 1 and writes meta revision=1. The row's revision 1 <= 90,000, so `get` returns nothing at once and maintenance deletes it, though `put` returned Ok. Separately, a later `clear()` of a folder over 10,000 files on B marks revision ~2. Old rows with revisions up to 90,000 are not hidden, and DROP_HIDDEN removes only rows <= 2. The clear returns Ok but the folder's files stay. The lowered meta mark survives restarts.

**Evidence.** engine.rs:182 `revision: AtomicI64::new(0)`. engine.rs:191-193: recover runs only when `!is_copy()`, and engine.rs:238 is the only load of the mark. engine.rs:320-323: `fetch_add` then `update meta set value = ?1` overwrites the stored high-water mark with the smaller number. engine.rs:139-141: applied clears `sets` only. replication/node.rs:500-502: become_home, then store.applied, and nothing reloads it. change.rs:16-21: hidden is `f.revision <= c.revision`. list.rs:105-111: a large clear marks with next_revision. maintain.rs:22-25: DROP_HIDDEN is `revision <= ?4`.

**Suggested fix.** Keep the revision in the file. Take it with `update meta set value = value + 1 where name='revision' returning value` inside the write (it is on the writer anyway), or reload it, and the ids block, whenever the file becomes home. Never write the mark lower than it is (`where value < ?1`).

**The skeptic.** The revision counter lives only in memory. It loads in recover(), which is skipped while blobs.db is a copy, and nothing reloads it on a live takeover: become_home is followed by store.applied, and Blobs::applied clears only `sets`. The first write after the takeover takes revision 1 and overwrites the stored high-water mark unconditionally, so a restart keeps the lowered mark. A clear mark the old home left pending at revision N then hides every new write under that folder, and maintenance deletes those files although put returned Ok. A large clear made after the takeover marks a small revision, so it neither hides nor removes the older files, and its mark is dropped.

## jobs-blobs-6 [medium] On Windows a far expiry panics every head, get and list of the file; a far ttl fails every put as 'a grouped write panicked'
`crates/tinystore/src/blobs/engine.rs:355`

**Scenario.** A program calls files.expire("report.csv", Duration::MAX) to mean never, or a wire client sends BLOBS_EXPIRE or a write with a ttl in u64 ms past ~9.1e14 (about year 30,800). expire_after saturates and commits expires = i64::MAX. On Windows, every later head/get/list of that path or folder runs `UNIX_EPOCH + Duration::from_millis(i64::MAX)`. SystemTime there is i64 100-ns intervals since 1601, so the add panics with 'overflow when adding duration to instant' on the caller's or session's thread, and keeps doing so while the row lasts. A store written on Linux and restored on Windows hits the same panics. A set opened with such a ttl panics inside every put's write closure, which the group turns into Internal. Linux and macOS do not panic.

**Evidence.** engine.rs:355-357: `SystemTime::UNIX_EPOCH + Duration::from_millis(u64::try_from(millis).unwrap_or(0))` with no clamp. info.rs:82: `expires: self.expires.map(Blobs::time)` in FileRow::info, used by head_of (files.rs:231), StoredFile::of (read.rs:126) and page (list.rs:152). files.rs:332-339: expire_after commits `now.saturating_add(after)` unchecked. files.rs:213-215: expiry saturates. change.rs:56: Version::info in the write closure. wire/blobs.rs:203-205: `Duration::from_millis(ttl)` from the client. jobs avoids this with clock::from_unix_millis, which clamps to 9999 (clock.rs).

**Suggested fix.** Use crate::clock::from_unix_millis in Blobs::time. Refuse or clamp a ttl/expire past year 9999 as `invalid` before the write, as jobs' call.rs does with EARLIEST..LATEST.

**The skeptic.** Blobs::time does not clamp. expire() and ttl saturate to i64::MAX ms, and every head, get and list of that file then runs `UNIX_EPOCH + Duration::from_millis(i64::MAX)`. Windows' SystemTime is i64 100-ns intervals since 1601, so checked_add returns None past about 9.1e14 ms, and Add panics with 'overflow when adding duration to instant'. Linux's i64 seconds hold it. The codebase states this trap itself in clock::from_unix_millis, which jobs, kv and metrics use and blobs does not. A set opened with such a ttl panics inside each put's write closure, through Version::info, which group.rs catches. A wire client can send the ttl as u64 ms. Not run on Windows here; the trace is from the code and std's Windows SystemTime.

## jobs-blobs-7 [low] if_match compares only the content hash, so two writes that read one ETag both succeed when the bytes are equal (BLOB-04)
`crates/tinystore/src/blobs/change.rs:100`

**Scenario.** Editors A and B both head `invoice.pdf` (ETag E). A writes `if_match(E).meta("name","A.pdf").put(same bytes)` to rename the file for display. B writes `if_match(E).meta("name","B.pdf").put(same bytes)`. Both succeed and A's change is silently lost, though BLOB-04 says one MUST conflict. Content-type edits are lost the same way. A file deleted and re-created with the same bytes also passes a stale if_match, though the guide says a file 'deleted since' is a conflict. copy/rename with if_match share the check.

**Evidence.** info.rs:88-103: etag_of and matches are the SHA-256 alone. change.rs:100-105: holds_etag accepts any live row whose sha256 matches. change.rs:109-112: Condition::holds. files.rs:315-316: delete. files.rs:280: copy_to uses the same condition. Each write's row gets a new `revision` (change.rs:185), but the precondition never looks at it.

**Suggested fix.** Make the precondition token version-specific: an ETag of sha256 plus revision (or modified), or compare a revision the caller got with the head. Alternatively keep the content ETag for HTTP caching and add a separate version for if_match.

**The skeptic.** The if_match check compares only the SHA-256 of the bytes. Two writes that read ETag E and both put the same bytes with different meta or content type both succeed. A file deleted and re-created with the same bytes also passes a stale if_match. integrity.md says a file 'changed ... or deleted since' is a conflict, and BLOB-04 says one of two such writes MUST conflict. The content-only ETag is intended for HTTP caching (serving.md), but nothing says if_match ignores meta, type or a re-creation. The impact is limited to lost metadata: the bytes are the ones the caller read.

## jobs-blobs-8 [low] After a whole read fails corrupt, reading the same StoredFile again returns the changed bytes unchecked (BLOB-02)
`crates/tinystore/src/blobs/read.rs:189`

**Scenario.** A file's object bytes rotted. file.read_all() fails corrupt on its last chunk, as designed. A caller that retries the read on the same handle (a generic retry on I/O errors, or read_all called again) seeks to 0 and reads to the end. Every chunk now lies at or below `hashed`, so check() returns Ok without hashing and read_all returns the damaged body as good. A single read() retried after the error returns the held-back tail the same way.

**Evidence.** read.rs:189: `self.hashed = end;` is set before the comparison on read.rs:190, so a failed check leaves hashed = size. read.rs:184: `if self.position > self.hashed || end <= self.hashed { return Ok(()) }` then skips every re-read. read.rs:147-150: read_all seeks to 0 and reads through the same check.

**Suggested fix.** Remember a failed check, for example with a `corrupt` flag, and fail every later read that reaches the end. Or advance `hashed` only after the comparison passes.

**The skeptic.** check() moves `hashed` to the end before comparing. When the last chunk fails, hashed == size and position stays at that chunk. read_all() seeks to 0 again, and every later chunk has end <= hashed, so check returns Ok without hashing. A second read_all on the same StoredFile returns the damaged body as good, and a single read() retried after the error returns the held-back tail the same way. This needs a caller that reuses the handle after a corrupt error.

## jobs-blobs-10 [low] An upload whose rename into objects/ succeeded but whose directory sync failed leaves its file there forever
`crates/tinystore/src/blobs/upload.rs:184`

**Scenario.** With durability Full, an upload's rename into objects/1a3/ succeeds, then the fan directory's sync fails (EIO, or a failure shared through DirSync from another caller's sync). place() returns Err before `placed = true`. finish() calls remove_bytes. That removes uploads/<id>, already gone, so NotFound counts as removed, and let_go(id) follows. The settled mark moves past the id. No content row names the file, recover() only walks ids above settled, and remove_unnamed only walks content rows, so the bytes stay on disk for good. Every upload that waited on that failed sync leaks the same way.

**Evidence.** disk.rs:104-113: rename, then `self.sync_dir(self.fan_dir(fan))` returns the error. upload.rs:184-185: `self.files.blobs.disk.place(id)?; self.placed = true;`. upload.rs:289-299: when !placed, remove_upload (disk.rs:180-182 uses remove(), which treats NotFound as Ok) then let_go. engine.rs:245-249: recover walks only fans above settled. maintain.rs:127-149: remove_unnamed reads `contents where names = 0`.

**Suggested fix.** Mark the upload placed as soon as the rename succeeds, before the sync, so that a failure removes objects/<id> or doubts the id.

**The skeptic.** place() renames the upload into objects/ and then syncs the fan directory. If the sync fails, it returns Err before `placed = true`. finish() then calls remove_bytes, which removes uploads/<id>; that file is already gone, so remove() counts NotFound as removed, and let_go(id) follows. The settled mark later moves past the id. The object file has no content row, and nothing walks objects/ at or below the mark: recover walks only fans above settled, and remove_unnamed walks content rows. So the bytes stay on disk for good. This needs Full durability and a failed directory fsync (EIO, or a failure DirSync shares) after a successful rename.

## jobs-blobs-11 [low] Opening blobs fails while an orphaned object file cannot be removed, though the upload sweep beside it is tolerated (Windows)
`crates/tinystore/src/blobs/engine.rs:266`

**Scenario.** On Windows a process dies after renaming an upload into objects/ and before its commit. It restarts while Defender, a backup agent or an indexer holds that new file without FILE_SHARE_DELETE. recover() tries to remove it, gets a sharing violation, and the `?` fails Blobs::of. Every store.files(..).open() then returns an io error until the other program lets go, instead of opening and leaving the orphan for maintenance (BLOB-06). The code tolerates exactly this for uploads/, and retries it for the rename in place().

**Evidence.** engine.rs:240-244: a sweep_uploads failure only warns ('keeps no store from opening'). engine.rs:246-247 and 265-267: remove_unnamed_in, then `self.disk.remove_object(id)?;`, propagate to Blobs::of (engine.rs:191-193). disk.rs:25,104-109 retry a rename that a scanner holds.

**Suggested fix.** Log and keep the id doubtful (ids.doubt) when an orphan will not go at open, and let maintenance remove it, as for uploads.

**The skeptic.** The code asymmetry is real. At open, recover propagates a failure to remove an orphan in objects/, which fails Blobs::of and so every files(..).open(), while a failure to sweep uploads/ only logs. The step the scenario needs is unproven: another program must hold that particular orphan without FILE_SHARE_DELETE at the moment the store reopens after a crash in the narrow window between rename and commit. The failure is also transient, since the next open retries recover. Failing the open is also one way to keep BLOB-06 and to avoid a leak, because maintenance never walks objects/.

## runtime-9 [low] Opening files on a store beside its holder creates blobs/, blobs/uploads and blobs/objects in the holder's directory (STORE-01)
`crates/tinystore/src/blobs/engine.rs:165`

**Scenario.** A server holds ./data and has never used blobs. A Rust tool opens `Store::open_beside("./data")` and calls `store.files("x").open()`. It gets `not_found`, which is right, but three directories now exist in the server's store, made by a guest that must make nothing.

**Evidence.** blobs/engine.rs:162-168 claims DIR and runs `create_dir_all` on blobs/, uploads and objects before `store.open_file` (line 171). The beside guard is only in store.rs:326-331 (`if self.inner.beside { if !path.exists() { return Err(not_found) } … }`), and it covers files, not directories. CONTRACTS.md:22 STORE-01: a guest 'makes no file it does not hold'. CONTRACTS.md:239 CLI-01.

**Suggested fix.** In `Blobs::of`, when `store.is_beside()`, skip the `create_dir_all` calls and let `open_file`'s `not_found` answer. Or move directory creation into a `Store` method that refuses on a beside store.

**The skeptic.** On a beside store, the public `store.files(name).open()` reaches Blobs::of, which claims the name and runs create_dir_all on blobs/, blobs/uploads and blobs/objects before open_file. The beside guard that refuses with NotFound lives only in open_file, so the call fails but the three directories already exist in the holder's directory. STORE-01 says a guest makes no file it does not hold. The STORE-01 test checks this for jobs.db only, not for blobs.
