package tinystore_test

import (
	"reflect"
	"slices"
	"testing"

	"tinyshed.org/tinystore/blobs"
	"tinyshed.org/tinystore/channels"
	"tinyshed.org/tinystore/jobs"
	"tinyshed.org/tinystore/kv"
	"tinyshed.org/tinystore/records"
	"tinyshed.org/tinystore/sqldb"
)

// What a handle's In gives has the calls a transaction can make, and a call
// that only the handle itself has, such as a queue's Work, does not compile.
func TestAHandleInATransactionHasTheCallsItCanMakeThereAndNoOther(t *testing.T) {
	for _, each := range []struct {
		inTx, whole reflect.Type
		outside     []string
	}{
		{
			reflect.TypeFor[*jobs.TxQueue[int]](), reflect.TypeFor[*jobs.Queue[int]](),
			[]string{"Adding", "All", "Counts", "In", "List", "RunDue", "Runs", "Watch", "Work"},
		},
		{reflect.TypeFor[*kv.TxBucket[int]](), reflect.TypeFor[*kv.Bucket[int]](), []string{"Count", "In", "Reseal"}},
		{reflect.TypeFor[*kv.TxCounters](), reflect.TypeFor[*kv.Counters](), []string{"Clear", "Delete", "Get", "In"}},
		{reflect.TypeFor[*kv.TxOnce[int]](), reflect.TypeFor[*kv.Once[int]](), []string{"Clear", "Fetch", "In", "Reseal"}},
		{
			reflect.TypeFor[*blobs.TxFiles](), reflect.TypeFor[*blobs.Files](),
			[]string{"Expire", "ExpireAt", "Get", "GetOrCreate", "In", "Link", "SetMaxSize", "Slot", "Trim", "Upload", "Usage"},
		},
		{reflect.TypeFor[*blobs.TxSlot](), reflect.TypeFor[*blobs.Slot](), []string{"Check", "In", "Link", "Put", "Upload"}},
		{
			reflect.TypeFor[*channels.TxChannel[int]](), reflect.TypeFor[*channels.Channel[int]](),
			[]string{"Each", "In", "Subscribe", "Subscribers"},
		},
		{
			reflect.TypeFor[*records.TxEvents](), reflect.TypeFor[*records.Events](),
			[]string{
				"Aggregate", "All", "Appending", "Count", "Delete", "FieldNames", "In", "Largest", "Lines", "List",
				"Sessions", "Tail", "Top",
			},
		},
		{reflect.TypeFor[*sqldb.TxLog[int]](), reflect.TypeFor[*sqldb.Log[int]](), []string{"Compact", "In", "List", "Tail"}},
		{reflect.TypeFor[*sqldb.TxMirror[int]](), reflect.TypeFor[*sqldb.Mirror[int]](), []string{"Begin", "In"}},
	} {
		in := callsOf(each.inTx)
		outside := slices.DeleteFunc(callsOf(each.whole), func(call string) bool { return slices.Contains(in, call) })
		if !slices.Equal(outside, each.outside) {
			t.Errorf("%s lacks %v, want %v", each.inTx, outside, each.outside)
		}
	}
}

func callsOf(of reflect.Type) []string {
	var calls []string
	for i := range of.NumMethod() {
		calls = append(calls, of.Method(i).Name)
	}
	return calls
}
