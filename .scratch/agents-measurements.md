## Measurements

**A measurement is a number with its environment, or it is an anecdote.** Every
figure in `docs/`, `plan/` and research carries what produced it — machine or
container, versions, fixture, sample count — and the command that reproduces
it. A candidate is compared against what it replaces on identical input, in
the same run. The number is evidence; the story about why is a hypothesis
until a second measurement separates it from the alternatives.

**A storage measurement is a division of the file, not a total**: a change
that claims to save space says which object it took the bytes from and which
it gave them to, b-tree by b-tree.

**A payload's size is not a file's size.** SQLite stores rows in fixed pages,
so every codec result is reported twice: bytes a sample in the payload, and
bytes a sample in a real file.

