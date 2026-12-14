package docdb

import (
	"bytes"
	"encoding/binary"
	"hash/fnv"
	"regexp"
	"slices"
	"strconv"
	"strings"

	"annexprime/backend/internal/docdb/options"
	"go.mongodb.org/mongo-driver/v2/bson"
)

const globalBuckets = 8

type indexField struct {
	path  string
	parts []string
	desc  bool
}

type indexDef struct {
	name        string
	keysDoc     bson.D
	fields      []indexField
	unique      bool
	partial     node
	partialDoc  bson.D
	expireField string
	expireAfter int32
	bucketed    bool // 1-field non-unique range/sort index spread across globalBuckets partitions
}

type indexEntry struct {
	i  string
	p  []byte
	c  []byte
	uk []byte // populated only when unique
}

// defaultIndexName builds the canonical index name (e.g. "tid_1_c_at_-1__id_1").
func defaultIndexName(keys bson.D) string {
	parts := make([]string, 0, len(keys)*2)
	for _, e := range keys {
		dir := "1"
		if _, f, isInt, ok := number(e.Value); ok {
			if isInt {
				iv, _, _, _ := number(e.Value)
				f = float64(iv)
			}
			if f < 0 {
				dir = "-1"
			}
		}
		parts = append(parts, e.Key, dir)
	}
	return strings.Join(parts, "_")
}

func compileIndexModel(m IndexModel) (*indexDef, error) {
	kd, err := normalDoc(m.Keys)
	if err != nil {
		return nil, err
	}
	if len(kd) == 0 {
		return nil, errorf("index keys cannot be empty")
	}
	var o options.IndexOptions
	if m.Options != nil {
		for _, set := range m.Options.List() {
			_ = set(&o)
		}
	}
	name := defaultIndexName(kd)
	if o.Name != nil && *o.Name != "" {
		name = *o.Name
	}
	fields := make([]indexField, len(kd))
	for i, e := range kd {
		desc := false
		if iv, f, isInt, ok := number(e.Value); ok {
			if (isInt && iv < 0) || (!isInt && f < 0) {
				desc = true
			}
		}
		fields[i] = indexField{path: e.Key, parts: strings.Split(e.Key, "."), desc: desc}
	}
	def := &indexDef{
		name:    name,
		keysDoc: kd,
		fields:  fields,
		unique:  o.Unique != nil && *o.Unique,
	}
	if o.PartialFilterExpression != nil {
		pd, err := normalDoc(o.PartialFilterExpression)
		if err != nil {
			return nil, err
		}
		pnode, err := compileDoc(pd)
		if err != nil {
			return nil, err
		}
		def.partial = pnode
		def.partialDoc = pd
	}
	if o.ExpireAfterSeconds != nil && *o.ExpireAfterSeconds > 0 {
		def.expireField = fields[0].path
		def.expireAfter = *o.ExpireAfterSeconds
	}
	// Single-field non-unique indexes on time/due/expiry/price fields are queried by range or global sort
	// without an equality value, so spread them across globalBuckets partitions sorted by clustering column c.
	if !def.unique && len(fields) == 1 && isGlobalRangeField(fields[0].path) {
		def.bucketed = true
	}
	return def, nil
}

func isGlobalRangeField(path string) bool {
	switch path {
	case "at", "c_at", "u_at", "del_at", "due", "to", "exp", "price":
		return true
	}
	return false
}

var tidIndexDef = &indexDef{
	name:   "_tid",
	fields: []indexField{{path: "tid", parts: []string{"tid"}}},
}

func bucketOf(idKey []byte) byte {
	h := fnv.New32a()
	_, _ = h.Write(idKey)
	return byte(h.Sum32() % globalBuckets)
}

// indexFieldValues returns the distinct BSON values for one index field in doc.
func indexFieldValues(doc bson.D, parts []string) []any {
	vals := extractIndexValues(doc, parts)
	if len(vals) <= 1 {
		return vals
	}
	seen := make(map[string]struct{}, len(vals))
	out := make([]any, 0, len(vals))
	for _, v := range vals {
		k := string(eqPrefix(v))
		if _, ok := seen[k]; !ok {
			seen[k] = struct{}{}
			out = append(out, v)
		}
	}
	return out
}

func extractIndexValues(v any, parts []string) []any {
	if len(parts) == 0 {
		if a, ok := v.(bson.A); ok {
			if len(a) == 0 {
				return []any{emptyArray{}}
			}
			out := make([]any, 0, len(a))
			for _, elem := range a {
				out = append(out, elem)
			}
			return out
		}
		return []any{v}
	}
	switch x := v.(type) {
	case bson.D:
		f, ok := lookup(x, parts[0])
		if !ok {
			return []any{nil}
		}
		return extractIndexValues(f, parts[1:])
	case bson.A:
		if idx, ok := position(parts[0]); ok {
			if idx < len(x) {
				return extractIndexValues(x[idx], parts[1:])
			}
			return []any{nil}
		}
		if len(x) == 0 {
			return []any{nil}
		}
		var out []any
		for _, elem := range x {
			if d, ok := elem.(bson.D); ok {
				out = append(out, extractIndexValues(d, parts)...)
			}
		}
		if len(out) == 0 {
			return []any{nil}
		}
		return out
	}
	return []any{nil}
}

// buildDocIndexEntries produces all x_<col> and u_<col> entries for doc across all active indexes.
func buildDocIndexEntries(doc bson.D, idKey []byte, defs []*indexDef) ([]indexEntry, []indexEntry) {
	var xEntries, uEntries []indexEntry
	// Always maintain _tid when doc carries a non-empty tid.
	if tidVal, ok := lookup(doc, "tid"); ok && !isNull(tidVal) && tidVal != "" {
		xEntries = append(xEntries, indexEntry{i: tidIndexDef.name, p: eqPrefix(tidVal), c: []byte{}})
	}
	for _, def := range defs {
		if def.partial != nil && !def.partial.match(doc) {
			continue
		}
		fieldVals := make([][]any, len(def.fields))
		total := 1
		for i, f := range def.fields {
			vs := indexFieldValues(doc, f.parts)
			fieldVals[i] = vs
			total *= len(vs)
			if total > 4096 {
				total = 4096
			}
		}
		// Build Cartesian product of field values.
		combos := make([][]any, 0, total)
		var walk func(depth int, cur []any)
		walk = func(depth int, cur []any) {
			if len(combos) >= 4096 {
				return
			}
			if depth == len(fieldVals) {
				cp := make([]any, len(cur))
				copy(cp, cur)
				combos = append(combos, cp)
				return
			}
			for _, v := range fieldVals[depth] {
				walk(depth+1, append(cur, v))
			}
		}
		walk(0, nil)

		seenX := make(map[string]struct{}, len(combos))
		for _, combo := range combos {
			p, c := []byte{}, []byte{}
			if def.bucketed {
				p = []byte{bucketOf(idKey)}
				c = appendField(c, combo[0], def.fields[0].desc)
			} else {
				p = eqPrefix(combo[0])
				for j := 1; j < len(combo); j++ {
					c = appendField(c, combo[j], def.fields[j].desc)
				}
			}
			xk := string(p) + "|" + string(c)
			if _, ok := seenX[xk]; !ok {
				seenX[xk] = struct{}{}
				xEntries = append(xEntries, indexEntry{i: def.name, p: p, c: c})
			}
			if def.unique {
				var uk []byte
				for _, v := range combo {
					uk = append(uk, eqPrefix(v)...)
				}
				uEntries = append(uEntries, indexEntry{i: def.name, uk: uk})
			}
		}
	}
	return xEntries, uEntries
}

// ----- Query Planning -----

type planKind int

const (
	planEmpty planKind = iota
	planByID
	planIndex
	planOrUnion
	planScan
)

type queryPlan struct {
	kind       planKind
	ids        [][]byte      // planByID
	idx        *indexDef     // planIndex
	partitions [][]byte      // planIndex: partition keys p (or bucket IDs for bucketed index)
	cLo        []byte        // planIndex: clustering lower bound (inclusive)
	cHi        []byte        // planIndex: clustering upper bound (exclusive; nil = unbounded)
	reverse    bool          // planIndex: ORDER BY c DESC
	sortExact  bool          // planIndex: true when index scan order already satisfies requested sort
	unordered  bool          // planIndex: true when caller passed no sort spec (any order allowed, supports early LIMIT)
	indexOnly  bool          // planIndex: true when every top-level filter constraint is covered by the index prefix or partial filter
	eqFields   int           // planIndex: number of equality-bound leading index fields
	branches   []*queryPlan  // planOrUnion
}

// collectConstraints gathers field constraints across top-level conjuncts, top-level $or nodes, and whether
// any top-level constraint falls outside simple field ops ($or, $nor, $expr), which disqualifies index-only scans.
func collectConstraints(n node) (map[string][]op, []*orNode, bool) {
	byField := map[string][]op{}
	var ors []*orNode
	hasExtra := false
	for _, c := range conjuncts(n) {
		switch x := c.(type) {
		case *pathNode:
			byField[x.path] = append(byField[x.path], x.ops...)
			for _, o := range x.ops {
				if o.kind == opElemMatch && o.sub != nil {
					for _, sc := range conjuncts(o.sub) {
						if sn, ok := sc.(*pathNode); ok {
							p := x.path + "." + sn.path
							byField[p] = append(byField[p], sn.ops...)
						}
					}
				}
			}
		case orNode:
			cp := x
			ors = append(ors, &cp)
			hasExtra = true
		default:
			hasExtra = true
		}
	}
	return byField, ors, hasExtra
}

func planQuery(n node, sortSpec bson.D, defs []*indexDef) *queryPlan {
	byField, ors, hasExtra := collectConstraints(n)

	// 1. Direct _id lookup or _id $in.
	if ops, ok := byField["_id"]; ok {
		for _, o := range ops {
			if o.kind == opEq {
				return &queryPlan{kind: planByID, ids: [][]byte{appendKey(nil, o.val)}}
			}
			if o.kind == opIn {
				if len(o.list) == 0 {
					return &queryPlan{kind: planEmpty}
				}
				// Verify no regex in _id $in
				allSimple := true
				ids := make([][]byte, 0, len(o.list))
				seen := make(map[string]struct{}, len(o.list))
				for _, v := range o.list {
					if _, isRe := v.(bson.Regex); isRe {
						allSimple = false
						break
					}
					k := appendKey(nil, v)
					if _, dup := seen[string(k)]; !dup {
						seen[string(k)] = struct{}{}
						ids = append(ids, k)
					}
				}
				if allSimple {
					return &queryPlan{kind: planByID, ids: ids}
				}
			}
		}
	}

	// 2. Score all indexes against top-level conjuncts + sortSpec.
	best, _ := pickBestIndex(byField, hasExtra, sortSpec, defs)

	// 3. If no clustering constraint was matched and there is an $or, try $or union combining outer filters.
	if (best == nil || best.idx == nil || best.idx.name == "_tid" || (!best.idx.unique && best.eqFields <= 1 && len(best.cLo) == 0 && len(best.cHi) == 0)) && len(ors) > 0 {
		topConj := conjuncts(n)
		for _, or := range ors {
			baseNodes := make([]node, 0, len(topConj))
			skipped := false
			for _, tc := range topConj {
				if !skipped {
					if on, ok := tc.(orNode); ok && len(on) == len(*or) {
						skipped = true
						continue
					}
				}
				baseNodes = append(baseNodes, tc)
			}
			branches := make([]*queryPlan, 0, len(*or))
			okUnion := true
			for _, branch := range *or {
				comb := make([]node, len(baseNodes)+1)
				copy(comb, baseNodes)
				comb[len(baseNodes)] = branch
				bp := planQuery(andNode(comb), sortSpec, defs)
				selective := bp.kind == planByID || bp.kind == planOrUnion || (bp.kind == planIndex && bp.idx != nil && bp.idx.name != "_tid" && !bp.idx.bucketed && (len(bp.cLo) > 0 || len(bp.cHi) > 0 || (bp.idx.unique && len(bp.idx.fields) == 1)))
				if bp.kind == planEmpty {
					continue
				}
				if !selective {
					okUnion = false
					break
				}
				branches = append(branches, bp)
			}
			if okUnion {
				if len(branches) == 0 {
					return &queryPlan{kind: planEmpty}
				}
				return &queryPlan{kind: planOrUnion, branches: branches}
			}
		}
	}

	if best != nil {
		return best
	}
	return &queryPlan{kind: planScan}
}

func pickBestIndex(byField map[string][]op, hasExtra bool, sortSpec bson.D, defs []*indexDef) (*queryPlan, int) {
	allDefs := make([]*indexDef, 0, len(defs)+1)
	allDefs = append(allDefs, defs...)
	allDefs = append(allDefs, tidIndexDef)

	var best *queryPlan
	bestScore := 0

	for _, def := range allDefs {
		if def.partial != nil && !partialSatisfied(def, byField) {
			continue
		}
		p, score := evalIndexPlan(def, byField, hasExtra, sortSpec)
		if p != nil && score > bestScore {
			best = p
			bestScore = score
		}
	}
	return best, bestScore
}

// partialSatisfied returns true only when byField guarantees def.partial holds.
func partialSatisfied(def *indexDef, byField map[string][]op) bool {
	if def.partial == nil {
		return true
	}
	for _, c := range conjuncts(def.partial) {
		pn, ok := c.(*pathNode)
		if !ok {
			return false
		}
		qOps := byField[pn.path]
		if len(qOps) == 0 {
			return false
		}
		for _, req := range pn.ops {
			if !opImplied(req, qOps) {
				return false
			}
		}
	}
	return true
}

func opImplied(req op, qOps []op) bool {
	for _, qo := range qOps {
		switch req.kind {
		case opEq:
			if qo.kind == opEq && equal(qo.val, req.val) {
				return true
			}
			if qo.kind == opIn && len(qo.list) > 0 {
				allMatch := true
				for _, v := range qo.list {
					if !equal(v, req.val) {
						allMatch = false
						break
					}
				}
				if allMatch {
					return true
				}
			}
		case opGt:
			if qo.kind == opGt && class(qo.val) == class(req.val) && compare(qo.val, req.val) >= 0 {
				return true
			}
			if qo.kind == opGte && class(qo.val) == class(req.val) && compare(qo.val, req.val) > 0 {
				return true
			}
			if qo.kind == opEq && class(qo.val) == class(req.val) && compare(qo.val, req.val) > 0 {
				return true
			}
			if qo.kind == opIn && len(qo.list) > 0 {
				allMatch := true
				for _, v := range qo.list {
					if class(v) != class(req.val) || compare(v, req.val) <= 0 {
						allMatch = false
						break
					}
				}
				if allMatch {
					return true
				}
			}
		case opExists:
			if req.set {
				if qo.kind == opExists && qo.set {
					return true
				}
				if qo.kind == opEq && !isNull(qo.val) {
					return true
				}
				if (qo.kind == opGt || qo.kind == opGte || qo.kind == opLt || qo.kind == opLte) && !isNull(qo.val) {
					return true
				}
				if qo.kind == opIn && len(qo.list) > 0 {
					allNonNull := true
					for _, v := range qo.list {
						if isNull(v) {
							allNonNull = false
							break
						}
					}
					if allNonNull {
						return true
					}
				}
			}
		case opNe:
			if qo.kind == opNe && equal(qo.val, req.val) {
				return true
			}
		}
	}
	return false
}

func evalIndexPlan(def *indexDef, byField map[string][]op, hasExtra bool, sortSpec bson.D) (*queryPlan, int) {
	if def.bucketed {
		// 1-field bucketed index: useful if field 0 has a range, or if sortSpec starts with field 0!
		f0 := def.fields[0]
		ops := byField[f0.path]
		lo, hi, hasRange := rangeBounds(nil, ops, f0.desc)
		sortExact, reverse := matchSortOrder(def.fields, sortSpec)
		if !hasRange && !sortExact {
			return nil, 0
		}
		parts := make([][]byte, globalBuckets)
		for b := byte(0); b < globalBuckets; b++ {
			parts[b] = []byte{b}
		}
		score := 15
		if hasRange {
			score += 20
		}
		if sortExact {
			score += 25
		}
		return &queryPlan{
			kind:       planIndex,
			idx:        def,
			partitions: parts,
			cLo:        lo,
			cHi:        hi,
			reverse:    reverse,
			sortExact:  sortExact,
			unordered:  len(sortSpec) == 0,
		}, score
	}

	// Standard index: field 0 must have opEq or opIn (<= 200 values).
	f0 := def.fields[0]
	ops0 := byField[f0.path]
	var partitions [][]byte
	eqFields := 0
	eqVals := map[string]any{}
	for _, o := range ops0 {
		if o.kind == opEq {
			partitions = [][]byte{eqPrefix(o.val)}
			eqFields = 1
			eqVals[f0.path] = o.val
			break
		}
		if o.kind == opIn {
			if len(o.list) == 0 {
				return &queryPlan{kind: planEmpty}, 10000
			}
			if len(o.list) <= 200 {
				allSimple := true
				parts := make([][]byte, 0, len(o.list))
				seen := make(map[string]struct{}, len(o.list))
				for _, v := range o.list {
					if _, isRe := v.(bson.Regex); isRe {
						allSimple = false
						break
					}
					p := eqPrefix(v)
					if _, dup := seen[string(p)]; !dup {
						seen[string(p)] = struct{}{}
						parts = append(parts, p)
					}
				}
				if allSimple {
					partitions = parts
				}
			}
		}
	}
	if len(partitions) == 0 {
		return nil, 0
	}

	score := 30
	if def.name == "_tid" && !hasExtra && len(byField) == 1 && len(sortSpec) == 0 {
		score += 65 // prefer _tid for pure {tid: X} counts (server-side COUNT(*))
	}
	if len(partitions) == 1 {
		score += 30
	} else {
		score += max(5, 25-len(partitions)/4)
	}
	if def.unique && eqFields == len(def.fields) && len(partitions) == 1 {
		score += 30
	}

	// Walk clustering fields 1..N for equality prefix, then optional range bound.
	var cPrefix []byte
	var cLo, cHi []byte
	hasRange := false
	matchedPrefix := 1

	for i := 1; i < len(def.fields); i++ {
		f := def.fields[i]
		fOps := byField[f.path]
		eqFound := false
		for _, o := range fOps {
			if o.kind == opEq {
				// Numbers in x_<col> include a 1-byte type tag; if there are more fields after a number,
				// use eqPrefix range [p, succ(p)) at the end rather than hardcoding the tag.
				if class(o.val) == 3 {
					p := eqPrefix(o.val)
					if f.desc {
						p = invert(slices.Clone(p), 0)
					}
					cLo = append(slices.Clone(cPrefix), p...)
					cHi = successor(cLo)
					hasRange = true
					break
				}
				cPrefix = appendField(cPrefix, o.val, f.desc)
				eqFields++
				eqVals[f.path] = o.val
				matchedPrefix++
				score += 50
				eqFound = true
				break
			}
		}
		if hasRange {
			break
		}
		if !eqFound {
			lo, hi, rng := rangeBounds(cPrefix, fOps, f.desc)
			if rng {
				cLo, cHi = lo, hi
				hasRange = true
				score += 35
			}
			break
		}
	}
	if !hasRange && len(cPrefix) > 0 {
		cLo = cPrefix
		cHi = successor(cPrefix)
	}

	// Check if remaining index fields (from index eqFields onwards) match sortSpec!
	sortExact := false
	reverse := false
	if len(sortSpec) > 0 && len(partitions) == 1 {
		// Suffix fields of index starting at eqFields (plus any already-fixed equality fields are constant!)
		sortExact, reverse = matchSortWithEq(def.fields, eqFields, sortSpec)
		if sortExact {
			score += 30
		}
	}
	if def.partial != nil {
		score += 10
	}

	// Check if every top-level constraint is covered by the equality prefix or guaranteed identically by def.partial.
	indexOnly := false
	if !hasExtra && len(partitions) == 1 && !hasRange {
		var partialPaths map[string][]op
		if def.partial != nil {
			partialPaths = map[string][]op{}
			for _, pc := range conjuncts(def.partial) {
				if pn, ok := pc.(*pathNode); ok {
					partialPaths[pn.path] = pn.ops
				}
			}
		}
		allCovered := true
		for path, ops := range byField {
			eqVal, hasEq := eqVals[path]
			for _, qo := range ops {
				if hasEq && qo.kind == opEq && equal(qo.val, eqVal) {
					continue
				}
				qoCovered := false
				for _, req := range partialPaths[path] {
					if opImplied(req, []op{qo}) {
						qoCovered = true
						break
					}
				}
				if !qoCovered {
					allCovered = false
					break
				}
			}
			if !allCovered {
				break
			}
		}
		indexOnly = allCovered
	}

	return &queryPlan{
		kind:       planIndex,
		idx:        def,
		partitions: partitions,
		cLo:        cLo,
		cHi:        cHi,
		reverse:    reverse,
		sortExact:  sortExact,
		unordered:  len(sortSpec) == 0,
		indexOnly:  indexOnly,
		eqFields:   eqFields,
	}, score
}

func matchSortOrder(fields []indexField, sortSpec bson.D) (bool, bool) {
	return matchSortWithEq(fields, 0, sortSpec)
}

// matchSortWithEq checks whether sortSpec is satisfied by index fields after skipping equality-bound fields.
func matchSortWithEq(fields []indexField, eqCount int, sortSpec bson.D) (bool, bool) {
	if len(sortSpec) == 0 {
		return false, false
	}
	eqSet := map[string]bool{}
	for i := 0; i < eqCount && i < len(fields); i++ {
		eqSet[fields[i].path] = true
	}
	// Filter sortSpec fields that are not already fixed by equality.
	type sf struct {
		path string
		desc bool
	}
	var need []sf
	for _, e := range sortSpec {
		if eqSet[e.Key] {
			continue
		}
		desc := false
		if iv, f, isInt, ok := number(e.Value); ok {
			if (isInt && iv < 0) || (!isInt && f < 0) {
				desc = true
			}
		}
		need = append(need, sf{path: e.Key, desc: desc})
	}
	if len(need) == 0 {
		return true, false
	}
	rem := fields[eqCount:]
	if len(need) > len(rem) {
		return false, false
	}
	forwardOK := true
	reverseOK := true
	for i, s := range need {
		if rem[i].path != s.path {
			return false, false
		}
		if rem[i].desc != s.desc {
			forwardOK = false
		}
		if rem[i].desc == s.desc {
			reverseOK = false
		}
	}
	if forwardOK {
		return true, false
	}
	if reverseOK {
		return true, true
	}
	return false, false
}

// rangeBounds computes [cLo, cHi) for a clustering field given its prefix and ops.
func rangeBounds(prefix []byte, ops []op, desc bool) (lo, hi []byte, ok bool) {
	if len(ops) == 0 {
		if len(prefix) > 0 {
			return prefix, successor(prefix), true
		}
		return nil, nil, false
	}
	// Start with prefix [prefix, successor(prefix)).
	if len(prefix) > 0 {
		lo = slices.Clone(prefix)
		hi = successor(prefix)
	}

	tightenLo := func(cand []byte) {
		if len(cand) == 0 {
			return
		}
		if len(lo) == 0 || bytes.Compare(cand, lo) > 0 {
			lo = cand
		}
		ok = true
	}
	tightenHi := func(cand []byte) {
		if len(cand) == 0 {
			return
		}
		if len(hi) == 0 || bytes.Compare(cand, hi) < 0 {
			hi = cand
		}
		ok = true
	}

	for _, o := range ops {
		switch o.kind {
		case opGt, opGte, opLt, opLte:
			if isNull(o.val) {
				continue
			}
			c := class(o.val)
			// All matching values belong to class c, so clamp to class c bytes!
			classMin := append(slices.Clone(prefix), byte(c))
			classMax := append(slices.Clone(prefix), byte(c+1))
			if desc {
				classMin = append(slices.Clone(prefix), ^byte(c+1))
				classMax = append(slices.Clone(prefix), ^byte(c-1))
				_ = classMin
			}

			valBytes := eqPrefix(o.val)
			if c != 3 {
				// For non-numbers, eqPrefix == appendKey.
				valBytes = appendKey(nil, o.val)
			}
			if desc {
				// Inverted bytes reverse ordering:
				// value > v  <=> bytes < invert(valBytes)
				// value >= v <=> bytes < successor(invert(valBytes))
				// value < v  <=> bytes >= successor(invert(valBytes)) (inside class)
				// value <= v <=> bytes >= invert(valBytes)
				inv := invert(slices.Clone(valBytes), 0)
				full := append(slices.Clone(prefix), inv...)
				// Class bounds in descending order: all class c bytes start with ^byte(c).
				cStart := append(slices.Clone(prefix), ^byte(c))
				cEnd := successor(cStart)
				tightenLo(cStart)
				tightenHi(cEnd)
				switch o.kind {
				case opGt:
					tightenHi(full)
				case opGte:
					tightenHi(successor(full))
				case opLt:
					tightenLo(successor(full))
				case opLte:
					tightenLo(full)
				}
			} else {
				full := append(slices.Clone(prefix), valBytes...)
				tightenLo(classMin)
				tightenHi(classMax)
				switch o.kind {
				case opGt:
					tightenLo(successor(full))
				case opGte:
					tightenLo(full)
				case opLt:
					tightenHi(full)
				case opLte:
					tightenHi(successor(full))
				}
			}
		case opRegex:
			// Anchored prefix regex without case-insensitivity (e.g. ^abc) can bound strings!
			if r, isRe := o.val.(bson.Regex); isRe && !strings.Contains(r.Options, "i") && !desc {
				if pfx, hasPfx := regexLiteralPrefix(r.Pattern); hasPfx && pfx != "" {
					tp := textPrefix(pfx)
					full := append(slices.Clone(prefix), tp...)
					tightenLo(full)
					tightenHi(successor(full))
				}
			}
		}
	}
	if !ok && len(prefix) > 0 {
		return prefix, successor(prefix), true
	}
	return lo, hi, ok
}

func regexLiteralPrefix(pattern string) (string, bool) {
	if !strings.HasPrefix(pattern, "^") {
		return "", false
	}
	rest := pattern[1:]
	var b strings.Builder
	for i := 0; i < len(rest); i++ {
		ch := rest[i]
		if ch == '\\' && i+1 < len(rest) {
			next := rest[i+1]
			if strings.ContainsRune(`.*+?()[]{}|^$\`, rune(next)) {
				b.WriteByte(next)
				i++
				continue
			}
			break
		}
		if strings.ContainsRune(`.*+?()[]{}|^$`, rune(ch)) {
			break
		}
		b.WriteByte(ch)
	}
	s := b.String()
	// Verify it's safe if followed by alternation '|'
	if strings.Contains(rest[len(s):], "|") {
		return "", false
	}
	return s, len(s) > 0
}

// unused guard to keep regexp/binary/strconv imports clean if needed
var _ = regexp.QuoteMeta
var _ = binary.BigEndian
var _ = strconv.Itoa
