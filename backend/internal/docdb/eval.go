package docdb

import (
	"fmt"
	"math"
	"slices"
	"strconv"
	"strings"
	"time"

	"go.mongodb.org/mongo-driver/v2/bson"
)

// eval evaluates a MongoDB aggregation expression against doc (and optional stage variables).
func eval(expr any, doc bson.D, vars map[string]any) (any, error) {
	switch x := expr.(type) {
	case string:
		if strings.HasPrefix(x, "$$") {
			if vars != nil {
				if v, ok := vars[x[2:]]; ok {
					return v, nil
				}
			}
			return missing, nil
		}
		if strings.HasPrefix(x, "$") {
			return evalPath(doc, strings.Split(x[1:], ".")), nil
		}
		return x, nil
	case bson.D:
		if len(x) > 0 && strings.HasPrefix(x[0].Key, "$") {
			return evalOp(x, doc, vars)
		}
		out := make(bson.D, len(x))
		for i, e := range x {
			v, err := eval(e.Value, doc, vars)
			if err != nil {
				return nil, err
			}
			if _, isMiss := v.(missingT); isMiss {
				v = nil
			}
			out[i] = bson.E{Key: e.Key, Value: v}
		}
		return out, nil
	case bson.A:
		out := make(bson.A, len(x))
		for i, item := range x {
			v, err := eval(item, doc, vars)
			if err != nil {
				return nil, err
			}
			if _, isMiss := v.(missingT); isMiss {
				v = nil
			}
			out[i] = v
		}
		return out, nil
	}
	return expr, nil
}

// evalPath resolves a dotted field path for aggregation expressions: missing yields missingT,
// scalar paths yield the value, and traversing an array of documents collects a bson.A of field values.
func evalPath(v any, parts []string) any {
	if len(parts) == 0 {
		return v
	}
	switch x := v.(type) {
	case bson.D:
		f, ok := lookup(x, parts[0])
		if !ok {
			return missing
		}
		return evalPath(f, parts[1:])
	case bson.A:
		if idx, ok := position(parts[0]); ok {
			if idx < len(x) {
				return evalPath(x[idx], parts[1:])
			}
			return missing
		}
		out := bson.A{}
		for _, elem := range x {
			if d, ok := elem.(bson.D); ok {
				sub := evalPath(d, parts)
				if _, isMiss := sub.(missingT); !isMiss {
					out = append(out, sub)
				}
			}
		}
		return out
	}
	return missing
}

func evalOp(d bson.D, doc bson.D, vars map[string]any) (any, error) {
	opName, arg := d[0].Key, d[0].Value
	switch opName {
	case "$literal":
		return arg, nil
	case "$ifNull":
		arr, ok := arg.(bson.A)
		if !ok || len(arr) < 2 {
			return nil, errorf("$ifNull expects [expr, fallback]")
		}
		for i := 0; i < len(arr)-1; i++ {
			v, err := eval(arr[i], doc, vars)
			if err != nil {
				return nil, err
			}
			if !isNull(v) {
				return v, nil
			}
		}
		return eval(arr[len(arr)-1], doc, vars)
	case "$cond":
		var cExpr, tExpr, eExpr any
		switch a := arg.(type) {
		case bson.A:
			if len(a) != 3 {
				return nil, errorf("$cond expects 3 elements")
			}
			cExpr, tExpr, eExpr = a[0], a[1], a[2]
		case bson.D:
			cExpr, _ = lookup(a, "if")
			tExpr, _ = lookup(a, "then")
			eExpr, _ = lookup(a, "else")
		default:
			return nil, errorf("$cond expects array or object")
		}
		cv, err := eval(cExpr, doc, vars)
		if err != nil {
			return nil, err
		}
		if truthy(cv) {
			return eval(tExpr, doc, vars)
		}
		return eval(eExpr, doc, vars)
	case "$eq", "$ne", "$gt", "$gte", "$lt", "$lte":
		arr, ok := arg.(bson.A)
		if !ok || len(arr) != 2 {
			return nil, errorf("%s expects 2 elements", opName)
		}
		a, err := eval(arr[0], doc, vars)
		if err != nil {
			return nil, err
		}
		b, err := eval(arr[1], doc, vars)
		if err != nil {
			return nil, err
		}
		if _, m := a.(missingT); m {
			a = nil
		}
		if _, m := b.(missingT); m {
			b = nil
		}
		c := compare(a, b)
		switch opName {
		case "$eq":
			return equal(a, b), nil
		case "$ne":
			return !equal(a, b), nil
		case "$gt":
			return c > 0, nil
		case "$gte":
			return c >= 0, nil
		case "$lt":
			return c < 0, nil
		case "$lte":
			return c <= 0, nil
		}
	case "$and":
		arr, ok := arg.(bson.A)
		if !ok {
			return nil, errorf("$and expects array")
		}
		for _, item := range arr {
			v, err := eval(item, doc, vars)
			if err != nil {
				return nil, err
			}
			if !truthy(v) {
				return false, nil
			}
		}
		return true, nil
	case "$or":
		arr, ok := arg.(bson.A)
		if !ok {
			return nil, errorf("$or expects array")
		}
		for _, item := range arr {
			v, err := eval(item, doc, vars)
			if err != nil {
				return nil, err
			}
			if truthy(v) {
				return true, nil
			}
		}
		return false, nil
	case "$not":
		if arr, ok := arg.(bson.A); ok && len(arr) == 1 {
			arg = arr[0]
		}
		v, err := eval(arg, doc, vars)
		if err != nil {
			return nil, err
		}
		return !truthy(v), nil
	case "$multiply":
		arr, ok := arg.(bson.A)
		if !ok {
			return nil, errorf("$multiply expects array")
		}
		var intProd int64 = 1
		var floatProd float64 = 1
		useFloat := false
		for _, item := range arr {
			v, err := eval(item, doc, vars)
			if err != nil {
				return nil, err
			}
			if isNull(v) {
				return nil, nil
			}
			i, f, isInt, ok := number(v)
			if !ok {
				return nil, errorf("$multiply needs numbers")
			}
			if isInt && !useFloat {
				intProd *= i
				floatProd = float64(intProd)
			} else {
				if !useFloat {
					floatProd = float64(intProd)
					useFloat = true
				}
				floatProd *= f
			}
		}
		if useFloat {
			return floatProd, nil
		}
		return intProd, nil
	case "$add":
		arr, ok := arg.(bson.A)
		if !ok {
			return nil, errorf("$add expects array")
		}
		var intSum int64
		var floatSum float64
		useFloat := false
		for _, item := range arr {
			v, err := eval(item, doc, vars)
			if err != nil {
				return nil, err
			}
			if isNull(v) {
				return nil, nil
			}
			i, f, isInt, ok := number(v)
			if !ok {
				return nil, errorf("$add needs numbers")
			}
			if isInt && !useFloat {
				intSum += i
			} else {
				if !useFloat {
					floatSum = float64(intSum)
					useFloat = true
				}
				floatSum += f
			}
		}
		if useFloat {
			return floatSum, nil
		}
		return intSum, nil
	case "$subtract":
		arr, ok := arg.(bson.A)
		if !ok || len(arr) != 2 {
			return nil, errorf("$subtract expects 2 elements")
		}
		a, err := eval(arr[0], doc, vars)
		if err != nil {
			return nil, err
		}
		b, err := eval(arr[1], doc, vars)
		if err != nil {
			return nil, err
		}
		if isNull(a) || isNull(b) {
			return nil, nil
		}
		ai, af, aInt, ok1 := number(a)
		bi, bf, bInt, ok2 := number(b)
		if !ok1 || !ok2 {
			return nil, errorf("$subtract needs numbers")
		}
		if aInt && bInt {
			return ai - bi, nil
		}
		if aInt {
			af = float64(ai)
		}
		if bInt {
			bf = float64(bi)
		}
		return af - bf, nil
	case "$size":
		v, err := eval(arg, doc, vars)
		if err != nil {
			return nil, err
		}
		if a, ok := v.(bson.A); ok {
			return int32(len(a)), nil
		}
		return int32(0), nil
	case "$dateToString":
		spec, ok := arg.(bson.D)
		if !ok {
			return nil, errorf("$dateToString expects document")
		}
		dateExpr, _ := lookup(spec, "date")
		formatV, _ := lookup(spec, "format")
		tzV, _ := lookup(spec, "timezone")
		dv, err := eval(dateExpr, doc, vars)
		if err != nil {
			return nil, err
		}
		if isNull(dv) {
			return nil, nil
		}
		dt, ok := dv.(bson.DateTime)
		if !ok {
			return nil, errorf("$dateToString needs DateTime")
		}
		t := dt.Time().UTC()
		if tz := text(tzV); tz != "" {
			if loc := parseTZ(tz); loc != nil {
				t = t.In(loc)
			}
		}
		fmtStr := text(formatV)
		if fmtStr == "" {
			fmtStr = "%Y-%m-%dT%H:%M:%S.%LZ"
		}
		return formatDateMongo(t, fmtStr), nil
	}
	return nil, errorf("unknown expression operator %s", opName)
}

func parseTZ(tz string) *time.Location {
	if tz == "UTC" || tz == "Z" {
		return time.UTC
	}
	if len(tz) >= 5 && (tz[0] == '+' || tz[0] == '-') {
		sign := 1
		if tz[0] == '-' {
			sign = -1
		}
		clean := strings.ReplaceAll(tz[1:], ":", "")
		if len(clean) == 4 {
			h, err1 := strconv.Atoi(clean[:2])
			m, err2 := strconv.Atoi(clean[2:])
			if err1 == nil && err2 == nil {
				return time.FixedZone(tz, sign*(h*3600+m*60))
			}
		}
	}
	loc, err := time.LoadLocation(tz)
	if err == nil {
		return loc
	}
	return nil
}

func formatDateMongo(t time.Time, f string) string {
	r := strings.NewReplacer(
		"%Y", fmt.Sprintf("%04d", t.Year()),
		"%m", fmt.Sprintf("%02d", int(t.Month())),
		"%d", fmt.Sprintf("%02d", t.Day()),
		"%H", fmt.Sprintf("%02d", t.Hour()),
		"%M", fmt.Sprintf("%02d", t.Minute()),
		"%S", fmt.Sprintf("%02d", t.Second()),
		"%L", fmt.Sprintf("%03d", t.Nanosecond()/1e6),
	)
	return r.Replace(f)
}

// projectDoc applies a MongoDB find projection to doc.
func projectDoc(doc bson.D, proj bson.D) bson.D {
	if len(proj) == 0 {
		return doc
	}
	includeID := true
	hasIDSpec := false
	inclusive := false
	exclusive := false
	for _, e := range proj {
		if e.Key == "_id" {
			hasIDSpec = true
			includeID = truthy(e.Value)
			continue
		}
		if truthy(e.Value) {
			inclusive = true
		} else {
			exclusive = true
		}
	}
	if !inclusive && !exclusive {
		// Only _id was mentioned (e.g. {_id: 0} or {_id: 1})
		if hasIDSpec && !includeID {
			return slices.DeleteFunc(slices.Clone(doc), func(e bson.E) bool { return e.Key == "_id" })
		}
		if hasIDSpec && includeID {
			if id, ok := lookup(doc, "_id"); ok {
				return bson.D{{Key: "_id", Value: id}}
			}
			return bson.D{}
		}
		return doc
	}
	if inclusive {
		out := bson.D{}
		if includeID {
			if id, ok := lookup(doc, "_id"); ok {
				out = append(out, bson.E{Key: "_id", Value: id})
			}
		}
		for _, e := range proj {
			if e.Key == "_id" || !truthy(e.Value) {
				continue
			}
			copyPath(&out, doc, strings.Split(e.Key, "."))
		}
		return out
	}
	// Exclusive projection: copy doc without excluded paths.
	out := cloneDoc(doc)
	if hasIDSpec && !includeID {
		out = removePath(out, []string{"_id"})
	}
	for _, e := range proj {
		if e.Key == "_id" || truthy(e.Value) {
			continue
		}
		out = removePath(out, strings.Split(e.Key, "."))
	}
	return out
}

func copyPath(dst *bson.D, src bson.D, parts []string) {
	if len(parts) == 0 {
		return
	}
	v, ok := lookup(src, parts[0])
	if !ok {
		return
	}
	if len(parts) == 1 {
		setTopField(dst, parts[0], v)
		return
	}
	switch x := v.(type) {
	case bson.D:
		existing, _ := lookup(*dst, parts[0])
		sub, _ := existing.(bson.D)
		copyPath(&sub, x, parts[1:])
		if len(sub) > 0 {
			setTopField(dst, parts[0], sub)
		}
	case bson.A:
		existing, _ := lookup(*dst, parts[0])
		arr, _ := existing.(bson.A)
		if len(arr) != len(x) {
			arr = make(bson.A, len(x))
			for i := range arr {
				arr[i] = bson.D{}
			}
		}
		anySet := false
		for i, elem := range x {
			if d, ok := elem.(bson.D); ok {
				sub, _ := arr[i].(bson.D)
				copyPath(&sub, d, parts[1:])
				arr[i] = sub
				if len(sub) > 0 {
					anySet = true
				}
			}
		}
		if anySet || len(x) == 0 {
			setTopField(dst, parts[0], arr)
		}
	}
}

func setTopField(d *bson.D, key string, val any) {
	for i := range *d {
		if (*d)[i].Key == key {
			(*d)[i].Value = val
			return
		}
	}
	*d = append(*d, bson.E{Key: key, Value: val})
}

func removePath(d bson.D, parts []string) bson.D {
	if len(parts) == 0 {
		return d
	}
	if len(parts) == 1 {
		return slices.DeleteFunc(d, func(e bson.E) bool { return e.Key == parts[0] })
	}
	for i := range d {
		if d[i].Key == parts[0] {
			switch x := d[i].Value.(type) {
			case bson.D:
				d[i].Value = removePath(x, parts[1:])
			case bson.A:
				out := make(bson.A, len(x))
				for j, elem := range x {
					if sub, ok := elem.(bson.D); ok {
						out[j] = removePath(sub, parts[1:])
					} else {
						out[j] = elem
					}
				}
				d[i].Value = out
			}
		}
	}
	return d
}

func cloneDoc(d bson.D) bson.D {
	out := make(bson.D, len(d))
	for i, e := range d {
		out[i] = bson.E{Key: e.Key, Value: cloneVal(e.Value)}
	}
	return out
}

func cloneVal(v any) any {
	switch x := v.(type) {
	case bson.D:
		return cloneDoc(x)
	case bson.A:
		out := make(bson.A, len(x))
		for i, e := range x {
			out[i] = cloneVal(e)
		}
		return out
	case bson.Binary:
		cp := make([]byte, len(x.Data))
		copy(cp, x.Data)
		return bson.Binary{Subtype: x.Subtype, Data: cp}
	}
	return v
}

// sortDocs orders docs in place according to a MongoDB sort specification (bson.D).
func sortDocs(docs []bson.D, sortSpec bson.D) {
	if len(sortSpec) == 0 || len(docs) <= 1 {
		return
	}
	type sortKey struct {
		parts []string
		desc  bool
	}
	keys := make([]sortKey, len(sortSpec))
	for i, e := range sortSpec {
		_, f, isInt, _ := number(e.Value)
		var iv int64
		if isInt {
			iv, _, _, _ = number(e.Value)
			f = float64(iv)
		}
		keys[i] = sortKey{parts: strings.Split(e.Key, "."), desc: f < 0}
	}
	slices.SortStableFunc(docs, func(a, b bson.D) int {
		for _, k := range keys {
			va := sortVal(a, k.parts, k.desc)
			vb := sortVal(b, k.parts, k.desc)
			c := compare(va, vb)
			if c != 0 {
				if k.desc {
					return -c
				}
				return c
			}
		}
		return 0
	})
}

func sortVal(d bson.D, parts []string, desc bool) any {
	vals := resolve(d, parts)
	if len(vals) == 0 {
		return nil
	}
	// For arrays, MongoDB sorts by the minimum element (ascending) or maximum element (descending).
	expanded := expand(vals)
	if len(expanded) == 0 {
		return nil
	}
	best := expanded[0]
	if _, m := best.(missingT); m {
		best = nil
	}
	for _, v := range expanded[1:] {
		if _, m := v.(missingT); m {
			v = nil
		}
		c := compare(v, best)
		if (!desc && c < 0) || (desc && c > 0) {
			best = v
		}
	}
	return best
}

// runPipeline executes MongoDB aggregation pipeline stages over docs.
func runPipeline(docs []bson.D, stages []bson.D) ([]bson.D, error) {
	cur := docs
	for _, st := range stages {
		if len(st) != 1 {
			return nil, errorf("pipeline stage must have 1 key")
		}
		name, arg := st[0].Key, st[0].Value
		var err error
		switch name {
		case "$match":
			n, err := compile(arg)
			if err != nil {
				return nil, err
			}
			next := make([]bson.D, 0, len(cur))
			for _, d := range cur {
				if n.match(d) {
					next = append(next, d)
				}
			}
			cur = next
		case "$sort":
			sd, err := normalDoc(arg)
			if err != nil {
				return nil, err
			}
			sortDocs(cur, sd)
		case "$skip":
			i, f, isInt, ok := number(arg)
			if !ok {
				return nil, errorf("$skip needs a number")
			}
			if !isInt {
				i = int64(f)
			}
			if i <= 0 {
				continue
			}
			if i >= int64(len(cur)) {
				cur = nil
			} else {
				cur = cur[i:]
			}
		case "$limit":
			i, f, isInt, ok := number(arg)
			if !ok {
				return nil, errorf("$limit needs a number")
			}
			if !isInt {
				i = int64(f)
			}
			if i < 0 {
				return nil, errorf("$limit must be non-negative")
			}
			if int64(len(cur)) > i {
				cur = cur[:i]
			}
		case "$unwind":
			cur, err = stageUnwind(cur, arg)
			if err != nil {
				return nil, err
			}
		case "$group":
			gd, err := normalDoc(arg)
			if err != nil {
				return nil, err
			}
			cur, err = stageGroup(cur, gd)
			if err != nil {
				return nil, err
			}
		case "$set", "$addFields":
			sd, err := normalDoc(arg)
			if err != nil {
				return nil, err
			}
			next := make([]bson.D, len(cur))
			for i, d := range cur {
				cp := cloneDoc(d)
				for _, e := range sd {
					v, err := eval(e.Value, d, nil)
					if err != nil {
						return nil, err
					}
					if _, m := v.(missingT); !m {
						setPathDoc(&cp, strings.Split(e.Key, "."), v)
					}
				}
				next[i] = cp
			}
			cur = next
		case "$unset":
			var fields []string
			switch x := arg.(type) {
			case string:
				fields = []string{x}
			case bson.A:
				for _, f := range x {
					fields = append(fields, text(f))
				}
			}
			next := make([]bson.D, len(cur))
			for i, d := range cur {
				cp := cloneDoc(d)
				for _, f := range fields {
					cp = removePath(cp, strings.Split(f, "."))
				}
				next[i] = cp
			}
			cur = next
		case "$project":
			pd, err := normalDoc(arg)
			if err != nil {
				return nil, err
			}
			cur, err = stageProject(cur, pd)
			if err != nil {
				return nil, err
			}
		case "$facet":
			fd, err := normalDoc(arg)
			if err != nil {
				return nil, err
			}
			res := make(bson.D, 0, len(fd))
			for _, e := range fd {
				arr, ok := e.Value.(bson.A)
				if !ok {
					return nil, errorf("$facet branch %s must be array", e.Key)
				}
				subStages := make([]bson.D, len(arr))
				for i, s := range arr {
					sd, err := normalDoc(s)
					if err != nil {
						return nil, err
					}
					subStages[i] = sd
				}
				out, err := runPipeline(cur, subStages)
				if err != nil {
					return nil, err
				}
				a := make(bson.A, len(out))
				for i, d := range out {
					a[i] = d
				}
				res = append(res, bson.E{Key: e.Key, Value: a})
			}
			cur = []bson.D{res}
		default:
			return nil, errorf("unknown pipeline stage %s", name)
		}
	}
	return cur, nil
}

func stageUnwind(docs []bson.D, arg any) ([]bson.D, error) {
	var path string
	preserve := false
	switch x := arg.(type) {
	case string:
		path = x
	case bson.D:
		p, _ := lookup(x, "path")
		path = text(p)
		if pr, ok := lookup(x, "preserveNullAndEmptyArrays"); ok {
			preserve = truthy(pr)
		}
	default:
		return nil, errorf("$unwind expects string or document")
	}
	path = strings.TrimPrefix(path, "$")
	parts := strings.Split(path, ".")
	var out []bson.D
	for _, d := range docs {
		v := evalPath(d, parts)
		arr, ok := v.(bson.A)
		if !ok {
			if preserve && isNull(v) {
				out = append(out, cloneDoc(d))
			}
			continue
		}
		if len(arr) == 0 {
			if preserve {
				cp := removePath(cloneDoc(d), parts)
				out = append(out, cp)
			}
			continue
		}
		for _, elem := range arr {
			cp := cloneDoc(d)
			setPathDoc(&cp, parts, elem)
			out = append(out, cp)
		}
	}
	return out, nil
}

func stageGroup(docs []bson.D, spec bson.D) ([]bson.D, error) {
	idExpr, ok := lookup(spec, "_id")
	if !ok {
		return nil, errorf("$group requires _id")
	}
	type accField struct {
		name string
		op   string
		arg  any
	}
	var accs []accField
	for _, e := range spec {
		if e.Key == "_id" {
			continue
		}
		ad, ok := e.Value.(bson.D)
		if !ok || len(ad) != 1 {
			return nil, errorf("$group accumulator %s must be 1-key doc", e.Key)
		}
		accs = append(accs, accField{name: e.Key, op: ad[0].Key, arg: ad[0].Value})
	}
	type groupBucket struct {
		id   any
		vals []any
		seen [][]any // for $addToSet
	}
	order := [][]byte{}
	buckets := map[string]*groupBucket{}
	for _, d := range docs {
		gid, err := eval(idExpr, d, nil)
		if err != nil {
			return nil, err
		}
		if _, m := gid.(missingT); m {
			gid = nil
		}
		gk := string(appendKey(nil, gid))
		b := buckets[gk]
		if b == nil {
			b = &groupBucket{
				id:   gid,
				vals: make([]any, len(accs)),
				seen: make([][]any, len(accs)),
			}
			for i, a := range accs {
				switch a.op {
				case "$sum":
					b.vals[i] = int64(0)
				case "$addToSet", "$push":
					b.vals[i] = bson.A{}
				}
			}
			buckets[gk] = b
			order = append(order, []byte(gk))
		}
		for i, a := range accs {
			v, err := eval(a.arg, d, nil)
			if err != nil {
				return nil, err
			}
			switch a.op {
			case "$sum":
				if isNull(v) {
					continue
				}
				vi, vf, vInt, vok := number(v)
				if !vok {
					continue
				}
				ci, cf, cInt, _ := number(b.vals[i])
				if cInt && vInt {
					b.vals[i] = ci + vi
				} else {
					if cInt {
						cf = float64(ci)
					}
					if vInt {
						vf = float64(vi)
					}
					b.vals[i] = cf + vf
				}
			case "$min":
				if isNull(v) {
					continue
				}
				if b.vals[i] == nil || compare(v, b.vals[i]) < 0 {
					b.vals[i] = v
				}
			case "$max":
				if isNull(v) {
					continue
				}
				if b.vals[i] == nil || compare(v, b.vals[i]) > 0 {
					b.vals[i] = v
				}
			case "$first":
				if b.vals[i] == nil {
					if _, m := v.(missingT); m {
						b.vals[i] = nil
					} else {
						b.vals[i] = v
					}
				}
			case "$last":
				if _, m := v.(missingT); m {
					b.vals[i] = nil
				} else {
					b.vals[i] = v
				}
			case "$push":
				if _, m := v.(missingT); !m {
					b.vals[i] = append(b.vals[i].(bson.A), v)
				}
			case "$addToSet":
				if _, m := v.(missingT); m {
					continue
				}
				dup := false
				for _, prev := range b.seen[i] {
					if equal(prev, v) {
						dup = true
						break
					}
				}
				if !dup {
					b.seen[i] = append(b.seen[i], v)
					b.vals[i] = append(b.vals[i].(bson.A), v)
				}
			default:
				return nil, errorf("unknown accumulator %s", a.op)
			}
		}
	}
	out := make([]bson.D, len(order))
	for idx, gk := range order {
		b := buckets[string(gk)]
		row := bson.D{{Key: "_id", Value: b.id}}
		for i, a := range accs {
			val := b.vals[i]
			if a.op == "$sum" {
				// Keep int64 unless fractional; avoid NaN issues.
				if f, ok := val.(float64); ok && math.IsNaN(f) {
					val = 0.0
				}
			}
			row = append(row, bson.E{Key: a.name, Value: val})
		}
		out[idx] = row
	}
	return out, nil
}

func stageProject(docs []bson.D, spec bson.D) ([]bson.D, error) {
	// Check if spec has expressions or inclusion/exclusion flags.
	includeID := true
	hasID := false
	hasExprOrInclude := false
	for _, e := range spec {
		if e.Key == "_id" {
			hasID = true
			if s, ok := e.Value.(string); ok && strings.HasPrefix(s, "$") {
				hasExprOrInclude = true
			} else if _, ok := e.Value.(bson.D); ok {
				hasExprOrInclude = true
			} else {
				includeID = truthy(e.Value)
			}
			continue
		}
		if s, ok := e.Value.(string); ok && strings.HasPrefix(s, "$") {
			hasExprOrInclude = true
		} else if _, ok := e.Value.(bson.D); ok {
			hasExprOrInclude = true
		} else if truthy(e.Value) {
			hasExprOrInclude = true
		}
	}
	if !hasExprOrInclude && (!hasID || !includeID) {
		out := make([]bson.D, len(docs))
		for i, d := range docs {
			out[i] = projectDoc(d, spec)
		}
		return out, nil
	}
	splitKeys := make([][]string, len(spec))
	for j, e := range spec {
		splitKeys[j] = strings.Split(e.Key, ".")
	}
	out := make([]bson.D, len(docs))
	for i, d := range docs {
		row := make(bson.D, 0, len(spec)+1)
		if includeID {
			if id, ok := lookup(d, "_id"); ok {
				row = append(row, bson.E{Key: "_id", Value: id})
			}
		}
		for j, e := range spec {
			if e.Key == "_id" {
				if hasID && !includeID {
					continue
				}
				if s, ok := e.Value.(string); ok && strings.HasPrefix(s, "$") {
					v, err := eval(s, d, nil)
					if err != nil {
						return nil, err
					}
					setTopField(&row, "_id", v)
				}
				continue
			}
			if _, ok := e.Value.(string); ok || isExprDoc(e.Value) {
				v, err := eval(e.Value, d, nil)
				if err != nil {
					return nil, err
				}
				if _, m := v.(missingT); !m {
					setTopField(&row, e.Key, v)
				}
			} else if truthy(e.Value) {
				copyPath(&row, d, splitKeys[j])
			}
		}
		out[i] = row
	}
	return out, nil
}

func isExprDoc(v any) bool {
	d, ok := v.(bson.D)
	return ok && len(d) > 0 && strings.HasPrefix(d[0].Key, "$")
}
