// Command reference prints a Go package's exported API as JSON for the
// site's API pages: each declaration's code without bodies, and its doc
// comment as markdown.
//
//	go run ./reference/go <package dir> <import path> [file.go...]
//
// Files named after the import path limit the package to them, as the
// root package's config.go is the Config page's and not the Store's.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"go/ast"
	"go/doc"
	"go/doc/comment"
	"go/parser"
	"go/printer"
	"go/token"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
)

// Item is one declaration and the declarations under it: a type's
// constructors and methods. The shape is shared with the other languages'
// extractors in web/reference.
type Item struct {
	Name    string `json:"name"`
	Code    string `json:"code"`
	Doc     string `json:"doc"`
	Members []Item `json:"members,omitempty"`
}

type Package struct {
	Doc   string `json:"doc"`
	Items []Item `json:"items"`
}

func main() {
	if len(os.Args) < 3 {
		fmt.Fprintln(os.Stderr, "usage: reference <package dir> <import path> [file.go...]")
		os.Exit(2)
	}
	pkg, err := extract(os.Args[1], os.Args[2], os.Args[3:])
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	out := json.NewEncoder(os.Stdout)
	out.SetIndent("", "\t")
	if err := out.Encode(pkg); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func extract(dir, importPath string, only []string) (Package, error) {
	fset := token.NewFileSet()
	// Every file is read, so that a method in one file finds its type in
	// another; only the names declared in `only` are written.
	files, err := parseDir(fset, dir, nil)
	if err != nil {
		return Package{}, err
	}
	// A type is listed with the methods it has by embedding another, which a
	// program calls on it as it does its own.
	p, err := doc.NewFromFiles(fset, files, importPath, doc.AllMethods)
	if err != nil {
		return Package{}, fmt.Errorf("reading %s: %w", importPath, err)
	}

	w := writer{fset: fset, pkg: p, only: only, params: map[string][]ast.Expr{}}
	for _, t := range p.Types {
		w.params[t.Name] = paramsOf(t)
	}
	items := make([]Item, 0, len(p.Consts)+len(p.Vars)+len(p.Funcs)+len(p.Types))
	for _, v := range p.Consts {
		if w.declared(v.Decl.Pos()) {
			items = append(items, w.value(v))
		}
	}
	for _, v := range p.Vars {
		if w.declared(v.Decl.Pos()) {
			items = append(items, w.value(v))
		}
	}
	for _, f := range p.Funcs {
		if w.declared(f.Decl.Pos()) {
			items = append(items, w.function(f, ""))
		}
	}
	for _, t := range p.Types {
		if w.declared(t.Decl.Pos()) {
			items = append(items, w.typ(t))
			continue
		}
		// a method of a type another file declares, as Store.Backup in backup.go
		for _, f := range t.Methods {
			if w.declared(f.Decl.Pos()) {
				items = append(items, w.function(f, t.Name))
			}
		}
	}
	return Package{Doc: w.markdown(p.Doc), Items: items}, nil
}

// declared says whether a name is declared in one of the files asked for, or
// in any when none were.
func (w writer) declared(pos token.Pos) bool {
	if len(w.only) == 0 {
		return true
	}
	return slices.Contains(w.only, filepath.Base(w.fset.Position(pos).Filename))
}

func parseDir(fset *token.FileSet, dir string, only []string) ([]*ast.File, error) {
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil, err
	}
	var files []*ast.File
	for _, e := range entries {
		if !isSource(e) || (len(only) > 0 && !slices.Contains(only, e.Name())) {
			continue
		}
		f, err := parser.ParseFile(fset, dir+"/"+e.Name(), nil, parser.ParseComments)
		if err != nil {
			return nil, err
		}
		files = append(files, f)
	}
	return files, nil
}

func isSource(e fs.DirEntry) bool {
	name := e.Name()
	return !e.IsDir() && strings.HasSuffix(name, ".go") && !strings.HasSuffix(name, "_test.go")
}

type writer struct {
	fset *token.FileSet
	pkg  *doc.Package
	only []string
	// each type's parameters, by its name
	params map[string][]ast.Expr
}

// value names a const or var group after its first exported name.
func (w writer) value(v *doc.Value) Item {
	return Item{Name: v.Names[0], Code: w.code(v.Decl), Doc: w.markdown(v.Doc)}
}

func (w writer) function(f *doc.Func, typeName string) Item {
	decl := *f.Decl
	decl.Body = nil
	decl.Doc = nil
	name := f.Name
	if f.Recv != "" {
		name = typeName + "." + f.Name
	}
	if f.Level > 0 {
		decl.Recv = receiverOf(decl.Recv, w.params[typeName])
	}
	return Item{Name: name, Code: w.code(&decl), Doc: w.markdown(f.Doc)}
}

// receiverOf writes the receiver of a method a type has by embedding another
// with the type's own parameters, `q *Queue[T]`, which go/doc leaves out.
func receiverOf(recv *ast.FieldList, params []ast.Expr) *ast.FieldList {
	field := *recv.List[0]
	field.Type = withParams(field.Type, params)
	return &ast.FieldList{List: []*ast.Field{&field}}
}

func withParams(expr ast.Expr, params []ast.Expr) ast.Expr {
	if star, ok := expr.(*ast.StarExpr); ok {
		return &ast.StarExpr{X: withParams(star.X, params)}
	}
	if len(params) == 0 {
		return expr
	}
	return &ast.IndexListExpr{X: expr, Indices: params}
}

// paramsOf is the names of a type's parameters: T of `type Queue[T any]`.
func paramsOf(t *doc.Type) []ast.Expr {
	var names []ast.Expr
	for _, spec := range t.Decl.Specs {
		if s, ok := spec.(*ast.TypeSpec); ok && s.Name.Name == t.Name && s.TypeParams != nil {
			for _, field := range s.TypeParams.List {
				for _, name := range field.Names {
					names = append(names, ast.NewIdent(name.Name))
				}
			}
		}
	}
	return names
}

func (w writer) typ(t *doc.Type) Item {
	decl := *t.Decl
	decl.Doc = nil
	item := Item{Name: t.Name, Code: w.code(&decl), Doc: w.markdown(t.Doc)}
	for _, v := range t.Consts {
		item.Members = append(item.Members, w.value(v))
	}
	for _, v := range t.Vars {
		item.Members = append(item.Members, w.value(v))
	}
	for _, f := range t.Funcs {
		if w.declared(f.Decl.Pos()) {
			item.Members = append(item.Members, w.function(f, t.Name))
		}
	}
	for _, f := range t.Methods {
		if w.declared(f.Decl.Pos()) {
			item.Members = append(item.Members, w.function(f, t.Name))
		}
	}
	return item
}

func (w writer) code(node any) string {
	var b bytes.Buffer
	config := printer.Config{Mode: printer.UseSpaces | printer.TabIndent, Tabwidth: 4}
	if err := config.Fprint(&b, w.fset, node); err != nil {
		return fmt.Sprintf("// %v", err)
	}
	return b.String()
}

// markdown turns a doc comment into markdown whose links to this package's
// names point at their headings on the same page, where the site checks them.
func (w writer) markdown(text string) string {
	printer := w.pkg.Printer()
	printer.HeadingLevel = 4
	printer.DocLinkURL = func(link *comment.DocLink) string {
		if link.ImportPath == "" || link.ImportPath == w.pkg.ImportPath {
			return "#" + strings.ToLower(link.Recv+link.Name)
		}
		return link.DefaultURL("https://pkg.go.dev")
	}
	return strings.TrimSpace(string(printer.Markdown(w.pkg.Parser().Parse(text))))
}
