package core

import (
	"errors"
	"fmt"
	"strings"
	"testing"
)

// contract: ERR-08
func TestAFailureFromTheStoreSaysItsReasonAndItsFixInGo(t *testing.T) {
	failed := Failed("invalid", "sql app: a write: invalid", map[string]string{"reason": ReasonTxBypassed})
	if failed.Reason != "tx/bypassed" || !strings.Contains(failed.Fix, "queue.In(tx)") {
		t.Fatalf("got the reason %q and the fix %q", failed.Reason, failed.Fix)
	}
	wrapped := fmt.Errorf("placing the order: %w", failed)
	want := "placing the order: sql app: a write: invalid: " + failed.Fix + " (reason tx/bypassed)"
	if wrapped.Error() != want || strings.Contains(want, "\n") || !errors.Is(wrapped, ErrInvalid) {
		t.Fatalf("got %q, want the one line %q", wrapped, want)
	}
}

// contract: ERR-08
func TestABoundSaysItsFixWhenAnOlderServerNamesItAlone(t *testing.T) {
	failed := Failed("limit", "index a: limit", map[string]string{"limit": "set_many documents", "wanted": "1001", "bound": "1000"})
	if failed.Reason != "limit/set-many-documents" || !strings.Contains(failed.Fix, "slices.Chunk") {
		t.Fatalf("got the reason %q and the fix %q", failed.Reason, failed.Fix)
	}
}

// contract: ERR-08
func TestAReasonOfANewerStoreIsKeptWithoutAFix(t *testing.T) {
	failed := Failed("invalid", "a: invalid", map[string]string{"reason": "tx/of-tomorrow"})
	if failed.Reason != "tx/of-tomorrow" || failed.Fix != "" || failed.Error() != "a: invalid (reason tx/of-tomorrow)" {
		t.Fatalf("got %q", failed)
	}
	if plain := Failed("conflict", "a: conflict", nil); plain.Reason != "" || plain.Error() != "a: conflict" {
		t.Fatalf("an error without a reason says none: %q", plain)
	}
}

func TestEveryReasonHasAFixAndAKindOfThisSDK(t *testing.T) {
	for reason, remedy := range remedies {
		if remedy.fix == "" || Failed(string(remedy.kind), "", nil).Kind != remedy.kind {
			t.Errorf("%s: kind %q, fix %q", reason, remedy.kind, remedy.fix)
		}
	}
}
