// Package skill_test holds the module's skill for AI agents,
// skills/tinystore/SKILL.md, to the SDK: its program runs, its calls are in
// calls_test.go, which the compiler reads, and it stays short, since a model
// reads all of it before it writes a line.
package skill_test

import (
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"testing"
)

// prose is what the skill writes as code and no program does: packages,
// commands and words a search meets.
var prose = []string{
	"1.0", "sqldb", "kv", "jobs", "blobs", "search", "channels", "locks", "records", "metrics",
	"go doc tinyshed.org/tinystore/sqldb", "go doc tinyshed.org/tinystore/sqldb.DB.Tx",
	`"0002_what_it_does.sql"`, "false", "in ?", "?", "pear", "pears",
	"go run tinyshed.org/tinystore/cmd/tinystore status ./data", `sql ./data app "select …"`,
}

func TestTheSkillIsAtMost1200Words(t *testing.T) {
	if words := len(strings.Fields(skill(t))); words > 1200 {
		t.Fatalf("the skill has %d words", words)
	}
}

func TestEveryCallTheSkillNamesCompiles(t *testing.T) {
	calls := squeezed(read(t, "calls_test.go"))
	for _, span := range spans(skill(t)) {
		if !slices.Contains(prose, span) && !strings.Contains(calls, squeezed(span)) {
			t.Errorf("calls_test.go does not make the call %s", span)
		}
	}
}

func TestTheSkillsProgramRunsAsItIsWritten(t *testing.T) {
	binary := os.Getenv("TINYSTORE_BIN")
	if _, err := os.Stat(binary); err != nil {
		t.Skip("TINYSTORE_BIN names no tinystore")
	}
	module, err := filepath.Abs("../..")
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	write(t, filepath.Join(dir, "go.mod"), "module program\n\ngo 1.25.0\n\nrequire tinyshed.org/tinystore v0.0.0\n\n"+
		"replace tinyshed.org/tinystore => "+filepath.ToSlash(module)+"\n")
	program := regexp.MustCompile("(?s)```go\n(.*?)```").FindStringSubmatch(skill(t))
	if program == nil {
		t.Fatal("the skill has no program")
	}
	write(t, filepath.Join(dir, "main.go"), program[1])

	said, err := in(dir, "go", "run", ".")
	if err != nil || said != "sent book\n" {
		t.Errorf("the program said %q: %v", said, err)
	}
	// its server would hold the test's directory for the 30 seconds it waits for another client
	if said, err := in(dir, binary, "stop", "data"); err != nil {
		t.Errorf("stop: %s: %v", said, err)
	}
}

func in(dir, command string, args ...string) (string, error) {
	cmd := exec.Command(command, args...)
	cmd.Dir = dir
	said, err := cmd.CombinedOutput()
	return string(said), err
}

func skill(t *testing.T) string { return read(t, "../../skills/tinystore/SKILL.md") }

func read(t *testing.T, path string) string {
	t.Helper()
	text, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return strings.ReplaceAll(string(text), "\r\n", "\n")
}

func write(t *testing.T, path, text string) {
	t.Helper()
	if err := os.WriteFile(path, []byte(text), 0o600); err != nil {
		t.Fatal(err)
	}
}

// spans are the code between backticks outside the program, without what the
// table of mistakes calls wrong.
func spans(markdown string) []string {
	for _, left := range []string{"(?s)\\A---\n.*?\n---\n", "(?ms)^```.*?^```", `(?m)^\|[^|]*\|`} {
		markdown = regexp.MustCompile(left).ReplaceAllString(markdown, "")
	}
	var found []string
	for _, span := range regexp.MustCompile("`([^`]+)`").FindAllStringSubmatch(markdown, -1) {
		found = append(found, strings.Join(strings.Fields(span[1]), " "))
	}
	return found
}

// squeezed is code as gofmt cannot change it: no space.
func squeezed(code string) string { return strings.Join(strings.Fields(code), "") }
