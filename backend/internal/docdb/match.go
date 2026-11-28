package docdb

import (
	"regexp"
	"strconv"
	"strings"
	"sync"

	"go.mongodb.org/mongo-driver/v2/bson"
)

// A filter is compiled once a call into a tree of nodes, then matched against each document the call reads. The
// operators are the ones AnnexOne uses, with MongoDB's meaning: a field path reaches into arrays of documents
// ("lines.pro_id"), a value matches an array that holds it, null matches a missing field, and $gt, $lt and the like
// only compare values of one type ($gt: "" is any text that is not empty). An operator this package does not know
// is an error, never a silent mismatch.

type node interface{ match(d bson.D) bool }

type andNode []node
type orNode []node
type norNode []node

// exprNode is $expr: an aggregation expression read against the document.
type exprNode struct{ e any }

// pathNode tests one field path with one or more operators, all of which must hold.
type pathNode struct {
	path  string
	parts []string
	ops   []op
}

type opKind int

const (
	opEq opKind = iota
	opNe
	opGt
	opGte
	opLt
	opLte
	opIn
	opNin
	opExists
	opRegex
	opElemMatch
	opSize
	opAll
	opNot
)

type op struct {
	kind opKind
	val  any
	list []any
	re   *regexp.Regexp
	sub  node // $elemMatch on documents
	ops  []op // $elemMatch on values, $not
	set  bool // $exists
}

func (n andNode) match(d bson.D) bool {
	for _, c := range n {
		if !c.match(d) {
			return false
		}
	}
	return true
}
func (n orNode) match(d bson.D) bool {
	for _, c := range n {
		if c.match(d) {
			return true
		}
	}
	return false
}
func (n norNode) match(d bson.D) bool { return !orNode(n).match(d) }
func (n exprNode) match(d bson.D) bool {
	v, err := eval(n.e, d, nil)
	return err == nil && truthy(v)
}
func (n *pathNode) match(d bson.D) bool { return holds(resolve(d, n.parts), n.ops) }

// holds says whether every operator holds for the values a path reached.
func holds(vals []any, ops []op) bool {
	for i := range ops {
		if !ops[i].test(vals) {
			return false
		}
	}
	return true
}

// compile turns a filter (bson.M, bson.D, a struct…) into its node tree.
func compile(filter any) (node, error) {
	d, err := normalDoc(filter)
	if err != nil {
		return nil, err
	}
	return compileDoc(d)
}

func compileDoc(d bson.D) (node, error) {
	out := andNode{}
	for _, e := range d {
		switch e.Key {
		case "$and", "$or", "$nor":
			arr, ok := e.Value.(bson.A)
			if !ok || len(arr) == 0 {
				return nil, errorf("%s needs a non-empty array", e.Key)
			}
			var kids []node
			for _, x := range arr {
				sub, ok := x.(bson.D)
				if !ok {
					return nil, errorf("%s holds documents", e.Key)
				}
				n, err := compileDoc(sub)
				if err != nil {
					return nil, err
				}
				kids = append(kids, n)
			}
			switch e.Key {
			case "$and":
				out = append(out, andNode(kids))
			case "$or":
				out = append(out, orNode(kids))
			default:
				out = append(out, norNode(kids))
			}
		case "$expr":
			out = append(out, exprNode{e.Value})
		case "$comment":
		default:
			if strings.HasPrefix(e.Key, "$") {
				return nil, errorf("unknown top-level operator %s", e.Key)
			}
			ops, err := compileOps(e.Value)
			if err != nil {
				return nil, err
			}
			out = append(out, &pathNode{path: e.Key, parts: strings.Split(e.Key, "."), ops: ops})
		}
	}
	return out, nil
}

// isOps says whether a value is an operator document ({$gt: 1}) rather than a document to compare with.
func isOps(v any) bool {
	d, ok := v.(bson.D)
	return ok && len(d) > 0 && strings.HasPrefix(d[0].Key, "$")
}

// compileOps reads the operators of one field: {$gt: 1, $lt: 5}, a regular expression, or a value to equal.
func compileOps(v any) ([]op, error) {
	if r, ok := v.(bson.Regex); ok {
		re, err := regex(r.Pattern, r.Options)
		return []op{{kind: opRegex, re: re}}, err
	}
	if !isOps(v) {
		return []op{{kind: opEq, val: v}}, nil
	}
	d := v.(bson.D)
	var ops []op
	pattern, options, hasRegex := "", "", false
	for _, e := range d {
		switch e.Key {
		case "$eq", "$ne", "$gt", "$gte", "$lt", "$lte":
			if r, ok := e.Value.(bson.Regex); ok && e.Key == "$eq" {
				re, err := regex(r.Pattern, r.Options)
				if err != nil {
					return nil, err
				}
				ops = append(ops, op{kind: opRegex, re: re})
				continue
			}
			ops = append(ops, op{kind: map[string]opKind{"$eq": opEq, "$ne": opNe, "$gt": opGt, "$gte": opGte, "$lt": opLt, "$lte": opLte}[e.Key], val: e.Value})
		case "$in", "$nin", "$all":
			arr, ok := e.Value.(bson.A)
			if !ok {
				return nil, errorf("%s needs an array", e.Key)
			}
			o := op{kind: map[string]opKind{"$in": opIn, "$nin": opNin, "$all": opAll}[e.Key], list: arr}
			ops = append(ops, o)
		case "$exists":
			ops = append(ops, op{kind: opExists, set: truthy(e.Value)})
		case "$regex":
			hasRegex = true
			switch r := e.Value.(type) {
			case string:
				pattern = r
			case bson.Regex:
				pattern, options = r.Pattern, r.Options+options
			default:
				return nil, errorf("$regex needs text")
			}
		case "$options":
			options += text(e.Value)
		case "$size":
			i, f, isInt, ok := number(e.Value)
			if !ok || (!isInt && f != float64(int64(f))) {
				return nil, errorf("$size needs a whole number")
			}
			if !isInt {
				i = int64(f)
			}
			ops = append(ops, op{kind: opSize, val: i})
		case "$elemMatch":
			sub, ok := e.Value.(bson.D)
			if !ok {
				return nil, errorf("$elemMatch needs a document")
			}
			o := op{kind: opElemMatch}
			if isOps(sub) && !strings.HasPrefix(sub[0].Key, "$and") && !strings.HasPrefix(sub[0].Key, "$or") && !strings.HasPrefix(sub[0].Key, "$nor") {
				inner, err := compileOps(sub)
				if err != nil {
					return nil, err
				}
				o.ops = inner
			} else {
				n, err := compileDoc(sub)
				if err != nil {
					return nil, err
				}
				o.sub = n
			}
			ops = append(ops, o)
		case "$not":
			inner, err := compileOps(e.Value)
			if err != nil {
				return nil, err
			}
			ops = append(ops, op{kind: opNot, ops: inner})
		case "$comment":
		default:
			return nil, errorf("unknown operator %s", e.Key)
		}
	}
	if hasRegex {
		re, err := regex(pattern, options)
		if err != nil {
			return nil, err
		}
		ops = append(ops, op{kind: opRegex, re: re, val: bson.Regex{Pattern: pattern, Options: options}})
	}
	return ops, nil
}

var regexCache sync.Map

// regex compiles a MongoDB regular expression with its options (i, m, s, x) for Go, once.
func regex(pattern, options string) (*regexp.Regexp, error) {
	key := options + "/" + pattern
	if re, ok := regexCache.Load(key); ok {
		return re.(*regexp.Regexp), nil
	}
	flags := ""
	for _, o := range options {
		switch o {
		case 'i', 'm', 's':
			flags += string(o)
		case 'x':
			// Extended: whitespace and # comments in the pattern are left out.
			var b strings.Builder
			for _, line := range strings.Split(pattern, "\n") {
				line, _, _ = strings.Cut(line, "#")
				b.WriteString(strings.Join(strings.Fields(line), ""))
			}
			pattern = b.String()
		}
	}
	if flags != "" {
		pattern = "(?" + flags + ")" + pattern
	}
	re, err := regexp.Compile(pattern)
	if err != nil {
		return nil, errorf("bad regular expression: %v", err)
	}
	if n := 0; true {
		regexCache.Range(func(any, any) bool { n++; return n < 4096 })
		if n < 4096 {
			regexCache.Store(key, re)
		}
	}
	return re, nil
}

// resolve is every value a field path reaches in a document: through documents by name, through arrays by position
// ("tags.0") or into each document they hold ("lines.pro_id"). A path that reaches nothing yields missing.
func resolve(v any, parts []string) []any {
	if len(parts) == 0 {
		return []any{v}
	}
	switch x := v.(type) {
	case bson.D:
		f, ok := lookup(x, parts[0])
		if !ok {
			return []any{missing}
		}
		return resolve(f, parts[1:])
	case bson.A:
		if i, ok := position(parts[0]); ok {
			if i < len(x) {
				return resolve(x[i], parts[1:])
			}
			return []any{missing}
		}
		var out []any
		for _, e := range x {
			if d, ok := e.(bson.D); ok {
				out = append(out, resolve(d, parts)...)
			}
		}
		if len(out) == 0 {
			out = append(out, missing)
		}
		return out
	}
	return []any{missing}
}

// position reads a path part that names an array position: digits only.
func position(s string) (int, bool) {
	if s == "" || len(s) > 9 {
		return 0, false
	}
	for _, r := range s {
		if r < '0' || r > '9' {
			return 0, false
		}
	}
	i, _ := strconv.Atoi(s)
	return i, true
}

// expand is the values a comparison looks at: a value, and each element of it when it is an array.
func expand(vals []any) []any {
	out := make([]any, 0, len(vals))
	for _, v := range vals {
		out = append(out, v)
		if a, ok := v.(bson.A); ok {
			out = append(out, a...)
		}
	}
	return out
}

func isNull(v any) bool {
	switch v.(type) {
	case nil, missingT, bson.Undefined:
		return true
	}
	return false
}

func (o *op) test(vals []any) bool {
	switch o.kind {
	case opEq:
		return eqAny(vals, o.val)
	case opNe:
		return !eqAny(vals, o.val)
	case opGt, opGte, opLt, opLte:
		if isNull(o.val) {
			// $gte and $lte null are null's equality; $gt and $lt null match nothing.
			return (o.kind == opGte || o.kind == opLte) && eqAny(vals, nil)
		}
		for _, v := range expand(vals) {
			if class(v) != class(o.val) {
				continue
			}
			c := compare(v, o.val)
			if (o.kind == opGt && c > 0) || (o.kind == opGte && c >= 0) || (o.kind == opLt && c < 0) || (o.kind == opLte && c <= 0) {
				return true
			}
		}
		return false
	case opIn:
		return inAny(vals, o.list)
	case opNin:
		return !inAny(vals, o.list)
	case opExists:
		found := false
		for _, v := range vals {
			if _, gone := v.(missingT); !gone {
				found = true
				break
			}
		}
		return found == o.set
	case opRegex:
		for _, v := range expand(vals) {
			switch s := v.(type) {
			case string, bson.Symbol:
				if o.re.MatchString(text(s)) {
					return true
				}
			case bson.Regex:
				if r, ok := o.val.(bson.Regex); ok && s == r {
					return true
				}
			}
		}
		return false
	case opSize:
		for _, v := range vals {
			if a, ok := v.(bson.A); ok && int64(len(a)) == o.val.(int64) {
				return true
			}
		}
		return false
	case opElemMatch:
		for _, v := range vals {
			a, ok := v.(bson.A)
			if !ok {
				continue
			}
			for _, e := range a {
				if o.sub != nil {
					if d, ok := e.(bson.D); ok && o.sub.match(d) {
						return true
					}
				} else if holds([]any{e}, o.ops) {
					return true
				}
			}
		}
		return false
	case opAll:
		if len(o.list) == 0 {
			return false
		}
		for _, want := range o.list {
			if d, ok := want.(bson.D); ok && len(d) == 1 && d[0].Key == "$elemMatch" {
				ops, err := compileOps(d)
				if err != nil || !holds(vals, ops) {
					return false
				}
				continue
			}
			if !inAny(vals, bson.A{want}) {
				return false
			}
		}
		return true
	case opNot:
		return !holds(vals, o.ops)
	}
	return false
}

// eqAny says whether a path's values equal want: one of them, an element of one that is an array, or, for null, a
// missing field.
func eqAny(vals []any, want any) bool {
	if isNull(want) {
		for _, v := range expand(vals) {
			if isNull(v) {
				return true
			}
		}
		return false
	}
	for _, v := range expand(vals) {
		if equal(v, want) {
			return true
		}
	}
	return false
}

// inAny is $in: a value equals one of the list, or matches one of its regular expressions.
func inAny(vals []any, list []any) bool {
	for _, want := range list {
		if r, ok := want.(bson.Regex); ok {
			re, err := regex(r.Pattern, r.Options)
			if err != nil {
				continue
			}
			for _, v := range expand(vals) {
				if s, ok := v.(string); ok && re.MatchString(s) {
					return true
				}
			}
			continue
		}
		if eqAny(vals, want) {
			return true
		}
	}
	return false
}

// conjuncts is the parts of a filter that must all hold: its top-level fields and those of top-level $ands.
func conjuncts(n node) []node {
	a, ok := n.(andNode)
	if !ok {
		return []node{n}
	}
	var out []node
	for _, c := range a {
		out = append(out, conjuncts(c)...)
	}
	return out
}
