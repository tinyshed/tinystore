package core

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

// standIn makes this test binary stand in for tinystore started as a
// sidecar, which never serves: the variable's value says what it does.
const standIn = "TINYSTORE_TEST_CORE_STAND_IN"

func TestMain(m *testing.M) {
	switch os.Getenv(standIn) {
	case "":
		os.Exit(m.Run())
	case "waits":
		// a sidecar slow to start, which leaves soon after the test that started it
		time.Sleep(1500 * time.Millisecond)
	case "held":
		// one that finds the directory held, as the server says it
		_, _ = os.Stderr.WriteString("tinystore serve: in use by pid 4242\n")
		os.Exit(3)
	case "logs":
		// one that fails once its log is open: it says why there alone
		if at := slices.Index(os.Args, "--log-file"); at >= 0 && at+1 < len(os.Args) {
			log, err := os.OpenFile(os.Args[at+1], os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o600)
			if err == nil {
				_, _ = log.WriteString(`{"level":"ERROR","msg":"no space left"}` + "\n")
				_ = log.Close()
			}
		}
	}
	os.Exit(1)
}

func standingIn(t *testing.T, as string) func(context.Context) (string, error) {
	t.Helper()
	t.Setenv(standIn, as)
	stand, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	return func(context.Context) (string, error) { return stand, nil }
}

func TestAServerKnowsAFieldFromTheReleaseThatAddedItOnWhateverTheReleaseOfThisSDK(t *testing.T) {
	for _, c := range []struct {
		server string
		field  Field
		known  bool
	}{
		{"v0.10.0", Parts, false},
		{"v0.11.0-rc.1", Parts, false},
		{"v0.11.0", Parts, true},
		{"v0.13.0", Parts, true},
		{"v0.13.0", Now, false},
		{"v0.13.1-rc.1", Now, false},
		{"v0.13.1", Now, true},
		{"v0.14.0", Now, true},
		{"(devel)", Now, true},
	} {
		if got := knows(c.server, c.field); got != c.known {
			t.Errorf("%s knows a field added in %s: %v, want %v", c.server, addedIn[c.field], got, c.known)
		}
	}
}

// contract: WIRE-11
func TestASidecarWhoseReleaseWasFetchedSaysItStartsOnceItDoes(t *testing.T) {
	stand := standingIn(t, "waits")
	link := NewLink(Sidecar(t.TempDir(), func(ctx context.Context) (string, error) {
		Waiting(ctx, "tinystore 0.1.0 downloads")
		return stand(ctx)
	}, Started{}))
	defer link.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 500*time.Millisecond)
	defer cancel()
	if _, err := link.Connection(ctx); !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("got %v, want the deadline", err)
	}
	if said := link.Waiting(); said != "the sidecar starts" {
		t.Fatalf("a dial given up on while its sidecar starts waited while %q", said)
	}
}

// contract: ERR-02
func TestASidecarThatWroteNothingToStderrIsToldByTheLinesItsLogGainedOrByNone(t *testing.T) {
	for _, c := range []struct{ as, said string }{
		{"logs", `{"level":"ERROR","msg":"no space left"}`},
		{"silent", "it wrote no log"},
	} {
		t.Run(c.as, func(t *testing.T) {
			binary := standingIn(t, c.as)
			dir := t.TempDir()
			if err := os.MkdirAll(filepath.Join(dir, "server"), 0o700); err != nil {
				t.Fatal(err)
			}
			older := `{"level":"INFO","msg":"stopped"}` + "\n"
			if err := os.WriteFile(filepath.Join(dir, "server", "serve.log"), []byte(older), 0o600); err != nil {
				t.Fatal(err)
			}
			link := NewLink(Sidecar(dir, binary, Started{}))
			defer link.Close()
			_, err := link.Connection(context.Background())
			if want := "the sidecar exited with 1: " + c.said; KindOf(err) != Closed || err.Error() != want {
				t.Fatalf("got %v, want a closed error %q", err, want)
			}
		})
	}
}

func waitsForASidecar(t *testing.T, wait time.Duration) {
	t.Helper()
	before := startTime
	startTime = wait
	t.Cleanup(func() { startTime = before })
}

// contract: ERR-02
func TestADirectoryHeldThroughTheWholeWaitIsInUseSayingWhoHoldsItAndHowToShareIt(t *testing.T) {
	waitsForASidecar(t, 500*time.Millisecond)
	dir := t.TempDir()
	link := NewLink(Sidecar(dir, standingIn(t, "held"), Started{}))
	defer link.Close()
	_, err := link.Connection(context.Background())
	want := "another process holds " + dir + ", and no sidecar answered in 500ms: " +
		"tinystore serve: in use by pid 4242"
	if KindOf(err) != InUse || !strings.HasPrefix(err.Error(), want) || !strings.HasSuffix(err.Error(), "(reason store/in-use)") {
		t.Fatalf("got %v, want an in-use error %q", err, want)
	}
}

// contract: ERR-02
func TestADirectoryAPrivateChildHoldsIsInUseNamingTheChild(t *testing.T) {
	binary := os.Getenv("TINYSTORE_BIN")
	if binary == "" {
		t.Skip("tinystore is not built here")
	}
	found := func(context.Context) (string, error) { return binary, nil }
	dir := t.TempDir()
	holding := NewLink(PrivateChild(dir, found, "", Started{}))
	defer holding.Close()
	if _, err := holding.Connection(context.Background()); err != nil {
		t.Fatal(err)
	}
	waitsForASidecar(t, 2*time.Second)
	link := NewLink(Sidecar(dir, found, Started{}))
	defer link.Close()
	_, err := link.Connection(context.Background())
	pid, unread := os.ReadFile(filepath.Join(dir, "LOCK.pid"))
	if unread != nil {
		t.Fatal(unread)
	}
	if holder := "pid " + strings.TrimSpace(string(pid)); KindOf(err) != InUse || !strings.Contains(err.Error(), holder) {
		t.Fatalf("got %v, want an in-use error naming %s", err, holder)
	}
}
