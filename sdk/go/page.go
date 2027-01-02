package tinystore

// Page is one page of a list, whichever engine keeps what it lists: a
// bucket's entries, files, jobs, runs, events, a table's rows, metrics' names.
//
//	func shown[T any](page tinystore.Page[T]) string {
//		return fmt.Sprintf("%v, more: %t", page.Items, page.Next != "")
//	}
type Page[T any] struct {
	Items []T
	// Next is where the next page starts, given to the list's After: "" on
	// the last page.
	Next string
}
