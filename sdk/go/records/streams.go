package records

import (
	"context"
	"time"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// AllEvents is every stream's events, to read, and what a store holds of them.
type AllEvents struct{ reads }

// OpenAllEvents is every stream's events of the store, to read.
func OpenAllEvents(store *tinystore.Store) (*AllEvents, error) {
	return &AllEvents{reads{store: core.HomeIn(store).Store}}, nil
}

// Streams is every stream with events, by name, with what it keeps, where
// that begins and its newest event's time.
func (a *AllEvents) Streams(ctx context.Context) ([]Stream, error) {
	answer, err := a.store.Link.Call(ctx, core.Reading, wire.MethodRecordsStreams, wire.Encode(&wire.Empty{}))
	if err != nil {
		return nil, err
	}
	var streams wire.RecordsStreams
	if err := core.Decode(answer, &streams); err != nil {
		return nil, err
	}
	out := make([]Stream, len(streams.Streams))
	for i, each := range streams.Streams {
		out[i] = Stream{
			Name: each.Name, Keep: time.Duration(each.Keep) * time.Millisecond,
			RetainedFrom: time.Unix(0, each.RetainedFrom).UTC(), Newest: time.Unix(0, each.Newest).UTC(),
		}
	}
	return out, nil
}

// Fields is what the events of stream carry, none of it read from a packed
// event: each name with how many events have it, and each key of their
// fields and contexts with the kinds of value it holds and how many events
// carry it. A stream with no events carries nothing.
func (a *AllEvents) Fields(ctx context.Context, stream string) (StreamFields, error) {
	asked := wire.RecordsFieldsAsked{Stream: stream}
	answer, err := a.store.Link.Call(ctx, core.Reading, wire.MethodRecordsFields, wire.Encode(&asked))
	if err != nil {
		return StreamFields{}, err
	}
	var carried wire.RecordsStreamFields
	if err := core.Decode(answer, &carried); err != nil {
		return StreamFields{}, err
	}
	out := StreamFields{
		EventNames: make([]NameCount, len(carried.EventNames)),
		Fields:     fieldInfos(carried.Fields),
		Context:    fieldInfos(carried.Context),
	}
	for i, each := range carried.EventNames {
		out.EventNames[i] = NameCount{Name: each.Name, Count: int(each.Count)}
	}
	return out, nil
}

func fieldInfos(fields []wire.RecordsFieldInfo) []FieldInfo {
	out := make([]FieldInfo, len(fields))
	for i, each := range fields {
		kinds := make([]Kind, len(each.Kinds))
		for k, kind := range each.Kinds {
			kinds[k] = Kind(kind)
		}
		out[i] = FieldInfo{Name: each.Name, Kinds: kinds, Count: int(each.Count)}
	}
	return out
}

// Poll is every event once, a batch a call, from a cursor the program keeps,
// the oldest event kept from "". With no event past the cursor, the batch is
// empty and its cursor the one given. It reads what the store has packed,
// which a stream's waiting events are once a segment's worth or an hour old.
func (a *AllEvents) Poll(ctx context.Context, cursor string) (Batch, error) {
	asked := wire.RecordsPollAsked{Cursor: given(cursor)}
	answer, err := a.store.Link.Call(ctx, core.Reading, wire.MethodRecordsPoll, wire.Encode(&asked))
	if err != nil {
		return Batch{}, err
	}
	var batch wire.RecordsBatch
	if err := core.Decode(answer, &batch); err != nil {
		return Batch{}, err
	}
	return Batch{Events: eventsOf(batch.Events), Cursor: batch.Cursor, Expired: int(batch.Expired)}, nil
}

// Damaged is what reads met that no longer reads, which Drop removes: each
// head row and segment with its times.
func (a *AllEvents) Damaged(ctx context.Context) ([]Damage, error) {
	answer, err := a.store.Link.Call(ctx, core.Reading, wire.MethodRecordsDamaged, wire.Encode(&wire.Empty{}))
	if err != nil {
		return nil, err
	}
	var damages wire.RecordsDamages
	if err := core.Decode(answer, &damages); err != nil {
		return nil, err
	}
	out := make([]Damage, len(damages.Damages))
	for i, each := range damages.Damages {
		out[i] = Damage{
			Part: each.Part, ID: int64(each.Id), Stream: each.Stream,
			First: time.Unix(0, each.First).UTC(), Last: time.Unix(0, each.Last).UTC(), Error: each.Error,
		}
	}
	return out, nil
}

// Drop removes a head row or a segment that Damaged listed, so that the
// reads over it work again; one that still reads is never dropped.
func (a *AllEvents) Drop(ctx context.Context, damage Damage) error {
	body := wire.RecordsDamage{
		Part: damage.Part, Id: uint64(max(damage.ID, 0)), Stream: damage.Stream,
		First: damage.First.UnixNano(), Last: damage.Last.UnixNano(), Error: damage.Error,
	}
	_, err := a.store.Link.Call(ctx, core.Writing, wire.MethodRecordsDrop, wire.Encode(&body))
	return err
}
