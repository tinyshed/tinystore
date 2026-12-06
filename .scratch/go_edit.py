import sys

path = sys.argv[1]
t = open(path, encoding="utf-8").read()


def sub(old, new):
    global t
    assert t.count(old) == 1, (old[:60], t.count(old))
    t = t.replace(old, new)


def between(start, end, new):
    global t
    a, b = t.index(start), t.index(end)
    t = t[:a] + new + t[b:]


sub(
    'import (\n\t"context"\n\t"encoding/binary"\n\t"math"\n\t"time"\n',
    'import (\n\t"context"\n\t"encoding/binary"\n\t"iter"\n\t"math"\n\t"time"\n',
)
sub(
    "\t// what it keeps already unless given.\n\tKeep time.Duration\n}\n",
    "\t// what it keeps already unless given.\n\tKeep time.Duration\n"
    "\t// More says a page of a read cut the series here: the page its Next\n"
    "\t// reads begins with the rest of it.\n\tMore bool\n}\n",
)
sub(
    "\t// a sample taken now in the range, when zero.\n\tFrom, To time.Time\n",
    "\t// a sample taken now in the range, when zero.\n\tFrom, To time.Time\n"
    "\t// Limit makes a Read or an Aggregate a page of this many samples or\n"
    "\t// buckets at most, 100,000 at most; without it, the whole answer.\n\tLimit int\n"
    "\t// After is the page after the one whose Next this is, read with the\n"
    "\t// same query and Limit.\n\tAfter string\n",
)
sub(
    "\tif !q.To.IsZero() {\n\t\tto := q.To.UnixMilli()\n\t\tout.To = &to\n\t}\n",
    "\tif !q.To.IsZero() {\n\t\tto := q.To.UnixMilli()\n\t\tout.To = &to\n\t}\n"
    "\tif q.Limit < 0 {\n"
    '\t\treturn out, core.Errorf(core.Invalid, "a page of 1 to 100000 samples or buckets, not %d", q.Limit)\n'
    "\t}\n"
    "\tif q.Limit > 0 {\n\t\tlimit := uint64(q.Limit)\n\t\tout.Limit = &limit\n\t}\n"
    '\tif q.After != "" {\n\t\tout.After = &q.After\n\t}\n',
)

READ = """// SeriesPage is one page of a read: its series, and Next while there is
// more. All walks it and every page after it. Without Limit it is the whole
// answer.
type SeriesPage struct {
	Series []Series
	// Next is where the page after it begins; empty on the last.
	Next  string
	store *tinystore.Store
	query Query
}

// All is the page's series, then those of each page after it, read one page
// at a time as the walk reaches the end of the one it holds.
func (p SeriesPage) All(ctx context.Context) iter.Seq2[Series, error] {
	return func(yield func(Series, error) bool) {
		for page := p; ; {
			for _, series := range page.Series {
				if !yield(series, nil) {
					return
				}
			}
			if page.Next == "" {
				return
			}
			q := page.query
			q.After = page.Next
			next, err := Read(ctx, page.store, q)
			if err != nil {
				yield(Series{}, err)
				return
			}
			page = next
		}
	}
}

// Read is the samples of each series the query finds, in its range: without
// Limit whole, or a Limit error naming its bound, never fewer; with Limit a
// page, which may hold fewer samples than Limit and still have Next.
func Read(ctx context.Context, store *tinystore.Store, q Query) (SeriesPage, error) {
	if err := q.plain("Read"); err != nil {
		return SeriesPage{}, err
	}
	asked, err := q.asked()
	if err != nil {
		return SeriesPage{}, err
	}
	parts, err := download(ctx, store, wire.MethodMetricsRead, wire.Encode(&asked))
	if err != nil {
		return SeriesPage{}, err
	}
	page := SeriesPage{store: store, query: q}
	more := false
	for _, part := range parts {
		var read wire.MetricsRead
		if err := decode(part, &read); err != nil {
			return SeriesPage{}, err
		}
		for _, piece := range read.Series {
			samples := samplesOf(piece.Times, piece.Values)
			if more && len(page.Series) > 0 {
				last := &page.Series[len(page.Series)-1]
				last.Samples = append(last.Samples, samples...)
			} else {
				page.Series = append(page.Series, Series{Name: piece.Name, Kind: Kind(piece.Kind), Labels: piece.Labels, Samples: samples})
			}
			more = piece.More
			page.Series[len(page.Series)-1].More = more
		}
		if read.Next != nil {
			page.Next = *read.Next
		}
	}
	return page, nil
}

// plain refuses what only an aggregate takes, for a call that is none.
func (q Query) plain(call string) error {
	if q.Every != 0 || q.Calendar != "" || q.TimeZone != "" || q.Op != "" || q.By != nil || q.Without != nil || q.Estimate {
		return core.Errorf(core.Invalid, "Every, Calendar, TimeZone, Op, By, Without and Estimate are an aggregate's: %s takes none", call)
	}
	return nil
}

"""
between("// Read is the samples of each series the query finds", "// samplesOf is two columns as samples", READ)

sub(
    "\tLabels  Labels\n\tBuckets []Bucket\n}\n",
    """\tLabels  Labels
	Buckets []Bucket
	// More says a page of an aggregate cut the group here: the page its Next
	// reads begins with the rest of its buckets.
	More bool
}

// AggregatePage is one page of an aggregate: its groups, and Next while
// there is more, walked as a SeriesPage is. A page ends between two whole
// buckets of a group.
type AggregatePage struct {
	Groups []Group
	// Next is where the page after it begins; empty on the last.
	Next  string
	store *tinystore.Store
	query Query
}

// All is the page's groups, then those of each page after it, read one page
// at a time as the walk reaches the end of the one it holds.
func (p AggregatePage) All(ctx context.Context) iter.Seq2[Group, error] {
	return func(yield func(Group, error) bool) {
		for page := p; ; {
			for _, group := range page.Groups {
				if !yield(group, nil) {
					return
				}
			}
			if page.Next == "" {
				return
			}
			q := page.query
			q.After = page.Next
			next, err := Aggregate(ctx, page.store, q)
			if err != nil {
				yield(Group{}, err)
				return
			}
			page = next
		}
	}
}
""",
)

AGGREGATE = """// Aggregate is the buckets of each group of the series the query finds,
// each one exact value of its Op, rounded once: without Limit whole, or a
// Limit error naming its bound; with Limit a page, which ends between two
// whole buckets of a group.
func Aggregate(ctx context.Context, store *tinystore.Store, q Query) (AggregatePage, error) {
	if q.Op == "" {
		return AggregatePage{}, core.Errorf(core.Invalid, "an aggregate takes an op: count, sum, avg, min, max, increase, rate, delta, first, last, a percentile")
	}
	asked, err := q.aggregate()
	if err != nil {
		return AggregatePage{}, err
	}
	parts, err := download(ctx, store, wire.MethodMetricsAggregate, wire.Encode(&asked))
	if err != nil {
		return AggregatePage{}, err
	}
	page := AggregatePage{store: store, query: q}
	more := false
	for _, part := range parts {
		var read wire.MetricsAggregates
		if err := decode(part, &read); err != nil {
			return AggregatePage{}, err
		}
		for _, piece := range read.Groups {
			buckets := make([]Bucket, len(piece.Buckets))
			for i, bucket := range piece.Buckets {
				buckets[i] = bucketOf(bucket)
			}
			if more && len(page.Groups) > 0 {
				last := &page.Groups[len(page.Groups)-1]
				last.Buckets = append(last.Buckets, buckets...)
			} else {
				page.Groups = append(page.Groups, Group{Name: piece.Name, Labels: piece.Labels, Buckets: buckets})
			}
			more = piece.More
			page.Groups[len(page.Groups)-1].More = more
		}
		if read.Next != nil {
			page.Next = *read.Next
		}
	}
	return page, nil
}

"""
between("// Aggregate is the buckets of each group of the series the query finds,", "func bucketOf(bucket wire.MetricsBucket) Bucket {", AGGREGATE)
open(path, "w", encoding="utf-8", newline="\n").write(t)
