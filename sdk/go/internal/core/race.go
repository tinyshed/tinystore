package core

import (
	"context"
	"math/rand/v2"
	"time"
)

// A write made at the version it read, an update of a key or of a config or a
// transaction's commit, is made again when another write came first: as the
// core's crates/tinystore/src/race.rs has it, which says why, by its numbers.

// RacePatience is how long a write may go on losing, which a test shortens.
var RacePatience = 30 * time.Second

const (
	// raceLeastTries is the tries it has however long they take, as a slow
	// function of the program's takes.
	raceLeastTries = 8
	// raceDoublings is how many times at most the window a pause is picked
	// from doubles, to 128 ms.
	raceDoublings = 7
)

// Race is the tries one write has lost, and since when.
type Race struct {
	lost  int
	since time.Time
}

// NextTry waits before the next try of a write that lost one, for a time
// chance picks, so that callers in step part; false once it gives up. The end
// of ctx ends the wait with its error.
func (r *Race) NextTry(ctx context.Context) (bool, error) {
	if r.lost == 0 {
		r.since = time.Now()
	}
	r.lost++
	if r.lost >= raceLeastTries && time.Since(r.since) >= RacePatience {
		return false, nil
	}
	window := time.Millisecond << min(r.lost, raceDoublings)
	timer := time.NewTimer(rand.N(window))
	defer timer.Stop()
	select {
	case <-timer.C:
		return true, nil
	case <-ctx.Done():
		return false, ctx.Err()
	}
}
