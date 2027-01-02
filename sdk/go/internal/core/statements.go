package core

// Statements is how the packages read a statement of sqldb's, whose text,
// values and error its own types keep to themselves. Package sqldb sets it as
// it loads, and whoever holds a statement has loaded sqldb.
var Statements struct {
	// Piece is a sqldb.Piece's text and values, or why it could not be made.
	Piece func(piece any) (text string, values []any, err error)
	// Bound is a sqldb.BoundStatement's database, text and values, or why it
	// could not be made.
	Bound func(statement any) (db Database, text string, values []any, err error)
	// Lent is the sqldb.Statement that puts another package's write in a
	// batch, as a queue's Adding and a stream's Appending do.
	Lent func(write Lent) any
}
