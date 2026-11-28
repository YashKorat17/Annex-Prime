package docdb

import (
	"context"
	"fmt"
	"regexp"
	"strings"
	"sync"

	"github.com/gocql/gocql"
	"go.mongodb.org/mongo-driver/v2/bson"
)

var validIdent = regexp.MustCompile(`^[A-Za-z0-9_]{1,44}$`)

type colTables struct {
	dTable string // <ks>.d_<col>
	xTable string // <ks>.x_<col>
	uTable string // <ks>.u_<col>
}

// schemaManager ensures ScyllaDB keyspaces, system tables (z_tx, z_meta), and per-collection tables
// (d_<col>, x_<col>, u_<col>) exist, and caches active index definitions.
type schemaManager struct {
	session *gocql.Session
	rf      int

	mu          sync.RWMutex
	keyspaces   map[string]bool
	collections map[string]colTables   // "ks.col" -> table names
	indexes     map[string][]*indexDef // "ks.col" -> compiled indexes
}

func newSchemaManager(session *gocql.Session, rf int) *schemaManager {
	if rf < 1 {
		rf = 1
	}
	return &schemaManager{
		session:     session,
		rf:          rf,
		keyspaces:   map[string]bool{},
		collections: map[string]colTables{},
		indexes:     map[string][]*indexDef{},
	}
}

func (s *schemaManager) checkIdent(name string) error {
	if !validIdent.MatchString(name) {
		return errorf("invalid identifier %q", name)
	}
	return nil
}

func (s *schemaManager) ensureKeyspace(ctx context.Context, ks string) error {
	if err := s.checkIdent(ks); err != nil {
		return err
	}
	s.mu.RLock()
	ok := s.keyspaces[ks]
	s.mu.RUnlock()
	if ok {
		return nil
	}

	s.mu.Lock()
	defer s.mu.Unlock()
	if s.keyspaces[ks] {
		return nil
	}

	cql := fmt.Sprintf(
		`CREATE KEYSPACE IF NOT EXISTS %s WITH replication = {'class': 'NetworkTopologyStrategy', 'replication_factor': %d}`,
		ks, s.rf,
	)
	if err := s.session.Query(cql).WithContext(ctx).Exec(); err != nil {
		return fmt.Errorf("create keyspace %s: %w", ks, err)
	}
	if err := s.session.Query(fmt.Sprintf(
		`CREATE TABLE IF NOT EXISTS %s.z_tx (id text PRIMARY KEY, state text, ops blob, exp timestamp)`,
		ks,
	)).WithContext(ctx).Exec(); err != nil {
		return fmt.Errorf("create %s.z_tx: %w", ks, err)
	}
	if err := s.session.Query(fmt.Sprintf(
		`CREATE TABLE IF NOT EXISTS %s.z_meta (k text PRIMARY KEY, v blob)`,
		ks,
	)).WithContext(ctx).Exec(); err != nil {
		return fmt.Errorf("create %s.z_meta: %w", ks, err)
	}
	s.keyspaces[ks] = true
	return nil
}

func (s *schemaManager) ensureCollection(ctx context.Context, ks, col string) (colTables, error) {
	if err := s.checkIdent(col); err != nil {
		return colTables{}, err
	}
	full := ks + "." + col
	s.mu.RLock()
	tbls, ok := s.collections[full]
	s.mu.RUnlock()
	if ok {
		return tbls, nil
	}

	if err := s.ensureKeyspace(ctx, ks); err != nil {
		return colTables{}, err
	}

	s.mu.Lock()
	defer s.mu.Unlock()
	if tbls, ok = s.collections[full]; ok {
		return tbls, nil
	}

	tbls = colTables{
		dTable: ks + ".d_" + col,
		xTable: ks + ".x_" + col,
		uTable: ks + ".u_" + col,
	}
	ddls := []string{
		fmt.Sprintf(`CREATE TABLE IF NOT EXISTS %s (k blob PRIMARY KEY, doc blob, v bigint, lk text)`, tbls.dTable),
		fmt.Sprintf(`CREATE TABLE IF NOT EXISTS %s (i text, p blob, c blob, id blob, PRIMARY KEY ((i, p), c, id))`, tbls.xTable),
		fmt.Sprintf(`CREATE TABLE IF NOT EXISTS %s (i text, k blob, id blob, PRIMARY KEY ((i, k)))`, tbls.uTable),
	}
	for _, ddl := range ddls {
		if err := s.session.Query(ddl).WithContext(ctx).Exec(); err != nil {
			return colTables{}, fmt.Errorf("create table for %s: %w", full, err)
		}
	}
	// Register collection in z_meta and load any persisted index definitions.
	_ = s.session.Query(fmt.Sprintf(`INSERT INTO %s.z_meta (k, v) VALUES (?, ?)`, ks), "col:"+col, []byte{1}).WithContext(ctx).Exec()

	var rawIdx []byte
	if err := s.session.Query(fmt.Sprintf(`SELECT v FROM %s.z_meta WHERE k = ?`, ks), "idx:"+col).WithContext(ctx).Scan(&rawIdx); err == nil && len(rawIdx) > 0 {
		s.indexes[full] = decodeStoredIndexes(rawIdx)
	}
	s.collections[full] = tbls
	return tbls, nil
}

func (s *schemaManager) getIndexes(ctx context.Context, ks, col string) []*indexDef {
	_, _ = s.ensureCollection(ctx, ks, col)
	full := ks + "." + col
	s.mu.RLock()
	defs := s.indexes[full]
	s.mu.RUnlock()
	return defs
}

type storedIndexSpec struct {
	Name        string `bson:"name"`
	Keys        bson.D `bson:"keys"`
	Unique      bool   `bson:"unique,omitempty"`
	Partial     bson.D `bson:"partial,omitempty"`
	ExpireAfter int32  `bson:"ttl,omitempty"`
}

func encodeStoredIndexes(defs []*indexDef) []byte {
	list := make([]storedIndexSpec, 0, len(defs))
	for _, d := range defs {
		list = append(list, storedIndexSpec{
			Name:        d.name,
			Keys:        d.keysDoc,
			Unique:      d.unique,
			Partial:     d.partialDoc,
			ExpireAfter: d.expireAfter,
		})
	}
	raw, _ := bson.Marshal(bson.D{{Key: "list", Value: list}})
	return raw
}

func decodeStoredIndexes(raw []byte) []*indexDef {
	var wrap struct {
		List []storedIndexSpec `bson:"list"`
	}
	if bson.Unmarshal(raw, &wrap) != nil {
		return nil
	}
	out := make([]*indexDef, 0, len(wrap.List))
	for _, sp := range wrap.List {
		fields := make([]indexField, len(sp.Keys))
		for i, e := range sp.Keys {
			desc := false
			if iv, f, isInt, ok := number(e.Value); ok {
				if (isInt && iv < 0) || (!isInt && f < 0) {
					desc = true
				}
			}
			fields[i] = indexField{path: e.Key, parts: strings.Split(e.Key, "."), desc: desc}
		}
		def := &indexDef{
			name:        sp.Name,
			keysDoc:     sp.Keys,
			fields:      fields,
			unique:      sp.Unique,
			partialDoc:  sp.Partial,
			expireAfter: sp.ExpireAfter,
		}
		if len(sp.Partial) > 0 {
			def.partial, _ = compileDoc(sp.Partial)
		}
		if sp.ExpireAfter > 0 && len(fields) > 0 {
			def.expireField = fields[0].path
		}
		if !def.unique && len(fields) == 1 && isGlobalRangeField(fields[0].path) {
			def.bucketed = true
		}
		out = append(out, def)
	}
	return out
}

func (s *schemaManager) saveIndexes(ctx context.Context, ks, col string, defs []*indexDef) error {
	full := ks + "." + col
	s.mu.Lock()
	s.indexes[full] = defs
	s.mu.Unlock()
	raw := encodeStoredIndexes(defs)
	return s.session.Query(fmt.Sprintf(`INSERT INTO %s.z_meta (k, v) VALUES (?, ?)`, ks), "idx:"+col, raw).WithContext(ctx).Exec()
}

func (s *schemaManager) listCollections(ctx context.Context, ks string) ([]string, error) {
	if err := s.ensureKeyspace(ctx, ks); err != nil {
		return nil, err
	}
	iter := s.session.Query(fmt.Sprintf(`SELECT k FROM %s.z_meta`, ks)).WithContext(ctx).Iter()
	var k string
	var names []string
	for iter.Scan(&k) {
		if name, ok := strings.CutPrefix(k, "col:"); ok {
			names = append(names, name)
		}
	}
	if err := iter.Close(); err != nil {
		return nil, err
	}
	return names, nil
}

func (s *schemaManager) dropCollection(ctx context.Context, ks, col string) error {
	if err := s.ensureKeyspace(ctx, ks); err != nil {
		return err
	}
	if err := s.checkIdent(col); err != nil {
		return err
	}
	full := ks + "." + col
	s.mu.Lock()
	delete(s.collections, full)
	delete(s.indexes, full)
	s.mu.Unlock()
	for _, prefix := range []string{"d_", "x_", "u_"} {
		if err := s.session.Query(fmt.Sprintf(`DROP TABLE IF EXISTS %s.%s%s`, ks, prefix, col)).WithContext(ctx).Exec(); err != nil {
			return err
		}
	}
	_ = s.session.Query(fmt.Sprintf(`DELETE FROM %s.z_meta WHERE k IN (?, ?)`, ks), "col:"+col, "idx:"+col).WithContext(ctx).Exec()
	return nil
}
