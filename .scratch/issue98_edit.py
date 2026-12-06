import io

def edit(path, pairs):
    s = open(path, encoding='utf-8').read()
    for old, new in pairs:
        assert old in s, (path, old[:60])
        s = s.replace(old, new, 1)
    open(path, 'w', encoding='utf-8', newline='\n').write(s)

M = 'crates/tinystore/src/metrics/'

edit(M + 'snapshot/paging.rs', [
("""/// How far a page lets a series go:""",
"""/// What a page of an aggregate takes: its groups, and where the page after
/// it begins; or the name and labels of its first group alone, of more
/// series than a page holds, which an `op` that adds reads in parts.
#[derive(Debug)]
pub(in crate::metrics) enum PageTaken {
    Groups(Vec<TakenGroup>, Option<GroupPlace>),
    Wide((String, Labels)),
}

/// The stretch of a group of more series than a page holds that a part of
/// its series is taken over.
#[derive(Clone, Copy, Debug)]
pub(in crate::metrics) struct Wide<'a> {
    pub(in crate::metrics) group: &'a (String, Labels),
    /// Where the page begins in the group.
    pub(in crate::metrics) at: i64,
    pub(in crate::metrics) to: i64,
    /// The buckets with samples the page may hold, each series taken as far
    /// as its share of a page's bounds goes; none takes the stretch whole.
    pub(in crate::metrics) left: Option<usize>,
}

/// One part of such a group: its series among those found from an id on,
/// each up to `end`, the id the next part's series are found from, and the
/// first group after it met among them.
#[derive(Debug)]
pub(in crate::metrics) struct WidePart {
    pub(in crate::metrics) members: Vec<Taken>,
    pub(in crate::metrics) end: i64,
    pub(in crate::metrics) beyond: Option<i64>,
    pub(in crate::metrics) after: Option<(String, Labels)>,
}

/// How far a page lets a series go:"""),
("""    ) -> Result<(Vec<TakenGroup>, Option<GroupPlace>)> {
        let mut paging = paging.clone();
        loop {
            let (page, next) = self.groups_once(asked, shape, &paging, budget)?;
            match next {
                Some(next) if page.is_empty() => {
                    crate::cancel::check(|| "an aggregate".to_owned())?;
                    // the page holds nothing of the groups it passed over
                    budget.reset();
                    paging.from = Start::Group(next);
                }
                next => return Ok((page, next)),
            }
        }
    }
""",
"""    ) -> Result<PageTaken> {
        let mut paging = paging.clone();
        loop {
            match self.groups_once(asked, shape, &paging, budget)? {
                PageTaken::Groups(page, Some(next)) if page.is_empty() => {
                    crate::cancel::check(|| "an aggregate".to_owned())?;
                    // the page holds nothing of the groups it passed over
                    budget.reset();
                    paging.from = Start::Group(next);
                }
                taken => return Ok(taken),
            }
        }
    }

    /// One part of a group of more series than a page holds: the series of
    /// the group among as many as a query finds from the id `from` on, from
    /// a snapshot of its own, so that no read lasts longer than a page's.
    pub(in crate::metrics) fn take_wide(
        &self,
        asked: &Asked,
        shape: &Shape,
        wide: Wide<'_>,
        from: i64,
        budget: &mut Budget,
    ) -> Result<WidePart> {
        self.snapshot(asked, Want::Buckets(shape), budget, |reading, asked| {
            let (found, beyond) = matching::find_from(reading.connection, asked, from, reading.budget)?;
            let (mut members, mut after) = (Vec::new(), None);
            for series in found {
                shape.check(&series)?;
                let group = shape.group_of(&series).map_err(|error| error.within(&series.kept))?;
                if group == *wide.group {
                    members.push(series);
                } else if group > *wide.group && after.as_ref().is_none_or(|after| group < *after) {
                    after = Some(group);
                }
            }
            let asked = Asked { to: wide.to, ..asked.clone() };
            let (members, end) = reading.wide_members(self, &members, &asked, shape, wide)?;
            Ok(WidePart { members, end, beyond, after })
        })
    }
"""),
("""    ) -> Result<(Vec<TakenGroup>, Option<GroupPlace>)> {
        self.snapshot(asked, Want::Buckets(shape), budget, |reading, asked| {
            let most = reading.budget.series_limit();
            let (groups, beyond) = match chosen(reading.connection, asked, shape, paging, most)? {
                Choice::Groups(groups, beyond) => (groups, beyond),
                Choice::TooMany(group, series) => return Err(reading.budget.too_many(series).within(named(&group))),
            };
            reading.budget.take_group(groups.values().map(Vec::len).sum())?;
            let beyond = beyond.map(|group| GroupPlace { group, at: i64::MIN });
            reading.groups_page(self, &groups, asked, shape, paging, beyond)
        })
    }
""",
"""    ) -> Result<PageTaken> {
        self.snapshot(asked, Want::Buckets(shape), budget, |reading, asked| {
            let most = reading.budget.series_limit();
            let (groups, beyond) = match chosen(reading.connection, asked, shape, paging, most)? {
                Choice::Groups(groups, beyond) => (groups, beyond),
                Choice::TooMany(group, _) if shape.adds() => return Ok(PageTaken::Wide(group)),
                Choice::TooMany(group, series) => return Err(reading.budget.too_many(series).within(named(&group))),
            };
            reading.budget.take_group(groups.values().map(Vec::len).sum())?;
            let beyond = beyond.map(|group| GroupPlace { group, at: i64::MIN });
            let (page, next) = reading.groups_page(self, &groups, asked, shape, paging, beyond)?;
            Ok(PageTaken::Groups(page, next))
        })
    }
"""),
("""    /// A group's series, in the order its buckets join them, each over the
    /// query's window from `at` on.""",
"""    /// The series of one part of a group of more series than a page holds,
    /// each up to where the part ends: as a page takes a group, by its share
    /// of the page's bounds, the part ending with none where they held no
    /// bucket with samples; or whole, where a series past a bound is `limit`.
    fn wide_members(
        &mut self,
        engine: &Engine,
        found: &[Found],
        asked: &Asked,
        shape: &Shape,
        wide: Wide<'_>,
    ) -> Result<(Vec<Taken>, i64)> {
        let Some(left) = wide.left else {
            let mut members = self.members(engine, found, asked, shape, wide.at);
            for series in &mut members {
                let filled = self.fill(series, asked.now, Want::Buckets(shape));
                filled.map_err(|error| self.met(&series.found, error))?;
            }
            return Ok((ended_at(members, asked.to), asked.to));
        };
        Ok(match self.group_page(engine, found, asked, shape, (wide.at, left))? {
            Paged::Ended(ended) => (ended.members, ended.end),
            Paged::Stopped(end) => (Vec::new(), end),
        })
    }

    /// A group's series, in the order its buckets join them, each over the
    /// query's window from `at` on."""),
])

edit(M + 'snapshot.rs', [
('pub(super) use paging::TakenGroup;', 'pub(super) use paging::{PageTaken, TakenGroup, Wide};'),
])

edit(M + 'aggregate.rs', [
("""    /// Whether a block is answered from its summary for a series whose""",
"""    /// Whether a group's buckets add up from its series in any parts: every
    /// `op` but a percentile, which ranks the samples of them all at once.
    pub(super) fn adds(&self) -> bool {
        !matches!(self.op, Op::Percentile(_))
    }

    /// Whether a block is answered from its summary for a series whose"""),
])

edit(M + 'budget.rs', [
("""    /// Whether `bytes` more copied""",
"""    /// Begins the next part of a group read in parts: each part is bounded
    /// as a page is, and the buckets they answer together count on.
    pub(super) fn next_part(&mut self) {
        let answer = self.answer;
        self.reset();
        self.answer = answer;
    }

    /// Whether `bytes` more copied"""),
("""            "a group past {} {}, which no page splits, since a bucket counts every series of its group: group `by` \\
             more labels, or find fewer series",""",
"""            "a group past {} {}, which no page splits, since a percentile ranks every series of its group at once: \\
             group `by` more labels, or find fewer series","""),
("""    /// The refusal of a group whose series alone pass what a query finds:
    /// a page holds a group whole, since each bucket counts all of them.""",
"""    /// The refusal of a percentile's group whose series alone pass what a
    /// query finds: a page holds such a group whole, since each bucket ranks
    /// the samples of them all."""),
])

edit(M + 'counting.rs', [
("""            Some(paging) => self.take_groups(asked, shape, paging, &mut budget)?,
        };
""",
"""            Some(paging) => match self.take_groups(asked, shape, paging, &mut budget)? {
                PageTaken::Groups(groups, next) => (groups, next),
                PageTaken::Wide(group) => return self.wide(asked, shape, paging, &group),
            },
        };
"""),
("""/// What a snapshot took of an aggregate's series, by the group each falls""",
"""/// A group of more series than a page holds, counted in parts: its buckets
/// before `end`, none when no sample was in them, and the first group after
/// it.
struct WideCounted {
    buckets: Option<Vec<Bucket>>,
    end: i64,
    after: Option<(String, Labels)>,
}

impl Engine {
    /// A page's first group when it has more series than a page holds, for
    /// an `op` that adds, alone on its page. Its series are read as many at
    /// a time as a query finds, each part from a snapshot of its own and
    /// within a page's bounds, and joined into the same buckets, so that the
    /// store holds one part's bytes and the group's sums.
    ///
    /// ```text
    /// series by id   part 1 ──────────────╳     stopped inside 10:10's bucket
    ///                part 2 ───────╳            stopped inside 10:05's
    /// the page       [10:00 ……)                 10:00's bucket of both; next from 10:05
    /// ```
    fn wide(
        &self,
        asked: &Asked,
        shape: &Shape,
        paging: &Paging,
        group: &(String, Labels),
    ) -> Result<(Vec<Aggregate>, Option<GroupPlace>)> {
        let at = paging.group_from().filter(|place| place.group == *group).map_or(i64::MIN, |place| place.at);
        let shared = Wide { group, at, to: asked.to, left: Some(paging.limit) };
        let mut counted = self.wide_counted(asked, shape, shared)?;
        if counted.buckets.is_none() && counted.end < asked.to {
            // no part's share held a bucket: the first is taken whole, as a page takes a bucket alone
            let to = shape.after_buckets(counted.end, 1, asked.to);
            counted = self.wide_counted(asked, shape, Wide { to, left: None, ..shared })?;
        }
        let more = counted.end < asked.to;
        let next = match counted.after {
            _ if more => Some(GroupPlace { group: group.clone(), at: counted.end }),
            after => after.map(|group| GroupPlace { group, at: i64::MIN }),
        };
        let (name, labels) = group.clone();
        let answered = counted.buckets.map(|buckets| Aggregate { name, labels, buckets, more });
        Ok((answered.into_iter().collect(), next))
    }

    /// The buckets of a wide group over `wide`, its parts counted one after
    /// another. A part taken before a later one stopped sooner went past
    /// where the page ends: its buckets from there on are left out, since a
    /// bucket of a series counts nothing of the buckets after it.
    fn wide_counted(&self, asked: &Asked, shape: &Shape, wide: Wide<'_>) -> Result<WideCounted> {
        let mut zstd = self.codecs.take();
        let mut budget = Budget::paged();
        let mut joining = Joining::new(shape);
        let parts = self.wide_parts(asked, wide, (&mut zstd, &mut budget, &mut joining));
        self.codecs.give_back(zstd);
        let (end, kept, after) = parts?;
        let end = joining.cut(end, wide.left);
        let buckets = joining.answer()?;
        let Some(kept) = kept.filter(|_| !buckets.is_empty()) else {
            return Ok(WideCounted { buckets: None, end, after });
        };
        let held = buckets.len();
        let buckets = shape.filled(buckets, (kept.from, end), kept.cutoff, asked.now);
        budget.take_answer(buckets.len() - held)?;
        Ok(WideCounted { buckets: Some(buckets), end, after })
    }

    /// Joins every part of a wide group: where the first of them ended, the
    /// window of the series whose range begins first, which says what
    /// retention keeps of the group, and the first group after it.
    fn wide_parts(
        &self,
        asked: &Asked,
        wide: Wide<'_>,
        (zstd, budget, joining): (&mut Zstd, &mut Budget, &mut Joining<'_>),
    ) -> Result<(i64, Option<Window>, Option<(String, Labels)>)> {
        let shape = joining.shape;
        let mut sums = self.memory.reserve_for_read(0, "metrics: an aggregate's buckets", PATIENCE)?;
        let (mut end, mut from, mut kept, mut after) = (wide.to, i64::MIN, None::<Window>, None);
        loop {
            crate::cancel::check(|| "an aggregate".to_owned())?;
            budget.next_part();
            let part = self.take_wide(asked, shape, Wide { to: end, ..wide }, from, budget)?;
            end = end.min(part.end);
            after = [after, part.after].into_iter().flatten().min();
            let mut held = self.memory.reserve_for_read(budget.bytes as u64, "metrics: an aggregate", PATIENCE)?;
            let joined = joining.joined.len();
            let mut counting = Counting { engine: self, shape, asked, zstd, budget, held: &mut held, points: Vec::new() };
            for series in &part.members {
                crate::cancel::check(|| "an aggregate".to_owned())?;
                kept = kept.filter(|kept| kept.from <= series.window.from).or(Some(series.window));
                let counted = joining.begin(&series.found).and_then(|()| counting.series(series, joining));
                counted.map_err(|error| self.met(&series.found, error))?;
            }
            sums.grow((joining.joined.len() - joined) as u64 * BUCKET_HELD, "metrics: an aggregate's buckets")?;
            match part.beyond {
                Some(next) => from = next,
                None => return Ok((end, kept, after)),
            }
        }
    }
}

/// What a snapshot took of an aggregate's series, by the group each falls"""),
("""    fn holds(&self, at: i64) -> bool {
        self.joined.contains_key(&at)
    }
""",
"""    fn holds(&self, at: i64) -> bool {
        self.joined.contains_key(&at)
    }

    /// Leaves the buckets that begin before `end`, the first `most` of them
    /// when there are more, and says where those left end.
    fn cut(&mut self, end: i64, most: Option<usize>) -> i64 {
        self.joined.retain(|at, _| *at < end);
        let Some(past) = most.and_then(|most| self.joined.keys().nth(most).copied()) else { return end };
        self.joined.retain(|at, _| *at < past);
        past
    }
"""),
('use super::snapshot::{Taken, TakenGroup, Want, Window, decode_block};',
 'use super::snapshot::{PageTaken, Taken, TakenGroup, Want, Wide, Window, decode_block};'),
])
print('ok')
