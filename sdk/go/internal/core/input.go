package core

import (
	"encoding/json"
	"reflect"
)

// InputJSON is the bytes an input goes to the core as, which digests them, so
// that every language gives one digest for one input, whatever the order of a
// map's keys: bytes as the list of their numbers, and any other value as
// encoding/json writes it.
func InputJSON(input any, what string) ([]byte, error) {
	if given, ok := input.([]byte); ok {
		numbers := make([]uint16, len(given))
		for i, b := range given {
			numbers[i] = uint16(b)
		}
		input = numbers
	}
	text, err := json.Marshal(input)
	if err != nil {
		return nil, Wrap(Invalid, err, "%s: an input JSON cannot write: %v", what, reflect.TypeOf(input))
	}
	return text, nil
}
