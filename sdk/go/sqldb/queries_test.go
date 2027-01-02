package sqldb

import (
	"context"
	"encoding/json"
	"errors"
	"iter"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"
	"unicode"

	"tinyshed.org/tinystore/internal/core"
	"tinyshed.org/tinystore/internal/wire"
)

// Every query of testdata/sql/queries.json, built with this SDK's builder
// from its steps: the text, the values and what a write keeps in a history,
// which every SDK's builder must send alike. A runner that records what it is given stands for a database.

type recorder struct{ last *Piece }

func (r *recorder) rows(_ context.Context, statement Piece, _ string) (answered, error) {
	r.last = &statement
	return answered{}, statement.err
}

func (r *recorder) exec(_ context.Context, statement Piece) (Result, error) {
	r.last = &statement
	return Result{}, statement.err
}

func (r *recorder) each(context.Context, Piece, []wire.SqlOrder) iter.Seq2[[]any, error] {
	return func(func([]any, error) bool) {}
}

func (r *recorder) track(wire.SqlTracked) {}

func (r *recorder) ruledTables() *ruled { return &ruled{} }

func (r *recorder) describeIt() string { return "sql vectors" }

// tableGiven is a table as a vector opens it: its rule as it reads for
// whoever asks, and who does, a viewer unless Asked says unscoped, or nobody,
// which does not compile here.
type tableGiven struct {
	Table   string `json:"table"`
	Asked   string `json:"asked"`
	Options struct {
		Visible map[string]any `json:"visible"`
		Deleted any            `json:"deleted"`
		Version string         `json:"version"`
		History *struct {
			Table string `json:"table"`
			Keep  int    `json:"keep"`
			Merge string `json:"merge"`
			By    string `json:"by"`
		} `json:"history"`
	} `json:"options"`
}

type vector struct {
	tableGiven
	Name    string            `json:"name"`
	Steps   []json.RawMessage `json:"steps"`
	Update  [][]any           `json:"update"`
	Delete  bool              `json:"delete"`
	Insert  [][][]any         `json:"insert"`
	Upsert  []json.RawMessage `json:"upsert"`
	Upserts []json.RawMessage `json:"upserts"`
	Count   bool              `json:"count"`
	Restore bool              `json:"restore"`
	Purge   bool              `json:"purge"`
	List    *struct {
		Limit int `json:"limit"`
	} `json:"list"`
	Text    string         `json:"text"`
	Values  []any          `json:"values"`
	History map[string]any `json:"history"`
	Refused string         `json:"refused"`
}

// opening is a table's options as a vector gives them.
func opening(t *testing.T, v tableGiven) []TableOption {
	t.Helper()
	var opts []TableOption
	switch deleted := v.Options.Deleted.(type) {
	case string:
		opts = append(opts, Deleted(deleted))
	case map[string]any:
		opts = append(opts, Deleted(deleted["column"].(string), Unit(deleted["unit"].(string))))
	}
	if v.Options.Version != "" {
		opts = append(opts, Version(v.Options.Version))
	}
	if h := v.Options.History; h != nil {
		history := History{Table: h.Table, Keep: h.Keep, By: h.By}
		if h.Merge != "" {
			merge, err := time.ParseDuration(h.Merge)
			if err != nil {
				t.Fatal(err)
			}
			history.Merge = merge
		}
		opts = append(opts, history)
	}
	return opts
}

// opened is a table as a vector gives it, asked for a viewer when it has a rule.
func opened[T any](t *testing.T, r Runner, v tableGiven) *Table[T] {
	t.Helper()
	table := OpenTable[T](r, v.Table, opening(t, v)...)
	if v.Options.Visible == nil {
		return table
	}
	pages := Visible(table, func(rule map[string]any) Condition { return conditionOf(t, rule) })
	if v.Asked == "unscoped" {
		return pages.Unscoped()
	}
	return pages.For(v.Options.Visible)
}

// givenTable is a table a step holds, as JSON decoded it.
func givenTable(t *testing.T, given any) tableGiven {
	t.Helper()
	raw, err := json.Marshal(given)
	if err != nil {
		t.Fatal(err)
	}
	var v tableGiven
	if err := json.Unmarshal(raw, &v); err != nil {
		t.Fatal(err)
	}
	return v
}

// carried is what a statement carries of a history, as the vectors say it;
// nil for a statement that carries none.
func carried(h *wire.SqlHistory) map[string]any {
	if h == nil {
		return nil
	}
	out := map[string]any{"table": h.Table, "history": h.History, "version": h.Version}
	if h.Keep != nil {
		out["keep"] = float64(*h.Keep)
	}
	if h.Merge != nil {
		out["merge"] = float64(*h.Merge)
	}
	if h.By != nil {
		out["by"] = *h.By
	}
	if h.Unit != nil {
		out["unit"] = *h.Unit
	}
	return out
}

// upserting is an upsert's options as a vector gives them: an absent update names none.
func upserting(t *testing.T, raw json.RawMessage) []UpsertOption {
	var options map[string]any
	_ = json.Unmarshal(raw, &options)
	opts := []UpsertOption{Conflict(options["conflict"].(string))}
	if update, ok := options["update"].([]any); ok {
		var names []string
		for _, u := range update {
			names = append(names, u.(string))
		}
		opts = append(opts, Update(names...))
	}
	if where, ok := options["where"].(map[string]any); ok {
		opts = append(opts, Where(conditionOf(t, where)))
	}
	return opts
}

func conditionOf(t *testing.T, given map[string]any) Condition {
	t.Helper()
	switch {
	case given["equal"] != nil:
		eq := Eq{}
		for name, value := range given["equal"].(map[string]any) {
			eq[name] = value
		}
		return eq
	case given["sql"] != nil:
		items := given["sql"].([]any)
		return SQL(items[0].(string), items[1:]...)
	case given["or"] != nil:
		return Or(conditionsOf(t, given["or"])...)
	case given["and"] != nil:
		return And(conditionsOf(t, given["and"])...)
	case given["has"] != nil:
		items := given["has"].([]any)
		return Has(items[0].(string), items[1])
	}
	t.Fatalf("no condition %v", given)
	return nil
}

func conditionsOf(t *testing.T, given any) []Condition {
	var out []Condition
	for _, each := range given.([]any) {
		out = append(out, conditionOf(t, each.(map[string]any)))
	}
	return out
}

func applied(t *testing.T, q *Query[Row], step json.RawMessage) *Query[Row] {
	t.Helper()
	var one map[string]any
	if err := json.Unmarshal(step, &one); err != nil {
		t.Fatal(err)
	}
	for verb, argument := range one {
		switch verb {
		case "where":
			return q.Where(conditionOf(t, argument.(map[string]any)))
		case "having":
			return q.Having(conditionOf(t, argument.(map[string]any)))
		case "select":
			return Select[Row](q, argument.(string))
		case "join", "leftJoin":
			items := argument.([]any)
			var on any = items[1]
			if m, ok := items[1].(map[string]any); ok {
				on = conditionOf(t, m).condition()
			}
			table := items[0]
			if _, named := table.(string); !named {
				table = opened[Row](t, &recorder{}, givenTable(t, table))
			}
			if verb == "join" {
				return q.Join(table, on)
			}
			return q.LeftJoin(table, on)
		case "groupBy":
			var columns []string
			for _, c := range argument.([]any) {
				columns = append(columns, c.(string))
			}
			return q.GroupBy(columns...)
		case "orderBy":
			items := argument.([]any)
			if piece, ok := items[0].(map[string]any); ok {
				return q.OrderBy(conditionOf(t, piece).condition(), Direction(items[1].(string)))
			}
			return q.OrderBy(items[0].(string), Direction(items[1].(string)))
		case "withDeleted":
			return q.WithDeleted()
		case "deletedOnly":
			return q.DeletedOnly()
		case "limit":
			return q.Limit(int(argument.(float64)))
		case "offset":
			return q.Offset(int(argument.(float64)))
		case "include":
			items := argument.([]any)
			inner := items[1].(map[string]any)
			query := opened[Row](t, &recorder{}, givenTable(t, inner)).Query
			for _, each := range inner["steps"].([]any) {
				raw, _ := json.Marshal(each)
				query = applied(t, query, raw)
			}
			return q.Include(items[0].(string), query)
		}
		t.Fatalf("no step %s", verb)
	}
	return q
}

// orderedRow is a row whose columns keep the vector's order: a struct made for it.
func orderedRow(pairs [][]any) any {
	fields := make([]reflect.StructField, len(pairs))
	for i, pair := range pairs {
		name := pair[0].(string)
		fields[i] = reflect.StructField{
			Name: "F" + strings.Map(func(r rune) rune {
				if unicode.IsLetter(r) || unicode.IsDigit(r) {
					return r
				}
				return '_'
			}, name),
			Type: reflect.TypeFor[any](),
			Tag:  reflect.StructTag(`db:"` + name + `"`),
		}
	}
	row := reflect.New(reflect.StructOf(fields)).Elem()
	for i, pair := range pairs {
		if pair[1] != nil {
			row.Field(i).Set(reflect.ValueOf(pair[1]))
		}
	}
	return row.Interface()
}

// keptValue is a value as SQLite keeps it, which is what the vectors say: a bool
// 0 or 1, a number as JSON reads it.
func keptValue(value any) any {
	switch v := value.(type) {
	case bool:
		if v {
			return float64(1)
		}
		return float64(0)
	case int64:
		return float64(v)
	case int:
		return float64(v)
	}
	return value
}

func TestEveryQueryVectorIsWrittenAlike(t *testing.T) {
	text, err := os.ReadFile(filepath.Join("..", "..", "..", "testdata", "sql", "queries.json"))
	if err != nil {
		t.Fatal(err)
	}
	var file struct {
		Queries []vector `json:"queries"`
	}
	if err := json.Unmarshal(text, &file); err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	for _, v := range file.Queries {
		if asked, _ := json.Marshal(v); strings.Contains(string(asked), `"nobody"`) {
			continue // a query of a table with a rule that says nobody asks does not compile
		}
		t.Run(v.Name, func(t *testing.T) {
			// each vector's own, so that the refusal of the one before stays there
			var err error
			r := &recorder{}
			table := opened[Row](t, r, v.tableGiven)
			q := table.Query
			for _, step := range v.Steps {
				q = applied(t, q, step)
			}
			switch {
			case v.Update != nil:
				set := Set{}
				for _, pair := range v.Update {
					if m, ok := pair[1].(map[string]any); ok {
						set[pair[0].(string)] = conditionOf(t, m).condition()
					} else {
						set[pair[0].(string)] = pair[1]
					}
				}
				_, err = q.Update(ctx, set)
			case v.Delete:
				_, err = q.Delete(ctx)
			case v.Insert != nil:
				var rows []any
				for _, row := range v.Insert {
					rows = append(rows, orderedRow(row))
				}
				statement := insertOf(table.name, rows, table.version)
				_, err = r.rows(ctx, Piece{text: statement.text + " returning *", values: statement.values, err: statement.err}, "all")
			case v.Upsert != nil:
				var pairs [][]any
				_ = json.Unmarshal(v.Upsert[0], &pairs)
				anyTable := opened[any](t, r, v.tableGiven)
				_, err = anyTable.Upsert(ctx, orderedRow(pairs), upserting(t, v.Upsert[1])...)
			case v.Upserts != nil:
				var given [][][]any
				_ = json.Unmarshal(v.Upserts[0], &given)
				rows := make([]any, len(given))
				for i, pairs := range given {
					rows[i] = orderedRow(pairs)
				}
				anyTable := opened[any](t, r, v.tableGiven)
				_, err = anyTable.UpsertMany(ctx, rows, upserting(t, v.Upserts[1])...)
			case v.Count:
				_, err = q.Count(ctx)
			case v.Restore:
				_, err = q.Restore(ctx)
			case v.Purge:
				_, err = q.Purge(ctx)
			case v.List != nil:
				_, err = q.List(ctx, Limit(v.List.Limit))
			}
			gotText, gotValues, gotHistory := "", []any(nil), map[string]any(nil)
			if err == nil && r.last != nil {
				gotText, gotValues, gotHistory = r.last.text, r.last.values, carried(r.last.history)
			} else if err == nil {
				gotText, gotValues, err = q.SQL()
			}
			if v.Refused != "" {
				if !errors.Is(err, core.ErrInvalid) || !strings.Contains(err.Error(), v.Refused) {
					t.Fatalf("refused %v, want invalid: %s", err, v.Refused)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			if gotText != v.Text {
				t.Fatalf("text\n got %s\nwant %s", gotText, v.Text)
			}
			if len(gotValues) != len(v.Values) {
				t.Fatalf("values %v, want %v", gotValues, v.Values)
			}
			for i := range gotValues {
				if !reflect.DeepEqual(keptValue(gotValues[i]), v.Values[i]) {
					t.Fatalf("value %d: %#v, want %#v", i, gotValues[i], v.Values[i])
				}
			}
			if !reflect.DeepEqual(gotHistory, v.History) {
				t.Fatalf("history %v, want %v", gotHistory, v.History)
			}
		})
	}
}

func TestAPieceWrittenIntoAnotherEndsItsCommentAtANewline(t *testing.T) {
	for _, each := range []struct{ got, want string }{
		{SQL("? and b = ?", SQL("a = 1 -- why"), 2).text, "a = 1 -- why\n and b = ?"},
		{SQL("? and b = 2", SQL("a = 1 -- why\n")).text, "a = 1 -- why\n and b = 2"},
	} {
		if each.got != each.want {
			t.Errorf("%q, want %q", each.got, each.want)
		}
	}
}

func TestIncludedRowsReadFromTheirLiterals(t *testing.T) {
	rows, err := literalRows("(1,'it''s',NULL),(2,X'00ff',1.5),(3,T X'6100',-2)")
	if err == nil {
		t.Fatalf("a T before a space is no literal, read as %v", rows)
	}
	rows, err = literalRows("(1,'it''s',NULL),(2,X'00ff',1.5),(3,TX'6100',-2)")
	if err != nil {
		t.Fatal(err)
	}
	want := [][]any{{int64(1), "it's", nil}, {int64(2), []byte{0, 255}, 1.5}, {int64(3), "a\x00", int64(-2)}}
	if !reflect.DeepEqual(rows, want) {
		t.Fatalf("rows %#v", rows)
	}
	names, err := namesOf(`p.id, p.title, upper(o.status) as "Status"`, "the included")
	if err != nil || strings.Join(names, ",") != "id,title,Status" {
		t.Fatalf("names %v %v", names, err)
	}
	if _, err := namesOf("count(*)", "the included"); err == nil {
		t.Fatal("a column with no name is refused")
	}
}

func TestAFieldReadsTheColumnOfItsNameInSnakeCase(t *testing.T) {
	for field, column := range map[string]string{"AuthorID": "author_id", "CreatedAt": "created_at", "ID": "id", "TS": "ts", "CPU": "cpu", "HTTPServer": "http_server", "V2Api": "v2_api"} {
		if got := snake(field); got != column {
			t.Errorf("%s reads %s, not %s", field, got, column)
		}
	}
}
