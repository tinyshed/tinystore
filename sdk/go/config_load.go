package tinystore

import (
	"context"
	"encoding/json"
	"fmt"
	"reflect"
	"slices"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// LoadedConfig is a program's settings read once, as LoadConfig gives them:
// nothing changes them while the program runs, and there is nothing to close.
type LoadedConfig[T any] struct {
	Name string

	declared *declared
	value    T
	lines    []wire.ConfigLine
	notes    []string
}

// LoadConfig reads a program's settings as OpenConfig does, with no store: no
// directory, nothing written, and nothing to close. The declaration, the
// layers, Validate and the secrets are the same; its layers are read once, so
// a live setting is Invalid, and so is Strict, which is about kept changes.
//
// The core reads the layers inside this process, through the library that
// ConfigLibrary or TINYSTORE_LIBRARY names, or the release's own, fetched into
// the user's cache once. On Linux and macOS it needs cgo.
//
//	type Settings struct {
//		RedisURL    tinystore.Secret `json:"redisUrl" config:"required"`
//		Concurrency int              `json:"concurrency" config:"min=1"`
//	}
//	config, err := tinystore.LoadConfig(ctx, "worker", Settings{Concurrency: 4}, tinystore.Env("WORKER"))
//	if err != nil {
//		return err // every problem, each naming its variable
//	}
//	settings := config.Get()
func LoadConfig[T any](ctx context.Context, name string, defaults T, opts ...ConfigOption) (*LoadedConfig[T], error) {
	return loadConfig[T](ctx, name, func() (*declared, error) { return declare(reflect.ValueOf(defaults)) }, opts)
}

func loadConfig[T any](
	ctx context.Context, name string, declared func() (*declared, error), opts []ConfigOption,
) (*LoadedConfig[T], error) {
	o := configOptionsOf(opts)
	if o.strict {
		return nil, core.Errorf(core.Invalid, "config %s: Strict is about kept changes, and a config loaded with no store keeps none: leave it out", name)
	}
	opening, err := readOpening[T](name, declared, o)
	if err != nil {
		return nil, err
	}
	answer, err := core.LoadConfig(ctx, o.library, opening.message, opening.check)
	if err != nil {
		return nil, err
	}
	value, err := valueOf[T](opening.declared, json.RawMessage(answer.Value))
	if err != nil {
		return nil, err
	}
	return &LoadedConfig[T]{Name: name, declared: opening.declared, value: value, lines: answer.Lines, notes: answer.Notes}, nil
}

// Get is the settings, a copy.
func (c *LoadedConfig[T]) Get() T { return copied(c.declared, c.value) }

// Explain is every setting with its value and the layer that gave it, as
// Config's says.
func (c *LoadedConfig[T]) Explain() []Line { return linesOf(c.lines) }

// Notes is what was read and not used, each with why, as Config's says.
func (c *LoadedConfig[T]) Notes() []string { return slices.Clone(c.notes) }

// Format prints the config's name alone: fmt would print a secret among its
// settings as it is, since it asks nothing of a field that is not exported.
func (c LoadedConfig[T]) Format(f fmt.State, _ rune) { _, _ = fmt.Fprintf(f, "config %s", c.Name) }
