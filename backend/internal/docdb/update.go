package docdb

import (
	"slices"
	"strings"

	"go.mongodb.org/mongo-driver/v2/bson"
)

type preparedUpdate struct {
	pipe    bson.A
	ops     []preparedUpdateOp
	afNodes map[string]node
}

type preparedUpdateOp struct {
	op   string
	spec bson.D
}

func prepareUpdate(update any, arrayFilters []any) (*preparedUpdate, error) {
	if pipe, ok := update.(bson.A); ok {
		return &preparedUpdate{pipe: pipe}, nil
	}
	if rawArr, ok := update.([]bson.M); ok {
		a := make(bson.A, len(rawArr))
		for i, m := range rawArr {
			a[i] = m
		}
		return &preparedUpdate{pipe: a}, nil
	}
	if rawArr, ok := update.([]any); ok {
		return &preparedUpdate{pipe: bson.A(rawArr)}, nil
	}
	u, err := normalDoc(update)
	if err != nil {
		return nil, err
	}
	afNodes := map[string]node{}
	for _, af := range arrayFilters {
		afd, err := normalDoc(af)
		if err != nil {
			return nil, err
		}
		if len(afd) == 0 {
			continue
		}
		ident, _, _ := strings.Cut(afd[0].Key, ".")
		subDoc := make(bson.D, 0, len(afd))
		for _, e := range afd {
			if rest, ok := strings.CutPrefix(e.Key, ident+"."); ok {
				subDoc = append(subDoc, bson.E{Key: rest, Value: e.Value})
			} else if e.Key == ident {
				subDoc = append(subDoc, bson.E{Key: "", Value: e.Value})
			}
		}
		n, err := compileDoc(subDoc)
		if err != nil {
			return nil, err
		}
		afNodes[ident] = n
	}
	ops := make([]preparedUpdateOp, 0, len(u))
	for _, opEntry := range u {
		if !strings.HasPrefix(opEntry.Key, "$") {
			return nil, errorf("update operator must start with $: %s", opEntry.Key)
		}
		spec, err := normalDoc(opEntry.Value)
		if err != nil {
			return nil, err
		}
		ops = append(ops, preparedUpdateOp{op: opEntry.Key, spec: spec})
	}
	return &preparedUpdate{ops: ops, afNodes: afNodes}, nil
}

// applyUpdate applies a MongoDB update document (or update pipeline) to doc (nil when inserting via upsert).
// filter is used to resolve positional '$' array element matches; arrayFilters resolves '$[elem]'.
func applyUpdate(doc bson.D, update any, filter bson.D, arrayFilters []any, isInsert bool) (bson.D, error) {
	prep, err := prepareUpdate(update, arrayFilters)
	if err != nil {
		return nil, err
	}
	return applyPreparedUpdate(doc, prep, filter, isInsert)
}

func applyPreparedUpdate(doc bson.D, prep *preparedUpdate, filter bson.D, isInsert bool) (bson.D, error) {
	if prep.pipe != nil {
		return applyUpdatePipeline(doc, prep.pipe)
	}
	out := bson.D{}
	if doc != nil {
		out = cloneDoc(doc)
	}
	afNodes := prep.afNodes
	for _, opEntry := range prep.ops {
		spec := opEntry.spec
		switch opEntry.op {
		case "$set":
			for _, f := range spec {
				if err := setFieldPath(&out, f.Key, f.Value, filter, afNodes); err != nil {
					return nil, err
				}
			}
		case "$setOnInsert":
			if !isInsert {
				continue
			}
			for _, f := range spec {
				if err := setFieldPath(&out, f.Key, f.Value, filter, afNodes); err != nil {
					return nil, err
				}
			}
		case "$unset":
			for _, f := range spec {
				out = unsetFieldPath(out, f.Key)
			}
		case "$inc":
			for _, f := range spec {
				incVal(&out, strings.Split(f.Key, "."), f.Value, filter, afNodes, nil)
			}
		case "$min", "$max":
			isMin := opEntry.op == "$min"
			for _, f := range spec {
				minMaxVal(&out, strings.Split(f.Key, "."), f.Value, isMin)
			}
		case "$push":
			for _, f := range spec {
				if err := pushVal(&out, strings.Split(f.Key, "."), f.Value); err != nil {
					return nil, err
				}
			}
		case "$addToSet":
			for _, f := range spec {
				if err := addToSetVal(&out, strings.Split(f.Key, "."), f.Value); err != nil {
					return nil, err
				}
			}
		case "$pull":
			for _, f := range spec {
				if err := pullVal(&out, strings.Split(f.Key, "."), f.Value); err != nil {
					return nil, err
				}
			}
		default:
			return nil, errorf("unknown update operator %s", opEntry.op)
		}
	}
	return out, nil
}

func applyUpdatePipeline(doc bson.D, pipe bson.A) (bson.D, error) {
	stages := make([]bson.D, len(pipe))
	for i, s := range pipe {
		sd, err := normalDoc(s)
		if err != nil {
			return nil, err
		}
		stages[i] = sd
	}
	base := bson.D{}
	if doc != nil {
		base = cloneDoc(doc)
	}
	res, err := runPipeline([]bson.D{base}, stages)
	if err != nil {
		return nil, err
	}
	if len(res) == 0 {
		return base, nil
	}
	return res[0], nil
}

// setPathDoc sets a plain dotted path (no $ positional operators) on d.
func setPathDoc(d *bson.D, parts []string, val any) {
	if len(parts) == 0 {
		return
	}
	if len(parts) == 1 {
		setTopField(d, parts[0], val)
		return
	}
	sub, ok := lookup(*d, parts[0])
	subDoc, isDoc := sub.(bson.D)
	if !ok || !isDoc {
		subDoc = bson.D{}
	}
	setPathDoc(&subDoc, parts[1:], val)
	setTopField(d, parts[0], subDoc)
}

func setFieldPath(d *bson.D, path string, val any, filter bson.D, afNodes map[string]node) error {
	parts := strings.Split(path, ".")
	return setFieldParts(d, parts, val, filter, afNodes, nil)
}

func setFieldParts(d *bson.D, parts []string, val any, filter bson.D, afNodes map[string]node, prefix []string) error {
	if len(parts) == 1 {
		setTopField(d, parts[0], val)
		return nil
	}
	head := parts[0]
	curPath := append(slices.Clone(prefix), head)
	// Handle positional "$" or "$[ident]" on an array at prefix.
	if head == "$" {
		// Wait: "$" sits AFTER the array name in parts (e.g. "stk.$.at" -> head at index 1 is "$")
		return nil
	}
	// Check if parts[1] is "$" or "$[ident]"
	if len(parts) >= 2 && (parts[1] == "$" || (strings.HasPrefix(parts[1], "$[") && strings.HasSuffix(parts[1], "]"))) {
		arrRaw, ok := lookup(*d, head)
		if !ok {
			return nil
		}
		arr, ok := arrRaw.(bson.A)
		if !ok {
			return nil
		}
		arrPath := strings.Join(curPath, ".")
		if parts[1] == "$" {
			idx := findPositionalIndex(arr, arrPath, filter)
			if idx < 0 || idx >= len(arr) {
				return nil
			}
			if len(parts) == 2 {
				arr[idx] = val
			} else if elemDoc, ok := arr[idx].(bson.D); ok {
				if err := setFieldParts(&elemDoc, parts[2:], val, filter, afNodes, curPath); err != nil {
					return err
				}
				arr[idx] = elemDoc
			}
		} else {
			ident := parts[1][2 : len(parts[1])-1]
			afNode := afNodes[ident]
			for idx := range arr {
				if elemDoc, ok := arr[idx].(bson.D); ok {
					if afNode == nil || afNode.match(elemDoc) {
						if len(parts) == 2 {
							arr[idx] = val
						} else {
							if err := setFieldParts(&elemDoc, parts[2:], val, filter, afNodes, curPath); err != nil {
								return err
							}
							arr[idx] = elemDoc
						}
					}
				}
			}
		}
		setTopField(d, head, arr)
		return nil
	}
	sub, ok := lookup(*d, head)
	subDoc, isDoc := sub.(bson.D)
	if !ok || !isDoc {
		subDoc = bson.D{}
	}
	if err := setFieldParts(&subDoc, parts[1:], val, filter, afNodes, curPath); err != nil {
		return err
	}
	setTopField(d, head, subDoc)
	return nil
}

// findPositionalIndex finds the first index in arr matching conditions on arrPath in filter
// (either arrPath: {$elemMatch: ...} or dotted arrPath.field: val conditions).
func findPositionalIndex(arr bson.A, arrPath string, filter bson.D) int {
	subConds := bson.D{}
	for _, e := range filter {
		if e.Key == arrPath {
			if emDoc, ok := e.Value.(bson.D); ok {
				if em, ok := lookup(emDoc, "$elemMatch"); ok {
					if sub, ok := em.(bson.D); ok {
						subConds = append(subConds, sub...)
					}
				}
			}
		} else if rest, ok := strings.CutPrefix(e.Key, arrPath+"."); ok {
			subConds = append(subConds, bson.E{Key: rest, Value: e.Value})
		}
	}
	if len(subConds) == 0 {
		if len(arr) > 0 {
			return 0
		}
		return -1
	}
	n, err := compileDoc(subConds)
	if err != nil {
		return -1
	}
	for i, elem := range arr {
		if ed, ok := elem.(bson.D); ok && n.match(ed) {
			return i
		}
	}
	return -1
}

func unsetFieldPath(d bson.D, path string) bson.D {
	return removePath(d, strings.Split(path, "."))
}

func incVal(d *bson.D, parts []string, delta any, filter bson.D, afNodes map[string]node, prefix []string) {
	if len(parts) >= 2 && (parts[1] == "$" || (strings.HasPrefix(parts[1], "$[") && strings.HasSuffix(parts[1], "]"))) {
		arrRaw, ok := lookup(*d, parts[0])
		if !ok {
			return
		}
		arr, ok := arrRaw.(bson.A)
		if !ok {
			return
		}
		curPath := append(slices.Clone(prefix), parts[0])
		arrPath := strings.Join(curPath, ".")
		if parts[1] == "$" {
			idx := findPositionalIndex(arr, arrPath, filter)
			if idx < 0 || idx >= len(arr) {
				return
			}
			if len(parts) > 2 {
				if elemDoc, ok := arr[idx].(bson.D); ok {
					incVal(&elemDoc, parts[2:], delta, filter, afNodes, curPath)
					arr[idx] = elemDoc
				}
			}
		} else {
			ident := parts[1][2 : len(parts[1])-1]
			afNode := afNodes[ident]
			for idx := range arr {
				if elemDoc, ok := arr[idx].(bson.D); ok && (afNode == nil || afNode.match(elemDoc)) && len(parts) > 2 {
					incVal(&elemDoc, parts[2:], delta, filter, afNodes, curPath)
					arr[idx] = elemDoc
				}
			}
		}
		setTopField(d, parts[0], arr)
		return
	}
	if len(parts) > 1 {
		curPath := append(slices.Clone(prefix), parts[0])
		sub, ok := lookup(*d, parts[0])
		subDoc, isDoc := sub.(bson.D)
		if !ok || !isDoc {
			subDoc = bson.D{}
		}
		incVal(&subDoc, parts[1:], delta, filter, afNodes, curPath)
		setTopField(d, parts[0], subDoc)
		return
	}
	cur, ok := lookup(*d, parts[0])
	if !ok || isNull(cur) {
		setTopField(d, parts[0], delta)
		return
	}
	ci, cf, cInt, cok := number(cur)
	di, df, dInt, dok := number(delta)
	if !cok || !dok {
		return
	}
	if cInt && dInt {
		if _, is32 := cur.(int32); is32 {
			if _, d32 := delta.(int32); d32 {
				setTopField(d, parts[0], int32(ci+di))
				return
			}
		}
		setTopField(d, parts[0], ci+di)
		return
	}
	if cInt {
		cf = float64(ci)
	}
	if dInt {
		df = float64(di)
	}
	setTopField(d, parts[0], cf+df)
}

func minMaxVal(d *bson.D, parts []string, val any, isMin bool) {
	if len(parts) > 1 {
		sub, ok := lookup(*d, parts[0])
		subDoc, isDoc := sub.(bson.D)
		if !ok || !isDoc {
			subDoc = bson.D{}
		}
		minMaxVal(&subDoc, parts[1:], val, isMin)
		setTopField(d, parts[0], subDoc)
		return
	}
	cur, ok := lookup(*d, parts[0])
	if !ok {
		setTopField(d, parts[0], val)
		return
	}
	c := compare(val, cur)
	if (isMin && c < 0) || (!isMin && c > 0) {
		setTopField(d, parts[0], val)
	}
}

func pushVal(d *bson.D, parts []string, spec any) error {
	if len(parts) > 1 {
		sub, ok := lookup(*d, parts[0])
		subDoc, isDoc := sub.(bson.D)
		if !ok || !isDoc {
			subDoc = bson.D{}
		}
		if err := pushVal(&subDoc, parts[1:], spec); err != nil {
			return err
		}
		setTopField(d, parts[0], subDoc)
		return nil
	}
	cur, _ := lookup(*d, parts[0])
	arr, _ := cur.(bson.A)
	if sd, ok := spec.(bson.D); ok && isOps(sd) {
		each, hasEach := lookup(sd, "$each")
		if hasEach {
			if items, ok := each.(bson.A); ok {
				arr = append(arr, items...)
			}
		}
		if sortSpec, hasSort := lookup(sd, "$sort"); hasSort {
			if sortDoc, ok := sortSpec.(bson.D); ok {
				// Sort elements (either documents or scalars)
				docElems := make([]bson.D, 0, len(arr))
				allDocs := true
				for _, e := range arr {
					if ed, ok := e.(bson.D); ok {
						docElems = append(docElems, ed)
					} else {
						allDocs = false
						break
					}
				}
				if allDocs {
					sortDocs(docElems, sortDoc)
					for i, ed := range docElems {
						arr[i] = ed
					}
				}
			} else if _, f, isInt, ok := number(sortSpec); ok {
				if isInt {
					iv, _, _, _ := number(sortSpec)
					f = float64(iv)
				}
				desc := f < 0
				slices.SortStableFunc(arr, func(a, b any) int {
					c := compare(a, b)
					if desc {
						return -c
					}
					return c
				})
			}
		}
		setTopField(d, parts[0], arr)
		return nil
	}
	arr = append(arr, spec)
	setTopField(d, parts[0], arr)
	return nil
}

func addToSetVal(d *bson.D, parts []string, spec any) error {
	if len(parts) > 1 {
		sub, ok := lookup(*d, parts[0])
		subDoc, isDoc := sub.(bson.D)
		if !ok || !isDoc {
			subDoc = bson.D{}
		}
		if err := addToSetVal(&subDoc, parts[1:], spec); err != nil {
			return err
		}
		setTopField(d, parts[0], subDoc)
		return nil
	}
	cur, _ := lookup(*d, parts[0])
	arr, _ := cur.(bson.A)
	items := bson.A{spec}
	if sd, ok := spec.(bson.D); ok && isOps(sd) {
		if each, ok := lookup(sd, "$each"); ok {
			if list, ok := each.(bson.A); ok {
				items = list
			}
		}
	}
	for _, item := range items {
		seen := false
		for _, ex := range arr {
			if equal(ex, item) {
				seen = true
				break
			}
		}
		if !seen {
			arr = append(arr, item)
		}
	}
	setTopField(d, parts[0], arr)
	return nil
}

func pullVal(d *bson.D, parts []string, cond any) error {
	if len(parts) > 1 {
		sub, ok := lookup(*d, parts[0])
		subDoc, isDoc := sub.(bson.D)
		if !ok || !isDoc {
			return nil
		}
		if err := pullVal(&subDoc, parts[1:], cond); err != nil {
			return err
		}
		setTopField(d, parts[0], subDoc)
		return nil
	}
	cur, ok := lookup(*d, parts[0])
	if !ok {
		return nil
	}
	arr, ok := cur.(bson.A)
	if !ok {
		return nil
	}
	next := make(bson.A, 0, len(arr))
	if cd, isDoc := cond.(bson.D); isDoc && !isOps(cd) {
		n, err := compileDoc(cd)
		if err != nil {
			return err
		}
		for _, elem := range arr {
			if ed, ok := elem.(bson.D); ok && n.match(ed) {
				continue
			}
			next = append(next, elem)
		}
	} else {
		ops, err := compileOps(cond)
		if err != nil {
			return err
		}
		for _, elem := range arr {
			if holds([]any{elem}, ops) {
				continue
			}
			next = append(next, elem)
		}
	}
	setTopField(d, parts[0], next)
	return nil
}
