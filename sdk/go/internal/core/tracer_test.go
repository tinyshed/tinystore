package core

import (
	"fmt"
	"strings"
	"testing"
)

func TestAShareOfTracesIsTheSameInEverySDK(t *testing.T) {
	if got := fmt.Sprintf("%.6f", shareOf(strings.Repeat("a1", 16))); got != "0.863974" {
		t.Fatalf("a trace's share: %s", got)
	}
	kept := 0
	for i := range 20_000 {
		if shareOf(fmt.Sprintf("%032x", i)) < 0.1 {
			kept++
		}
	}
	if kept < 1_600 || kept > 2_400 {
		t.Fatalf("a tenth of 20,000 traces kept: %d", kept)
	}
}
