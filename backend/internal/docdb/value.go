package docdb

import (
	"bytes"
	"math"
	"strconv"
	"strings"

	"go.mongodb.org/mongo-driver/v2/bson"
)

// Documents are handled as MongoDB's driver decodes them into bson.D: nested documents are bson.D, arrays bson.A,
// numbers int32, int64 or float64, dates bson.DateTime, null nil. Filters, updates and pipelines are turned into the
// same shape (normal), so a value written by the app as a Go int, a time.Time or a []string compares like the BSON
// value MongoDB would have stored.

// missingT stands for a field a document does not have. A filter's null matches it, as in MongoDB.
type missingT struct{}

var missing = missingT{}

// class is a value's place in MongoDB's order of types: values of a lower class sort first, and the comparison
// operators ($gt, $lt…) only compare values of one class (numbers with numbers, text with text).
func class(v any) int {
	switch v.(type) {
	case bson.MinKey:
		return 1
	case nil, bson.Undefined, missingT:
		return 2
	case int32, int64, float64, bson.Decimal128:
		return 3
	case string, bson.Symbol:
		return 4
	case bson.D:
		return 5
	case bson.A:
		return 6
	case bson.Binary:
		return 7
	case bson.ObjectID:
		return 8
	case bool:
		return 9
	case bson.DateTime:
		return 10
	case bson.Timestamp:
		return 11
	case bson.Regex:
		return 12
	case bson.MaxKey:
		return 13
	}
	return 14
}

// number reads a numeric value as an integer when it is one, else as a float.
func number(v any) (i int64, f float64, isInt, ok bool) {
	switch n := v.(type) {
	case int32:
		return int64(n), float64(n), true, true
	case int64:
		return n, float64(n), true, true
	case float64:
		return 0, n, false, true
	case bson.Decimal128:
		x, err := strconv.ParseFloat(n.String(), 64)
		if err != nil {
			x = math.NaN()
		}
		return 0, x, false, true
	}
	return 0, 0, false, false
}

// cmpIntFloat compares an integer with a float exactly, even past 2^53 where a float cannot hold every integer.
// NaN sorts below every number, as in MongoDB.
func cmpIntFloat(i int64, f float64) int {
	switch {
	case f != f:
		return 1
	case f >= 9.3e18:
		return -1
	case f <= -9.3e18:
		return 1
	}
	if fi := float64(i); fi < f {
		return -1
	} else if fi > f {
		return 1
	}
	// float64(i) == f, so f is a whole number in range and int64(f) is exact.
	return cmpInt(i, int64(f))
}

func cmpInt(a, b int64) int {
	if a < b {
		return -1
	} else if a > b {
		return 1
	}
	return 0
}

func cmpNumbers(a, b any) int {
	ai, af, aInt, _ := number(a)
	bi, bf, bInt, _ := number(b)
	switch {
	case aInt && bInt:
		return cmpInt(ai, bi)
	case aInt:
		return cmpIntFloat(ai, bf)
	case bInt:
		return -cmpIntFloat(bi, af)
	}
	switch {
	case af != af && bf != bf:
		return 0
	case af != af:
		return -1
	case bf != bf:
		return 1
	case af < bf:
		return -1
	case af > bf:
		return 1
	}
	return 0
}

// compare orders two values as MongoDB does: by class, then by value within it. Documents compare field by field
// (type, name, value), arrays element by element, the shorter first when one is the start of the other.
func compare(a, b any) int {
	ca, cb := class(a), class(b)
	if ca != cb {
		return cmpInt(int64(ca), int64(cb))
	}
	switch ca {
	case 3:
		return cmpNumbers(a, b)
	case 4:
		return strings.Compare(text(a), text(b))
	case 5:
		da, db := a.(bson.D), b.(bson.D)
		for i := 0; i < len(da) && i < len(db); i++ {
			if c := cmpInt(int64(class(da[i].Value)), int64(class(db[i].Value))); c != 0 {
				return c
			}
			if c := strings.Compare(da[i].Key, db[i].Key); c != 0 {
				return c
			}
			if c := compare(da[i].Value, db[i].Value); c != 0 {
				return c
			}
		}
		return cmpInt(int64(len(da)), int64(len(db)))
	case 6:
		aa, ab := a.(bson.A), b.(bson.A)
		for i := 0; i < len(aa) && i < len(ab); i++ {
			if c := compare(aa[i], ab[i]); c != 0 {
				return c
			}
		}
		return cmpInt(int64(len(aa)), int64(len(ab)))
	case 7:
		ba, bb := a.(bson.Binary), b.(bson.Binary)
		if c := cmpInt(int64(len(ba.Data)), int64(len(bb.Data))); c != 0 {
			return c
		}
		if c := cmpInt(int64(ba.Subtype), int64(bb.Subtype)); c != 0 {
			return c
		}
		return bytes.Compare(ba.Data, bb.Data)
	case 8:
		oa, ob := a.(bson.ObjectID), b.(bson.ObjectID)
		return bytes.Compare(oa[:], ob[:])
	case 9:
		ba, bb := a.(bool), b.(bool)
		if ba == bb {
			return 0
		} else if !ba {
			return -1
		}
		return 1
	case 10:
		return cmpInt(int64(a.(bson.DateTime)), int64(b.(bson.DateTime)))
	case 11:
		ta, tb := a.(bson.Timestamp), b.(bson.Timestamp)
		if c := cmpInt(int64(ta.T), int64(tb.T)); c != 0 {
			return c
		}
		return cmpInt(int64(ta.I), int64(tb.I))
	case 12:
		ra, rb := a.(bson.Regex), b.(bson.Regex)
		if c := strings.Compare(ra.Pattern, rb.Pattern); c != 0 {
			return c
		}
		return strings.Compare(ra.Options, rb.Options)
	}
	return 0
}

// equal says whether two values are the same to a filter: 5, 5.0 and int32(5) are.
func equal(a, b any) bool { return class(a) == class(b) && compare(a, b) == 0 }

// text is a string or symbol's text.
func text(v any) string {
	switch s := v.(type) {
	case string:
		return s
	case bson.Symbol:
		return string(s)
	}
	return ""
}

// normal turns any value the app passes (bson.M, structs, Go numbers, time.Time, slices) into the shape documents
// are read in, through BSON, with the encoder settings the app's MongoDB client had (a nil slice is an empty array).
func normal(v any) (any, error) {
	raw, err := marshal(bson.D{{Key: "v", Value: v}})
	if err != nil {
		return nil, err
	}
	var d bson.D
	if err = bson.Unmarshal(raw, &d); err != nil {
		return nil, err
	}
	return d[0].Value, nil
}

// normalDoc is normal for a document: nil is the empty one.
func normalDoc(v any) (bson.D, error) {
	if v == nil {
		return bson.D{}, nil
	}
	if raw, ok := v.(bson.Raw); ok {
		var d bson.D
		err := bson.Unmarshal(raw, &d)
		return d, err
	}
	n, err := normal(v)
	if err != nil {
		return nil, err
	}
	switch d := n.(type) {
	case bson.D:
		return d, nil
	case nil:
		return bson.D{}, nil
	}
	return nil, errorf("a document was expected, not %T", v)
}

// marshal encodes a value as the app's MongoDB client did: nil slices as empty arrays (NilSliceAsEmpty).
func marshal(v any) (bson.Raw, error) {
	buf := new(bytes.Buffer)
	enc := bson.NewEncoder(bson.NewDocumentWriter(buf))
	enc.NilSliceAsEmpty()
	if err := enc.Encode(v); err != nil {
		return nil, err
	}
	return buf.Bytes(), nil
}

// decodeInto decodes a stored document into the app's value as the MongoDB client did: a nested document held in an
// interface comes out as bson.M (DefaultDocumentM).
func decodeInto(raw bson.Raw, v any) error {
	dec := bson.NewDecoder(bson.NewDocumentReader(bytes.NewReader(raw)))
	dec.DefaultDocumentM()
	return dec.Decode(v)
}

// lookup is a document's field.
func lookup(d bson.D, key string) (any, bool) {
	for _, e := range d {
		if e.Key == key {
			return e.Value, true
		}
	}
	return nil, false
}

// truthy is how $cond, $and and $expr read a value: false, null, missing and zero are false.
func truthy(v any) bool {
	switch x := v.(type) {
	case nil, missingT, bson.Undefined:
		return false
	case bool:
		return x
	case int32, int64, float64, bson.Decimal128:
		i, f, isInt, _ := number(x)
		if isInt {
			return i != 0
		}
		return f != 0
	}
	return true
}
