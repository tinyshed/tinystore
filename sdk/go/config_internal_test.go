package tinystore

import (
	"encoding/json"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"testing"

	"tinyshed.org/tinystore/internal/core"
)

// envVectors is testdata/config/env.json, which every language reads alike.
type envVectors struct {
	Names [][3]string `json:"names"`
	Spans [][2]any    `json:"spans"`
}

func readEnvVectors(t *testing.T) envVectors {
	t.Helper()
	text, err := os.ReadFile(filepath.Join("..", "..", "testdata", "config", "env.json"))
	if err != nil {
		t.Fatal(err)
	}
	var vectors envVectors
	if err := json.Unmarshal(text, &vectors); err != nil {
		t.Fatal(err)
	}
	return vectors
}

func TestASettingsVariableIsItsPrefixAndItsPathInUpperSnakeCase(t *testing.T) {
	for _, name := range readEnvVectors(t).Names {
		if got := envName(name[0], name[1]); got != name[2] {
			t.Errorf("%q %q is %s, want %s", name[0], name[1], got, name[2])
		}
	}
}

func TestASpanReadsAndSpellsBackAsTheCoreReadsOne(t *testing.T) {
	for _, span := range readEnvVectors(t).Spans {
		text := span[0].(string)
		ms, err := core.ParseSpan(text, "a span")
		if span[1] == nil {
			if core.KindOf(err) != core.Invalid {
				t.Errorf("%q read as %d, %v", text, ms, err)
			}
			continue
		}
		want := uint64(span[1].(float64))
		if err != nil || ms != want {
			t.Errorf("%q is %d %v, want %d", text, ms, err, want)
		}
		if again, err := core.ParseSpan(core.Spelled(want), "a span"); err != nil || again != want {
			t.Errorf("%q spelled %q reads %d %v", text, core.Spelled(want), again, err)
		}
	}
}

func TestAMisspeltNameIsOneEditFromASettings(t *testing.T) {
	for name, want := range map[string]bool{
		"PORTS": true, "PRT": true, "PORK": true, "PROT": true, "OPRT": true, "PORTT": true, "XPORT": true, "POR": true,
		"PORT": false, "PATH": false, "PO": false, "PORTAL": false, "TROP": false, "": false,
	} {
		if got := isMisspelt(name, "PORT"); got != want {
			t.Errorf("%q beside PORT is misspelt: %v, want %v", name, got, want)
		}
	}
}

// contract: CFG-10
func TestWithNoPrefixOnlyTheSettingsVariablesAndNamesALetterFromTheirsAreSent(t *testing.T) {
	from := map[string]string{"PORT": "1", "PROT": "2", "PORT_FILE": "", "PATH": "/bin", "HOME": "/root", "AWS_SECRET_ACCESS_KEY": "k"}
	sent := func(opts ...EnvOption) map[string]any {
		data, err := Env("", append(opts, EnvFrom(from))...).(envLayer).data([]string{"port"}, nil)
		if err != nil {
			t.Fatal(err)
		}
		return data["env"].(map[string]any)
	}
	plain := sent()
	names := slices.Sorted(maps.Keys(plain["variables"].(map[string]string)))
	if want := []string{"PORT", "PORT_FILE", "PROT"}; !slices.Equal(names, want) {
		t.Fatalf("sent %q, want %q", names, want)
	}
	if _, said := plain["empty"]; said {
		t.Fatal("empty sent unasked")
	}
	if _, said := plain["unknown"]; said {
		t.Fatal("unknown sent unasked")
	}
	if told := sent(EmptyUnset(), RefuseUnknown()); told["empty"] != "unset" || told["unknown"] != "refuse" {
		t.Fatalf("told %v", told)
	}
}
