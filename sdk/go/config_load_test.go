package tinystore_test

// Settings loaded with no store, in the core in this process, and what the
// environment's options do, there and in a config a store opens.

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"slices"
	"strings"
	"testing"

	"tinyshed.org/tinystore"
	"tinyshed.org/tinystore/internal/ways"
)

type worker struct {
	Redis struct {
		URL tinystore.Secret `json:"url"`
	} `json:"redis"`
	Concurrency int    `json:"concurrency" config:"min=1"`
	Host        string `json:"host"`
}

var workerDefaults = worker{Concurrency: 4, Host: "localhost"}

func needsTheCore(t *testing.T) {
	t.Helper()
	if ways.Library() == "" {
		t.Skip("the core is not built here")
	}
}

func from(variables map[string]string) tinystore.EnvOption { return tinystore.EnvFrom(variables) }

// stderrOf is what this process writes to stderr while do runs.
func stderrOf(t *testing.T, do func()) string {
	t.Helper()
	read, write, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	defer read.Close()
	before := os.Stderr
	os.Stderr = write
	func() {
		defer func() { os.Stderr = before }()
		do()
	}()
	_ = write.Close()
	return string(ways.Must(io.ReadAll(read)))
}

// contract: CFG-10, CFG-06
func TestSettingsLoadWithNoStoreFromTheSameLayersAndWriteNothing(t *testing.T) {
	needsTheCore(t)
	defer ways.Recover(t)
	t.Chdir(t.TempDir())
	ways.Must(0, os.WriteFile("worker.yaml", []byte("host: a\nconcurrency: 6\n"), 0o600))
	config := ways.Must(tinystore.LoadConfig(context.Background(), "worker", workerDefaults,
		tinystore.File("worker.yaml"),
		tinystore.Env("WORKER", from(map[string]string{"WORKER_CONCURRENCY": "8", "WORKER_REDIS_URL": "redis://a:b@c"}))))
	value := config.Get()
	if config.Name != "worker" || value.Concurrency != 8 || value.Host != "a" || value.Redis.URL.Reveal() != "redis://a:b@c" {
		t.Fatalf("%s: %+v", config.Name, value)
	}
	lines := config.Explain()
	at := slices.IndexFunc(lines, func(line tinystore.Line) bool { return line.Path == "concurrency" })
	if at < 0 || lines[at].From != "WORKER_CONCURRENCY" || lines[at].Given[1].From.Kind != tinystore.OriginFile {
		t.Fatalf("lines %+v", lines)
	}
	encoded := ways.Must(json.Marshal(config))
	if shown := fmt.Sprintf("%v %+v %#v %+v %s %v", config, config, config, *config, encoded, lines); strings.Contains(shown, "redis://") {
		t.Fatalf("a secret printed: %s", shown)
	}
	if left := ways.Must(os.ReadDir(".")); len(left) != 1 {
		t.Fatalf("the directory holds %v", left)
	}
}

// contract: CFG-13
func TestADeclarationAsDataLoadsWithNoStore(t *testing.T) {
	needsTheCore(t)
	defer ways.Recover(t)
	declaration := json.RawMessage(`{ "port": { "kind": "integer", "default": 8080 }, "key": { "kind": "text", "secret": true, "required": true } }`)
	config := ways.Must(tinystore.LoadConfigJSON(context.Background(), "plugin", declaration,
		tinystore.Env("PLUGIN", from(map[string]string{"PLUGIN_KEY": "k"}))))
	if value := config.Get(); value["port"] != int64(8080) || value["key"].(tinystore.Secret).Reveal() != "k" {
		t.Fatalf("value %v", value)
	}
}

// contract: CFG-10
func TestALoadRefusesALiveSettingAValueThatDoesNotReadAndWhatValidateRefuses(t *testing.T) {
	needsTheCore(t)
	defer ways.Recover(t)
	ctx := context.Background()
	refused := func(text string, err error) {
		t.Helper()
		is(t, err, tinystore.ErrInvalid)
		says(t, err, text)
	}
	type rate struct {
		RPS int `json:"rps" config:"live"`
	}
	_, err := tinystore.LoadConfig(ctx, "worker", rate{5})
	refused("rps is live", err)
	_, err = tinystore.LoadConfig(ctx, "worker", workerDefaults, tinystore.Env("", from(map[string]string{"CONCURRENCY": "eighty"})))
	refused(`CONCURRENCY: "eighty"`, err)
	_, err = tinystore.LoadConfig(ctx, "worker", workerDefaults, tinystore.Validate(func(worker) error { return errors.New("no redis") }))
	refused("no redis", err)
	_, err = tinystore.LoadConfig(ctx, "worker", workerDefaults, tinystore.Strict())
	refused("Strict is about kept changes", err)
}

func TestALoadTakesTheLibraryItIsGivenAndEndsWithItsContext(t *testing.T) {
	needsTheCore(t)
	defer ways.Recover(t)
	library := ways.Library()
	t.Setenv("TINYSTORE_LIBRARY", "nowhere")
	_, err := tinystore.LoadConfig(context.Background(), "worker", workerDefaults)
	says(t, err, "cannot load the core from nowhere")
	ways.Must(tinystore.LoadConfig(context.Background(), "worker", workerDefaults, tinystore.ConfigLibrary(library)))
	ended, cancel := context.WithCancel(context.Background())
	cancel()
	_, err = tinystore.LoadConfig(ended, "worker", workerDefaults, tinystore.ConfigLibrary(library))
	is(t, err, context.Canceled)
}

type listening struct {
	Port    int                            `json:"port"`
	Host    string                         `json:"host"`
	Token   tinystore.Secret               `json:"token"`
	Clients tinystore.Entries[clientEntry] `json:"clients"`
}

type clientEntry struct {
	Token tinystore.Secret `json:"token" config:"required"`
}

var listeningDefaults = listening{Port: 8080, Host: "localhost"}

// contract: CFG-17
func TestAVariableSetToNothingIsAbsentAndAnUnknownOneRefusesWhenTold(t *testing.T) {
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		ctx := context.Background()
		nothing := from(map[string]string{"PORT": "", "HOST": "", "TOKEN_FILE": ""})
		config := ways.Must(tinystore.OpenConfig(ctx, store, "empty", listeningDefaults, tinystore.Env("", nothing, tinystore.EmptyUnset())))
		if value := config.Get(); value.Port != 8080 || value.Host != "localhost" {
			t.Fatalf("value %+v", value)
		}
		if notes := config.Notes(); !slices.Contains(notes, "PORT: set to nothing, read as absent") {
			t.Fatalf("notes %q", notes)
		}
		_, err := tinystore.OpenConfig(ctx, store, "given", listeningDefaults, tinystore.Env("", from(map[string]string{"PORT": ""})))
		is(t, err, tinystore.ErrInvalid)

		_, err = tinystore.OpenConfig(ctx, store, "unknown", listeningDefaults,
			tinystore.Env("APP", from(map[string]string{"APP_PROT": "1"}), tinystore.RefuseUnknown()))
		is(t, err, tinystore.ErrInvalid)
		says(t, err, "APP_PROT: a variable with the prefix that names no setting")
		_, err = tinystore.OpenConfig(ctx, store, "library", listeningDefaults, tinystore.ConfigLibrary("core.dll"))
		is(t, err, tinystore.ErrInvalid)
	})
}

func TestAVariableThatNamesNoSettingIsSaidOnceAsItsConfigOpens(t *testing.T) {
	misspelt := tinystore.Env("", from(map[string]string{"PROT": "9000", "PATH": "/bin", "CLIENTS_SHOP_TOKEN": "s3cret"}))
	want := []string{
		"CLIENTS_SHOP_TOKEN: a variable that names no setting: no layer made the entry SHOP; give it in a file, or in CLIENTS as JSON",
		"PROT: a variable that names no setting; did you mean PORT?",
	}
	said := func(name string) string {
		return "config " + name + ": " + want[0] + "\nconfig " + name + ": " + want[1] + "\n"
	}
	ways.Each(t, func(t *testing.T, store *tinystore.Store) {
		text := stderrOf(t, func() {
			for range 2 {
				config := ways.Must(tinystore.OpenConfig(context.Background(), store, "said", listeningDefaults, misspelt))
				if notes := config.Notes(); !slices.Equal(notes, want) {
					t.Errorf("notes %q, want %q", notes, want)
				}
			}
		})
		if text != said("said") {
			t.Fatalf("stderr %q, want %q", text, said("said"))
		}
	})
	t.Run("loaded with no store", func(t *testing.T) {
		needsTheCore(t)
		defer ways.Recover(t)
		text := stderrOf(t, func() {
			config := ways.Must(tinystore.LoadConfig(context.Background(), "loaded", listeningDefaults, misspelt))
			if notes := config.Notes(); !slices.Equal(notes, want) {
				t.Errorf("notes %q, want %q", notes, want)
			}
		})
		if text != said("loaded") {
			t.Fatalf("stderr %q, want %q", text, said("loaded"))
		}
	})
}
