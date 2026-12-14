package docdb

import (
	"encoding/binary"
	"math"

	"go.mongodb.org/mongo-driver/v2/bson"
)

// Keys. An _id and each index entry are stored as bytes whose order is MongoDB's order of the values they hold
// (compare in value.go), so ScyllaDB's sorted partitions give a range of values ($gt, $lt), a sort and a prefix
// (a regular expression starting ^abc) by reading bytes in order. Every value's bytes start with its class, and
// no value's bytes are the start of another's, so a key of several fields is their bytes one after another, and one
// field's value can be matched by the bytes it starts with. A field sorted descending in an index is stored with
// every byte inverted, which reverses its order.

const (
	nullByte  = 0x10 // null, or a missing field
	emptyByte = 0x08 // an empty array, which MongoDB indexes as undefined: {f: null} does not match it
)

// emptyArray marks an empty array among index values.
type emptyArray struct{}

func appendKey(b []byte, v any) []byte {
	switch x := v.(type) {
	case bson.MinKey:
		return append(b, 1)
	case nil, missingT, bson.Undefined:
		return append(b, 2, nullByte)
	case emptyArray:
		return append(b, 2, emptyByte)
	case int32, int64, float64, bson.Decimal128:
		return appendNumber(b, x)
	case string:
		return appendText(append(b, 4), x)
	case bson.Symbol:
		return appendText(append(b, 4), string(x))
	case bson.D:
		b = append(b, 5)
		for _, e := range x {
			b = append(b, 1, byte(class(e.Value)))
			b = appendText(b, e.Key)
			b = appendKey(b, e.Value)
		}
		return append(b, 0)
	case bson.A:
		b = append(b, 6)
		for _, e := range x {
			b = appendKey(append(b, 1), e)
		}
		return append(b, 0)
	case bson.Binary:
		b = append(b, 7)
		b = binary.BigEndian.AppendUint32(b, uint32(len(x.Data)))
		return append(append(b, x.Subtype), x.Data...)
	case bson.ObjectID:
		return append(append(b, 8), x[:]...)
	case bool:
		if x {
			return append(b, 9, 1)
		}
		return append(b, 9, 0)
	case bson.DateTime:
		return binary.BigEndian.AppendUint64(append(b, 10), uint64(x)^(1<<63))
	case bson.Timestamp:
		b = binary.BigEndian.AppendUint32(append(b, 11), x.T)
		return binary.BigEndian.AppendUint32(b, x.I)
	case bson.Regex:
		return appendText(appendText(append(b, 12), x.Pattern), x.Options)
	case bson.MaxKey:
		return append(b, 13)
	}
	// Code, JavaScript and the like: kept whole, in no particular order.
	raw, _ := marshal(bson.D{{Key: "v", Value: v}})
	b = binary.BigEndian.AppendUint32(append(b, 14), uint32(len(raw)))
	return append(b, raw...)
}

// appendText writes text with each 0 byte doubled as 0 255, then 0 0, so text never runs into what follows it and
// shorter text sorts before longer text it starts.
func appendText(b []byte, s string) []byte {
	for i := 0; i < len(s); i++ {
		if s[i] == 0 {
			b = append(b, 0, 0xFF)
		} else {
			b = append(b, s[i])
		}
	}
	return append(b, 0, 0)
}

// textPrefix is the bytes every text starting with s starts with.
func textPrefix(s string) []byte {
	b := appendText([]byte{4}, s)
	return b[:len(b)-2]
}

// decodeTextKey recovers an uninverted UTF-8 string encoded by appendKey/appendText.
func decodeTextKey(c []byte) (string, bool) {
	if len(c) < 3 || c[0] != 4 {
		return "", false
	}
	out := make([]byte, 0, len(c)-3)
	for i := 1; i < len(c); i++ {
		b := c[i]
		if b == 0 {
			if i+1 >= len(c) {
				return "", false
			}
			if c[i+1] == 0 {
				return string(out), true
			}
			if c[i+1] == 0xFF {
				out = append(out, 0)
				i++
				continue
			}
			return "", false
		}
		out = append(out, b)
	}
	return "", false
}

// appendNumber writes a number as its nearest float (ordered bits), the integer's difference from that float, and
// its type: equal numbers of any type share their first 17 bytes, and integers past 2^53 still sort exactly.
func appendNumber(b []byte, v any) []byte {
	i, f, isInt, _ := number(v)
	var delta int64
	if isInt {
		f = float64(i)
		if f >= 9.223372036854775807e18 {
			delta = int64(uint64(i) - uint64(1<<63))
		} else {
			delta = i - int64(f)
		}
	}
	if f == 0 {
		f = 0 // -0 is 0
	}
	bits := math.Float64bits(f)
	switch {
	case f != f:
		bits = 0
	case bits>>63 == 0:
		bits ^= 1 << 63
	default:
		bits = ^bits
	}
	b = binary.BigEndian.AppendUint64(append(b, 3), bits)
	b = binary.BigEndian.AppendUint64(b, uint64(delta)^(1<<63))
	tag := byte(3)
	switch v.(type) {
	case int32:
		tag = 1
	case int64:
		tag = 2
	case bson.Decimal128:
		tag = 4
	}
	return append(b, tag)
}

// eqPrefix is the bytes every key equal to v starts with: a number's without its type, any other value's whole.
func eqPrefix(v any) []byte {
	k := appendKey(nil, v)
	if k[0] == 3 {
		return k[:17]
	}
	return k
}

// invert flips every byte from start on: a descending field.
func invert(b []byte, start int) []byte {
	for i := start; i < len(b); i++ {
		b[i] = ^b[i]
	}
	return b
}

// appendField writes one index field, inverted when the index sorts it descending.
func appendField(b []byte, v any, desc bool) []byte {
	n := len(b)
	b = appendKey(b, v)
	if desc {
		invert(b, n)
	}
	return b
}

// keyReader reads values back out of key bytes, for filters tested on index entries before their documents are read.
type keyReader struct {
	b    []byte
	mask byte // 0xFF while reading a descending field
}

func (r *keyReader) byte() (byte, bool) {
	if len(r.b) == 0 {
		return 0, false
	}
	c := r.b[0] ^ r.mask
	r.b = r.b[1:]
	return c, true
}

func (r *keyReader) take(n int) ([]byte, bool) {
	if len(r.b) < n {
		return nil, false
	}
	out := make([]byte, n)
	for i := range out {
		out[i] = r.b[i] ^ r.mask
	}
	r.b = r.b[n:]
	return out, true
}

func (r *keyReader) text() (string, bool) {
	var s []byte
	for {
		c, ok := r.byte()
		if !ok {
			return "", false
		}
		if c != 0 {
			s = append(s, c)
			continue
		}
		d, ok := r.byte()
		if !ok {
			return "", false
		}
		if d == 0 {
			return string(s), true
		}
		s = append(s, 0)
	}
}

// value reads one value; ok is false for bytes that are not a key.
func (r *keyReader) value() (any, bool) {
	c, ok := r.byte()
	if !ok {
		return nil, false
	}
	switch c {
	case 1:
		return bson.MinKey{}, true
	case 2:
		s, ok := r.byte()
		if !ok {
			return nil, false
		}
		if s == emptyByte {
			return emptyArray{}, true
		}
		return nil, true
	case 3:
		p, ok := r.take(17)
		if !ok {
			return nil, false
		}
		bits, delta := binary.BigEndian.Uint64(p[:8]), int64(binary.BigEndian.Uint64(p[8:16])^(1<<63))
		switch {
		case bits == 0:
			bits = math.Float64bits(math.NaN())
		case bits>>63 == 1:
			bits ^= 1 << 63
		default:
			bits = ^bits
		}
		f := math.Float64frombits(bits)
		switch p[16] {
		case 1:
			return int32(int64(f) + delta), true
		case 2:
			if f >= 9.223372036854775807e18 {
				return int64(uint64(delta) + uint64(1<<63)), true
			}
			return int64(f) + delta, true
		}
		return f, true
	case 4:
		s, ok := r.text()
		return s, ok
	case 5:
		d := bson.D{}
		for {
			m, ok := r.byte()
			if !ok {
				return nil, false
			}
			if m == 0 {
				return d, true
			}
			if _, ok = r.byte(); !ok {
				return nil, false
			}
			name, ok := r.text()
			if !ok {
				return nil, false
			}
			v, ok := r.value()
			if !ok {
				return nil, false
			}
			d = append(d, bson.E{Key: name, Value: v})
		}
	case 6:
		a := bson.A{}
		for {
			m, ok := r.byte()
			if !ok {
				return nil, false
			}
			if m == 0 {
				return a, true
			}
			v, ok := r.value()
			if !ok {
				return nil, false
			}
			a = append(a, v)
		}
	case 7:
		p, ok := r.take(5)
		if !ok {
			return nil, false
		}
		data, ok := r.take(int(binary.BigEndian.Uint32(p[:4])))
		return bson.Binary{Subtype: p[4], Data: data}, ok
	case 8:
		p, ok := r.take(12)
		if !ok {
			return nil, false
		}
		var id bson.ObjectID
		copy(id[:], p)
		return id, true
	case 9:
		v, ok := r.byte()
		return v == 1, ok
	case 10:
		p, ok := r.take(8)
		if !ok {
			return nil, false
		}
		return bson.DateTime(int64(binary.BigEndian.Uint64(p) ^ (1 << 63))), true
	case 11:
		p, ok := r.take(8)
		if !ok {
			return nil, false
		}
		return bson.Timestamp{T: binary.BigEndian.Uint32(p[:4]), I: binary.BigEndian.Uint32(p[4:])}, true
	case 12:
		pattern, ok := r.text()
		if !ok {
			return nil, false
		}
		options, ok := r.text()
		return bson.Regex{Pattern: pattern, Options: options}, ok
	case 13:
		return bson.MaxKey{}, true
	case 14:
		p, ok := r.take(4)
		if !ok {
			return nil, false
		}
		raw, ok := r.take(int(binary.BigEndian.Uint32(p)))
		if !ok {
			return nil, false
		}
		var d bson.D
		if bson.Unmarshal(raw, &d) != nil || len(d) != 1 {
			return nil, false
		}
		return d[0].Value, true
	}
	return nil, false
}

// field reads one index field, descending or not.
func (r *keyReader) field(desc bool) (any, bool) {
	if desc {
		r.mask = 0xFF
	} else {
		r.mask = 0
	}
	v, ok := r.value()
	r.mask = 0
	return v, ok
}

// idValue reads an _id back from its key.
func idValue(k []byte) (any, bool) {
	r := keyReader{b: k}
	return r.value()
}

// successor is the first key after every key starting with p: the end of a prefix's range.
func successor(p []byte) []byte {
	out := append([]byte(nil), p...)
	for i := len(out) - 1; i >= 0; i-- {
		if out[i] < 0xFF {
			out[i]++
			return out[:i+1]
		}
	}
	return nil // every byte 0xFF: no end
}
