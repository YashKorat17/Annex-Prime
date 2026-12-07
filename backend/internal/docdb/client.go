package docdb

import (
	"bytes"
	"container/heap"
	"context"
	"errors"
	"fmt"
	"math/rand/v2"
	"reflect"
	"runtime"
	"slices"
	"sync"
	"time"

	"annexprime/backend/internal/docdb/options"
	"github.com/gocql/gocql"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"golang.org/x/sync/errgroup"
)

// Client is a ScyllaDB-backed document store for AnnexOne.
type Client struct {
	session   *gocql.Session
	schema    *schemaManager
	defaultKS string
}

// Config configures a ScyllaDB docdb Client.
type Config struct {
	Hosts             []string
	Port              int
	Username          string
	Password          string
	DefaultKeyspace   string
	ReplicationFactor int
	Keyspaces         []string
}

// Connect dials ScyllaDB, ensures keyspaces exist, and recovers any interrupted transactions.
func Connect(ctx context.Context, cfg Config) (*Client, error) {
	if len(cfg.Hosts) == 0 {
		cfg.Hosts = []string{"127.0.0.1"}
	}
	cluster := gocql.NewCluster(cfg.Hosts...)
	if cfg.Port > 0 {
		cluster.Port = cfg.Port
	}
	if cfg.Username != "" {
		cluster.Authenticator = gocql.PasswordAuthenticator{
			Username: cfg.Username,
			Password: cfg.Password,
		}
	}
	cluster.Consistency = gocql.LocalQuorum
	cluster.SerialConsistency = gocql.LocalSerial
	cluster.Timeout = 10 * time.Second
	cluster.ConnectTimeout = 8 * time.Second
	cluster.NumConns = max(24, min(runtime.NumCPU()*4, 48))
	cluster.MaxPreparedStmts = 8192
	cluster.MaxRoutingKeyInfo = 8192
	cluster.PageSize = 1024
	cluster.SocketKeepalive = 15 * time.Second
	cluster.WriteCoalesceWaitTime = 100 * time.Microsecond
	cluster.PoolConfig.HostSelectionPolicy = gocql.TokenAwareHostPolicy(gocql.RoundRobinHostPolicy())
	cluster.RetryPolicy = &gocql.SimpleRetryPolicy{NumRetries: 2}

	sess, err := cluster.CreateSession()
	if err != nil {
		return nil, fmt.Errorf("connect scylladb: %w", err)
	}
	rf := cfg.ReplicationFactor
	if rf < 1 {
		rf = 1
	}
	c := &Client{
		session:   sess,
		schema:    newSchemaManager(sess, rf),
		defaultKS: cfg.DefaultKeyspace,
	}
	for _, ks := range cfg.Keyspaces {
		if ks == "" {
			continue
		}
		if err := c.schema.ensureKeyspace(ctx, ks); err != nil {
			sess.Close()
			return nil, err
		}
		c.recoverPendingTxs(ctx, ks)
	}
	return c, nil
}

func (c *Client) Ping(ctx context.Context) error {
	return c.session.Query(`SELECT now() FROM system.local`).WithContext(ctx).Exec()
}

func (c *Client) Disconnect(context.Context) error {
	c.session.Close()
	return nil
}

func (c *Client) Database(name string) *Database {
	return &Database{client: c, name: name}
}

func (c *Client) StartSession() (*Session, error) {
	return &Session{client: c}, nil
}

// Database represents one ScyllaDB keyspace.
type Database struct {
	client *Client
	name   string
}

func (d *Database) Name() string { return d.name }

func (d *Database) Collection(name string) *Collection {
	return &Collection{client: d.client, ks: d.name, name: name}
}

func (d *Database) ListCollectionNames(ctx context.Context, _ any) ([]string, error) {
	return d.client.schema.listCollections(ctx, d.name)
}

// Collection represents a collection inside a ScyllaDB keyspace.
type Collection struct {
	client *Client
	ks     string
	name   string
}

func (c *Collection) Name() string     { return c.name }
func (c *Collection) Database() *Database { return &Database{client: c.client, name: c.ks} }
func (c *Collection) Indexes() *IndexView { return &IndexView{col: c} }

func (c *Collection) Drop(ctx context.Context) error {
	return c.client.schema.dropCollection(ctx, c.ks, c.name)
}

// IndexView manages indexes on a collection and backfills existing rows when new indexes are added.
type IndexView struct {
	col *Collection
}

func (iv *IndexView) CreateOne(ctx context.Context, model IndexModel) (string, error) {
	names, err := iv.CreateMany(ctx, []IndexModel{model})
	if err != nil {
		return "", err
	}
	if len(names) == 0 {
		return "", nil
	}
	return names[0], nil
}

func (iv *IndexView) CreateMany(ctx context.Context, models []IndexModel) ([]string, error) {
	tbls, existing, _, err := iv.col.client.schema.colInfo(ctx, iv.col.ks, iv.col.name)
	if err != nil {
		return nil, err
	}
	byName := map[string]*indexDef{}
	for _, d := range existing {
		byName[d.name] = d
	}
	var added []*indexDef
	var names []string
	nextDefs := slices.Clone(existing)
	for _, m := range models {
		def, err := compileIndexModel(m)
		if err != nil {
			return nil, err
		}
		names = append(names, def.name)
		if _, ok := byName[def.name]; ok {
			continue
		}
		byName[def.name] = def
		added = append(added, def)
		nextDefs = append(nextDefs, def)
	}
	if len(added) == 0 {
		return names, nil
	}
	// Backfill existing documents into x_<col> and u_<col> concurrently for newly added indexes!
	type backfillRow struct {
		k, raw []byte
	}
	rowsCh := make(chan backfillRow, 512)
	g, gctx := errgroup.WithContext(ctx)
	for range 24 {
		g.Go(func() error {
			type pendingX struct {
				idKey []byte
				e     indexEntry
			}
			var batchBuf []pendingX
			flush := func() error {
				if len(batchBuf) == 0 {
					return nil
				}
				if len(batchBuf) == 1 {
					p := batchBuf[0]
					err := iv.col.client.session.Query(tbls.qWriteX, p.e.i, nonNilBytes(p.e.p), nonNilBytes(p.e.c), p.idKey).WithContext(gctx).Exec()
					batchBuf = batchBuf[:0]
					return err
				}
				b := iv.col.client.session.Batch(gocql.UnloggedBatch).WithContext(gctx)
				for _, p := range batchBuf {
					b.Query(tbls.qWriteX, p.e.i, nonNilBytes(p.e.p), nonNilBytes(p.e.c), p.idKey)
				}
				batchBuf = batchBuf[:0]
				return iv.col.client.session.ExecuteBatch(b)
			}
			for r := range rowsCh {
				var doc bson.D
				if bson.Unmarshal(r.raw, &doc) != nil {
					continue
				}
				xEntries, uEntries := buildDocIndexEntries(doc, r.k, added)
				ttl := docTTLSeconds(doc, nextDefs)
				if len(uEntries) > 0 {
					if _, err := iv.col.client.claimUniqueKeys(gctx, tbls, r.k, nil, uEntries, ttl); err != nil {
						return err
					}
				}
				if len(xEntries) == 0 {
					continue
				}
				if ttl > 0 || len(xEntries) > 8 {
					if err := flush(); err != nil {
						return err
					}
					if err := iv.col.client.writeIndexEntries(gctx, tbls, r.k, nil, xEntries, ttl); err != nil {
						return err
					}
					continue
				}
				for _, xe := range xEntries {
					batchBuf = append(batchBuf, pendingX{idKey: r.k, e: xe})
					if len(batchBuf) >= 24 {
						if err := flush(); err != nil {
							return err
						}
					}
				}
			}
			return flush()
		})
	}
	iter := iv.col.client.session.Query(fmt.Sprintf(`SELECT k, doc FROM %s`, tbls.dTable)).WithContext(ctx).PageSize(1000).Iter()
	var k, raw []byte
scanLoop:
	for iter.Scan(&k, &raw) {
		if len(raw) == 0 {
			continue
		}
		select {
		case <-gctx.Done():
			break scanLoop
		case rowsCh <- backfillRow{k: slices.Clone(k), raw: slices.Clone(raw)}:
		}
	}
	close(rowsCh)
	if err := g.Wait(); err != nil {
		_ = iter.Close()
		return nil, err
	}
	if err := iter.Close(); err != nil {
		return nil, err
	}
	if err := iv.col.client.schema.saveIndexes(ctx, iv.col.ks, iv.col.name, nextDefs); err != nil {
		return nil, err
	}
	return names, nil
}

func (iv *IndexView) DropOne(ctx context.Context, name string) error {
	tbls, existing, _, err := iv.col.client.schema.colInfo(ctx, iv.col.ks, iv.col.name)
	if err != nil {
		return err
	}
	var target *indexDef
	var kept []*indexDef
	for _, d := range existing {
		if d.name == name {
			target = d
		} else {
			kept = append(kept, d)
		}
	}
	if target == nil {
		return nil
	}
	// Save updated index list first so new writes stop writing this index.
	if err := iv.col.client.schema.saveIndexes(ctx, iv.col.ks, iv.col.name, kept); err != nil {
		return err
	}
	// Clean up old entries for target index.
	iter := iv.col.client.session.Query(fmt.Sprintf(`SELECT k, doc FROM %s`, tbls.dTable)).WithContext(ctx).PageSize(500).Iter()
	var k, raw []byte
	for iter.Scan(&k, &raw) {
		if len(raw) == 0 {
			continue
		}
		var doc bson.D
		if bson.Unmarshal(raw, &doc) != nil {
			continue
		}
		xs, us := buildDocIndexEntries(doc, k, []*indexDef{target})
		iv.col.client.deleteIndexEntries(ctx, tbls, k, xs)
		iv.col.client.releaseUniqueKeys(ctx, tbls, k, us)
	}
	_ = iter.Close()
	return nil
}

// ----- Document reading & query execution -----

type storedRow struct {
	idKey []byte
	raw   []byte
	doc   bson.D
	ver   int64
}

func (c *Collection) readByID(ctx context.Context, idKey []byte, tbls colTables, defs []*indexDef, hasTTL, needRaw bool) (*storedRow, error) {
	tx := txFromContext(ctx)
	if tx != nil {
		if op, ok := tx.getOverlay(c.ks, c.name, idKey); ok {
			if op.IsDelete || len(op.NewRaw) == 0 {
				return nil, nil
			}
			var doc bson.D
			if err := bson.Unmarshal(op.NewRaw, &doc); err != nil {
				return nil, err
			}
			return &storedRow{idKey: idKey, raw: op.NewRaw, doc: doc, ver: op.ExpectVer}, nil
		}
		if tr, ok := tx.getRead(c.ks, c.name, idKey); ok {
			if tr == nil || len(tr.raw) == 0 {
				return nil, nil
			}
			var doc bson.D
			if err := bson.Unmarshal(tr.raw, &doc); err != nil {
				return nil, err
			}
			var keptRaw []byte
			if needRaw {
				keptRaw = tr.raw
			}
			return &storedRow{idKey: idKey, raw: keptRaw, doc: doc, ver: tr.ver}, nil
		}
	}
	var raw []byte
	var ver int64
	var lk string
	err := c.client.session.Query(tbls.qGetDoc, idKey).WithContext(ctx).Scan(&raw, &ver, &lk)
	if err != nil {
		if errors.Is(err, gocql.ErrNotFound) {
			if tx != nil {
				tx.putRead(c.ks, c.name, idKey, nil, 0)
			}
			return nil, nil
		}
		return nil, err
	}
	if len(raw) == 0 {
		if tx != nil {
			tx.putRead(c.ks, c.name, idKey, nil, 0)
		}
		return nil, nil
	}
	var doc bson.D
	if err := bson.Unmarshal(raw, &doc); err != nil {
		return nil, err
	}
	if hasTTL && isDocExpired(doc, defs) {
		return nil, nil
	}
	if tx != nil {
		tx.putRead(c.ks, c.name, idKey, raw, ver)
	}
	var keptRaw []byte
	if needRaw {
		keptRaw = raw
	}
	return &storedRow{idKey: idKey, raw: keptRaw, doc: doc, ver: ver}, nil
}

func (c *Collection) batchReadByIDs(ctx context.Context, idKeys [][]byte, tbls colTables, defs []*indexDef, hasTTL, needRaw bool) ([]*storedRow, error) {
	return c.readByIDsWithOpts(ctx, idKeys, tbls, defs, hasTTL, needRaw, true)
}

func (c *Collection) readByIDsWithOpts(ctx context.Context, idKeys [][]byte, tbls colTables, defs []*indexDef, hasTTL, needRaw, needDoc bool) ([]*storedRow, error) {
	if len(idKeys) == 0 {
		return nil, nil
	}
	// Fast path single-document lookups directly without errgroup, map, or IN scatter-gather.
	if len(idKeys) == 1 && needDoc {
		r, err := c.readByID(ctx, idKeys[0], tbls, defs, hasTTL, needRaw)
		if err != nil || r == nil {
			return nil, err
		}
		return []*storedRow{r}, nil
	}
	// Check overlay first for any in-tx keys.
	tx := txFromContext(ctx)
	results := make([]*storedRow, len(idKeys))
	var missingIdx []int
	var missingKeys [][]byte
	for i, k := range idKeys {
		if tx != nil {
			if op, ok := tx.getOverlay(c.ks, c.name, k); ok {
				if !op.IsDelete && len(op.NewRaw) > 0 {
					var doc bson.D
					if !needDoc || bson.Unmarshal(op.NewRaw, &doc) == nil {
						results[i] = &storedRow{idKey: k, raw: op.NewRaw, doc: doc, ver: op.ExpectVer}
					}
				}
				continue
			}
			if tr, ok := tx.getRead(c.ks, c.name, k); ok {
				if tr != nil && len(tr.raw) > 0 {
					var doc bson.D
					if !needDoc || bson.Unmarshal(tr.raw, &doc) == nil {
						var keptRaw []byte
						if needRaw {
							keptRaw = tr.raw
						}
						results[i] = &storedRow{idKey: k, raw: keptRaw, doc: doc, ver: tr.ver}
					}
				}
				continue
			}
		}
		missingIdx = append(missingIdx, i)
		missingKeys = append(missingKeys, k)
	}
	if len(missingKeys) > 0 {
		byKey := make(map[string]*storedRow, len(missingKeys))
		var mu sync.Mutex
		// Query in batches of 100 using WHERE k IN (...) concurrently.
		g, gctx := errgroup.WithContext(ctx)
		g.SetLimit(16)
		for i := 0; i < len(missingKeys); i += 100 {
			chunk := missingKeys[i:min(i+100, len(missingKeys))]
			g.Go(func() error {
				iter := c.client.session.Query(tbls.qBatchGetDoc, chunk).WithContext(gctx).Iter()
				var k, raw []byte
				var ver int64
				for iter.Scan(&k, &raw, &ver) {
					if len(raw) == 0 {
						continue
					}
					var doc bson.D
					if needDoc || hasTTL {
						if bson.Unmarshal(raw, &doc) != nil {
							continue
						}
						if hasTTL && isDocExpired(doc, defs) {
							continue
						}
					}
					kCopy := slices.Clone(k)
					var rawClone []byte
					if tx != nil || needRaw {
						rawClone = slices.Clone(raw)
					}
					if tx != nil {
						tx.putRead(c.ks, c.name, kCopy, rawClone, ver)
					}
					mu.Lock()
					byKey[string(kCopy)] = &storedRow{idKey: kCopy, raw: rawClone, doc: doc, ver: ver}
					mu.Unlock()
				}
				return iter.Close()
			})
		}
		if err := g.Wait(); err != nil {
			return nil, err
		}
		for _, idx := range missingIdx {
			results[idx] = byKey[string(idKeys[idx])]
		}
	}
	out := make([]*storedRow, 0, len(results))
	for _, r := range results {
		if r != nil {
			out = append(out, r)
		}
	}
	return out, nil
}

func (c *Collection) execPlan(ctx context.Context, filterNode node, plan *queryPlan, sortSpec bson.D, skip, limit int64, tbls colTables, defs []*indexDef, hasTTL, needRaw bool) ([]*storedRow, error) {
	if plan.kind == planEmpty {
		return nil, nil
	}
	tx := txFromContext(ctx)
	need := int64(0)
	if limit > 0 && (plan.sortExact || len(sortSpec) == 0) {
		need = skip + limit
	}

	var rows []*storedRow
	var err error

	switch plan.kind {
	case planByID:
		rows, err = c.batchReadByIDs(ctx, plan.ids, tbls, defs, hasTTL, needRaw)
		if err != nil {
			return nil, err
		}
		rows = filterRows(rows, filterNode)
	case planIndex:
		rows, err = c.execIndexPlan(ctx, filterNode, plan, need, tbls, defs, hasTTL, needRaw, true)
		if err != nil {
			return nil, err
		}
	case planOrUnion:
		seen := map[string]bool{}
		for _, br := range plan.branches {
			brLimit := int64(0)
			if len(sortSpec) == 0 && need > 0 {
				brLimit = need - int64(len(rows))
				if brLimit <= 0 {
					break
				}
			}
			sub, err := c.execPlan(ctx, filterNode, br, nil, 0, brLimit, tbls, defs, hasTTL, needRaw)
			if err != nil {
				return nil, err
			}
			for _, r := range sub {
				sk := string(r.idKey)
				if !seen[sk] {
					seen[sk] = true
					rows = append(rows, r)
				}
			}
			if len(sortSpec) == 0 && need > 0 && int64(len(rows)) >= need {
				break
			}
		}
	case planScan:
		iter := c.client.session.Query(tbls.qScanDocs).WithContext(ctx).PageSize(500).Iter()
		var k, raw []byte
		var ver int64
		for iter.Scan(&k, &raw, &ver) {
			if len(raw) == 0 {
				continue
			}
			var doc bson.D
			if bson.Unmarshal(raw, &doc) != nil {
				continue
			}
			if hasTTL && isDocExpired(doc, defs) {
				continue
			}
			if filterNode.match(doc) {
				var rCopy []byte
				if needRaw {
					rCopy = slices.Clone(raw)
				}
				rows = append(rows, &storedRow{idKey: slices.Clone(k), raw: rCopy, doc: doc, ver: ver})
				if tx == nil && len(sortSpec) == 0 && need > 0 && int64(len(rows)) >= need {
					break
				}
			}
		}
		if err := iter.Close(); err != nil {
			return nil, err
		}
	}

	// Merge in-transaction overlay writes that weren't seen by index/scan (e.g. newly inserted or modified docs).
	if tx != nil && plan.kind != planByID {
		rows = c.mergeTxOverlay(tx, rows, filterNode, defs)
	}

	if len(sortSpec) > 0 && (!plan.sortExact || tx != nil) {
		sortRows(rows, sortSpec)
	}
	if skip > 0 {
		if skip >= int64(len(rows)) {
			return nil, nil
		}
		rows = rows[skip:]
	}
	if limit > 0 && int64(len(rows)) > limit {
		rows = rows[:limit]
	}
	return rows, nil
}

func (c *Collection) mergeTxOverlay(tx *txState, rows []*storedRow, filterNode node, defs []*indexDef) []*storedRow {
	tx.mu.Lock()
	var relevant []*txOp
	prefix := c.ks + "." + c.name + "|"
	for k, op := range tx.overlay {
		if len(k) > len(prefix) && k[:len(prefix)] == prefix {
			relevant = append(relevant, op)
		}
	}
	tx.mu.Unlock()
	if len(relevant) == 0 {
		return rows
	}
	byID := make(map[string]*storedRow, len(rows))
	order := make([][]byte, 0, len(rows))
	for _, r := range rows {
		sk := string(r.idKey)
		byID[sk] = r
		order = append(order, r.idKey)
	}
	for _, op := range relevant {
		sk := string(op.IDKey)
		if op.IsDelete || len(op.NewRaw) == 0 {
			delete(byID, sk)
			continue
		}
		var doc bson.D
		if bson.Unmarshal(op.NewRaw, &doc) != nil || isDocExpired(doc, defs) {
			delete(byID, sk)
			continue
		}
		if filterNode.match(doc) {
			if _, exists := byID[sk]; !exists {
				order = append(order, op.IDKey)
			}
			byID[sk] = &storedRow{idKey: op.IDKey, raw: op.NewRaw, doc: doc, ver: op.ExpectVer}
		} else {
			delete(byID, sk)
		}
	}
	out := make([]*storedRow, 0, len(byID))
	for _, k := range order {
		if r := byID[string(k)]; r != nil {
			out = append(out, r)
		}
	}
	return out
}

func (c *Collection) execIndexPlan(ctx context.Context, filterNode node, plan *queryPlan, need int64, tbls colTables, defs []*indexDef, hasTTL, needRaw, needDoc bool) ([]*storedRow, error) {
	buildRangeCQL := func(limitRows int64) (string, []any) {
		var sb stringsBuilder
		sb.WriteString(`SELECT c, id FROM `)
		sb.WriteString(tbls.xTable)
		sb.WriteString(` WHERE i = ? AND p = ?`)
		args := []any{plan.idx.name, nil} // p filled per partition
		if len(plan.cLo) > 0 {
			sb.WriteString(` AND c >= ?`)
			args = append(args, plan.cLo)
		}
		if len(plan.cHi) > 0 {
			sb.WriteString(` AND c < ?`)
			args = append(args, plan.cHi)
		}
		if plan.reverse {
			sb.WriteString(` ORDER BY c DESC`)
		}
		if limitRows > 0 {
			sb.WriteString(` LIMIT ?`)
			args = append(args, limitRows)
		}
		return sb.String(), args
	}

	// Single partition + (sortExact or unordered or !needDoc): stream index entries in batches until we collect `need` verified docs (or all when need==0)!
	if len(plan.partitions) == 1 && (plan.sortExact || plan.unordered || !needDoc) {
		hasLimit := need > 0
		cqlLimit := int64(0)
		if hasLimit && plan.indexOnly && !hasTTL {
			cqlLimit = need
		}
		cql, baseArgs := buildRangeCQL(cqlLimit)
		baseArgs[1] = plan.partitions[0]
		pageSize := 1000
		if hasLimit {
			pageSize = int(min(max(need*2, 16), 2000))
		}
		iter := c.client.session.Query(cql, baseArgs...).WithContext(ctx).PageSize(pageSize).Iter()
		defer iter.Close()
		var out []*storedRow
		seen := map[string]bool{}
		// For single-doc lookups (FindOne / UpdateOne / Count Limit 1), read 1 doc first via readByID, then widen if filtered out.
		batchCap := 256
		if hasLimit {
			batchCap = int(min(max(need, 32), 512))
			if need == 1 {
				batchCap = 1
			}
		}
		batchIDs := make([][]byte, 0, min(batchCap, 512))
		flush := func() error {
			if len(batchIDs) == 0 {
				return nil
			}
			fetched, err := c.readByIDsWithOpts(ctx, batchIDs, tbls, defs, hasTTL, needRaw, needDoc)
			batchIDs = batchIDs[:0]
			if err != nil {
				return err
			}
			if !needDoc && plan.indexOnly && !hasTTL {
				out = append(out, fetched...)
			} else {
				for _, r := range fetched {
					if filterNode.match(r.doc) {
						out = append(out, r)
					}
				}
			}
			if batchCap < 256 {
				batchCap = min(batchCap*16, 256)
			}
			return nil
		}
		var cBytes, idBytes []byte
		for iter.Scan(&cBytes, &idBytes) {
			sk := string(idBytes)
			if seen[sk] {
				continue
			}
			seen[sk] = true
			batchIDs = append(batchIDs, slices.Clone(idBytes))
			if len(batchIDs) >= batchCap {
				if err := flush(); err != nil {
					return nil, err
				}
				if hasLimit && int64(len(out)) >= need {
					break
				}
			}
		}
		if !hasLimit || int64(len(out)) < need {
			if err := flush(); err != nil {
				return nil, err
			}
		}
		if err := iter.Close(); err != nil {
			return nil, err
		}
		if hasLimit && int64(len(out)) > need {
			out = out[:need]
		}
		return out, nil
	}

	// Multiple partitions (e.g. $in or bucketed global range index): read index entries in parallel!
	type idxHit struct {
		c  []byte
		id []byte
	}
	partHits := make([][]idxHit, len(plan.partitions))
	g, gctx := errgroup.WithContext(ctx)
	g.SetLimit(16)
	perPartLimit := int64(0)
	if plan.idx.bucketed && plan.sortExact && need > 0 {
		// Each bucket could contribute up to `need` items in global order (conservative, safe if unfiltered).
		perPartLimit = need * 2
		if perPartLimit < 64 {
			perPartLimit = 64
		}
	}
	for pi, pKey := range plan.partitions {
		g.Go(func() error {
			cqlLimit := int64(0)
			if perPartLimit > 0 {
				cqlLimit = perPartLimit * 4
			}
			cql, args := buildRangeCQL(cqlLimit)
			args[1] = pKey
			iter := c.client.session.Query(cql, args...).WithContext(gctx).PageSize(500).Iter()
			var cBytes, idBytes []byte
			var hits []idxHit
			for iter.Scan(&cBytes, &idBytes) {
				hits = append(hits, idxHit{c: slices.Clone(cBytes), id: slices.Clone(idBytes)})
				if plan.idx.bucketed && plan.sortExact && need > 0 && int64(len(hits)) >= perPartLimit*4 {
					break
				}
			}
			if err := iter.Close(); err != nil {
				return err
			}
			partHits[pi] = hits
			return nil
		})
	}
	if err := g.Wait(); err != nil {
		return nil, err
	}

	// If bucketed global range index with sortExact, k-way merge by clustering column c!
	var orderedIDs [][]byte
	seen := map[string]bool{}
	if plan.idx.bucketed && plan.sortExact {
		h := &hitHeap{reverse: plan.reverse}
		for pi, hits := range partHits {
			if len(hits) > 0 {
				h.items = append(h.items, heapItem{c: hits[0].c, id: hits[0].id, part: pi, idx: 0})
			}
		}
		heap.Init(h)
		for h.Len() > 0 {
			it := heap.Pop(h).(heapItem)
			if !seen[string(it.id)] {
				seen[string(it.id)] = true
				orderedIDs = append(orderedIDs, it.id)
			}
			nextIdx := it.idx + 1
			if nextIdx < len(partHits[it.part]) {
				nh := partHits[it.part][nextIdx]
				heap.Push(h, heapItem{c: nh.c, id: nh.id, part: it.part, idx: nextIdx})
			}
		}
		if need > 0 {
			var out []*storedRow
			for i := 0; i < len(orderedIDs); i += 128 {
				chunk := orderedIDs[i:min(i+128, len(orderedIDs))]
				fetched, err := c.batchReadByIDs(ctx, chunk, tbls, defs, hasTTL, needRaw)
				if err != nil {
					return nil, err
				}
				for _, r := range fetched {
					if filterNode.match(r.doc) {
						out = append(out, r)
						if int64(len(out)) >= need {
							return out, nil
						}
					}
				}
			}
			return out, nil
		}
	} else {
		for _, hits := range partHits {
			for _, h := range hits {
				if !seen[string(h.id)] {
					seen[string(h.id)] = true
					orderedIDs = append(orderedIDs, h.id)
				}
			}
		}
		if plan.unordered && need > 0 {
			var out []*storedRow
			for i := 0; i < len(orderedIDs); i += 128 {
				chunk := orderedIDs[i:min(i+128, len(orderedIDs))]
				fetched, err := c.batchReadByIDs(ctx, chunk, tbls, defs, hasTTL, needRaw)
				if err != nil {
					return nil, err
				}
				for _, r := range fetched {
					if filterNode.match(r.doc) {
						out = append(out, r)
						if int64(len(out)) >= need {
							return out, nil
						}
					}
				}
			}
			return out, nil
		}
	}

	rows, err := c.batchReadByIDs(ctx, orderedIDs, tbls, defs, hasTTL, needRaw)
	if err != nil {
		return nil, err
	}
	return filterRows(rows, filterNode), nil
}

type stringsBuilder struct {
	buf []byte
}

func (s *stringsBuilder) WriteString(str string) { s.buf = append(s.buf, str...) }
func (s *stringsBuilder) String() string         { return string(s.buf) }

type heapItem struct {
	c    []byte
	id   []byte
	part int
	idx  int
}

type hitHeap struct {
	items   []heapItem
	reverse bool
}

func (h hitHeap) Len() int { return len(h.items) }
func (h hitHeap) Less(i, j int) bool {
	cmp := bytes.Compare(h.items[i].c, h.items[j].c)
	if h.reverse {
		return cmp > 0
	}
	return cmp < 0
}
func (h hitHeap) Swap(i, j int)       { h.items[i], h.items[j] = h.items[j], h.items[i] }
func (h *hitHeap) Push(x any)         { h.items = append(h.items, x.(heapItem)) }
func (h *hitHeap) Pop() any           { n := len(h.items); x := h.items[n-1]; h.items = h.items[:n-1]; return x }

func filterRows(rows []*storedRow, n node) []*storedRow {
	out := make([]*storedRow, 0, len(rows))
	for _, r := range rows {
		if n.match(r.doc) {
			out = append(out, r)
		}
	}
	return out
}

func sortRows(rows []*storedRow, sortSpec bson.D) {
	if len(sortSpec) == 0 || len(rows) <= 1 {
		return
	}
	docs := make([]bson.D, len(rows))
	idxMap := make(map[string]*storedRow, len(rows))
	for i, r := range rows {
		docs[i] = r.doc
		idxMap[string(r.idKey)] = r
	}
	sortDocs(docs, sortSpec)
	for i, d := range docs {
		idv, _ := lookup(d, "_id")
		rows[i] = idxMap[string(appendKey(nil, idv))]
	}
}

// ----- Public CRUD, Cursor, SingleResult, Distinct, Aggregate, BulkWrite -----

func (c *Collection) Find(ctx context.Context, filter any, opts ...options.Lister[options.FindOptions]) (*Cursor, error) {
	var fo options.FindOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&fo)
			}
		}
	}
	n, err := compile(filter)
	if err != nil {
		return nil, err
	}
	var sortSpec bson.D
	if fo.Sort != nil {
		if sortSpec, err = normalDoc(fo.Sort); err != nil {
			return nil, err
		}
	}
	var proj bson.D
	if fo.Projection != nil {
		if proj, err = normalDoc(fo.Projection); err != nil {
			return nil, err
		}
	}
	var skip, limit int64
	if fo.Skip != nil {
		skip = *fo.Skip
	}
	if fo.Limit != nil {
		limit = *fo.Limit
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return nil, err
	}
	plan := planQuery(n, sortSpec, defs)
	keepRaw := len(proj) == 0
	var rows []*storedRow
	rawOnly := keepRaw && plan.kind == planIndex && plan.indexOnly && len(plan.partitions) == 1 && !hasTTL && txFromContext(ctx) == nil && (plan.sortExact || len(sortSpec) == 0)
	if rawOnly {
		need := int64(0)
		if limit > 0 {
			need = skip + limit
		}
		rows, err = c.execIndexPlan(ctx, n, plan, need, tbls, defs, hasTTL, true, false)
		if err == nil && skip > 0 {
			if skip >= int64(len(rows)) {
				rows = nil
			} else {
				rows = rows[skip:]
			}
		}
		if err == nil && limit > 0 && int64(len(rows)) > limit {
			rows = rows[:limit]
		}
	} else {
		rows, err = c.execPlan(ctx, n, plan, sortSpec, skip, limit, tbls, defs, hasTTL, keepRaw)
	}
	if err != nil {
		return nil, err
	}
	docs := make([]bson.D, len(rows))
	var raws [][]byte
	if keepRaw {
		raws = make([][]byte, len(rows))
	}
	for i, r := range rows {
		if len(proj) > 0 {
			docs[i] = projectDoc(r.doc, proj)
		} else {
			docs[i] = r.doc
			raws[i] = r.raw
		}
	}
	return &Cursor{docs: docs, raws: raws, idx: -1}, nil
}

func (c *Collection) FindOne(ctx context.Context, filter any, opts ...options.Lister[options.FindOneOptions]) *SingleResult {
	var fo options.FindOneOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&fo)
			}
		}
	}
	fOpts := options.Find().SetLimit(1)
	if fo.Sort != nil {
		fOpts.SetSort(fo.Sort)
	}
	if fo.Projection != nil {
		fOpts.SetProjection(fo.Projection)
	}
	if fo.Skip != nil {
		fOpts.SetSkip(*fo.Skip)
	}
	cur, err := c.Find(ctx, filter, fOpts)
	if err != nil {
		return &SingleResult{err: err}
	}
	if len(cur.docs) == 0 {
		return &SingleResult{err: ErrNoDocuments}
	}
	if len(cur.raws) > 0 && len(cur.raws[0]) > 0 {
		return &SingleResult{raw: cur.raws[0]}
	}
	raw, err := marshal(cur.docs[0])
	return &SingleResult{raw: raw, err: err}
}

func (c *Collection) CountDocuments(ctx context.Context, filter any, opts ...options.Lister[options.CountOptions]) (int64, error) {
	var co options.CountOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&co)
			}
		}
	}
	n, err := compile(filter)
	if err != nil {
		return 0, err
	}
	var limit int64
	if co.Limit != nil {
		limit = *co.Limit
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return 0, err
	}
	plan := planQuery(n, nil, defs)

	// Fast path: index-only count (no d_<col> reads!) when filter is fully covered by a single-partition index.
	if plan.kind == planIndex && plan.indexOnly && txFromContext(ctx) == nil && len(plan.partitions) == 1 {
		if len(plan.cLo) == 0 && len(plan.cHi) == 0 && limit == 0 && (plan.idx.name == "_tid" || plan.idx.name == "live_1") {
			var cnt int64
			err := c.client.session.Query(tbls.qCountTid, plan.idx.name, plan.partitions[0]).WithContext(ctx).Scan(&cnt)
			if err == nil {
				return cnt, nil
			}
		}
		if !hasTTL {
			cql := tbls.qSelectXIDs
			args := []any{plan.idx.name, plan.partitions[0]}
			if len(plan.cLo) > 0 {
				cql += ` AND c >= ?`
				args = append(args, plan.cLo)
			}
			if len(plan.cHi) > 0 {
				cql += ` AND c < ?`
				args = append(args, plan.cHi)
			}
			pageSize := 1000
			if limit > 0 {
				pageSize = int(min(max(limit*2, 16), 1000))
			}
			iter := c.client.session.Query(cql, args...).WithContext(ctx).PageSize(pageSize).Iter()
			var id []byte
			seen := map[string]bool{}
			var cnt int64
			for iter.Scan(&id) {
				if !seen[string(id)] {
					seen[string(id)] = true
					cnt++
					if limit > 0 && cnt >= limit {
						break
					}
				}
			}
			if err := iter.Close(); err != nil {
				return 0, err
			}
			return cnt, nil
		}
	}

	// Stream scan counts without buffering documents in memory.
	if plan.kind == planScan && txFromContext(ctx) == nil {
		iter := c.client.session.Query(tbls.qScanDocs).WithContext(ctx).PageSize(500).Iter()
		var k, raw []byte
		var ver int64
		var cnt int64
		for iter.Scan(&k, &raw, &ver) {
			if len(raw) == 0 {
				continue
			}
			var doc bson.D
			if bson.Unmarshal(raw, &doc) != nil {
				continue
			}
			if hasTTL && isDocExpired(doc, defs) {
				continue
			}
			if n.match(doc) {
				cnt++
				if limit > 0 && cnt >= limit {
					break
				}
			}
		}
		if err := iter.Close(); err != nil {
			return 0, err
		}
		return cnt, nil
	}

	rows, err := c.execPlan(ctx, n, plan, nil, 0, limit, tbls, defs, hasTTL, false)
	if err != nil {
		return 0, err
	}
	return int64(len(rows)), nil
}

func (c *Collection) Distinct(ctx context.Context, fieldName string, filter any) *DistinctResult {
	n, err := compile(filter)
	if err != nil {
		return &DistinctResult{err: err}
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return &DistinctResult{err: err}
	}
	plan := planQuery(n, nil, defs)
	if plan.kind == planIndex && !hasTTL && txFromContext(ctx) == nil && len(plan.partitions) == 1 && len(plan.idx.fields) == 2 && plan.idx.fields[1].path == fieldName && !plan.idx.fields[1].desc && plan.idx.partial != nil {
		// Check if every constraint in filter other than field 0 is implied by the partial index itself: then x_<col>.c holds exact distinct values!
		byField, _, hasExtra := collectConstraints(n)
		allCovered := !hasExtra && len(byField) > 0
		partialMap := map[string][]op{}
		for _, pc := range conjuncts(plan.idx.partial) {
			if pn, ok := pc.(*pathNode); ok {
				partialMap[pn.path] = pn.ops
			}
		}
		for path, ops := range byField {
			if path == plan.idx.fields[0].path && len(ops) == 1 && ops[0].kind == opEq {
				continue
			}
			pOps := partialMap[path]
			if len(pOps) == 0 {
				allCovered = false
				break
			}
			for _, qo := range ops {
				ok := false
				for _, req := range pOps {
					if opImplied(req, []op{qo}) {
						ok = true
						break
					}
				}
				if !ok {
					allCovered = false
					break
				}
			}
			if !allCovered {
				break
			}
		}
		if allCovered {
			cql := fmt.Sprintf(`SELECT c FROM %s WHERE i = ? AND p = ?`, tbls.xTable)
			args := []any{plan.idx.name, plan.partitions[0]}
			if len(plan.cLo) > 0 {
				cql += ` AND c >= ?`
				args = append(args, plan.cLo)
			}
			if len(plan.cHi) > 0 {
				cql += ` AND c < ?`
				args = append(args, plan.cHi)
			}
			iter := c.client.session.Query(cql, args...).WithContext(ctx).PageSize(2000).Iter()
			var cBytes, prev []byte
			var vals bson.A
			for iter.Scan(&cBytes) {
				if len(cBytes) == 0 || bytes.Equal(cBytes, prev) {
					continue
				}
				if s, ok := decodeTextKey(cBytes); ok {
					prev = slices.Clone(cBytes)
					vals = append(vals, s)
				}
			}
			if err := iter.Close(); err != nil {
				return &DistinctResult{err: err}
			}
			return &DistinctResult{vals: vals}
		}
	}
	if plan.kind == planIndex && plan.indexOnly && !hasTTL && txFromContext(ctx) == nil && bytes.IndexByte([]byte(fieldName), '.') < 0 && len(plan.partitions) == 1 {
		rows, err := c.execIndexPlan(ctx, n, plan, 0, tbls, defs, false, true, false)
		if err != nil {
			return &DistinctResult{err: err}
		}
		seen := map[string]struct{}{}
		var vals bson.A
		for _, r := range rows {
			rv := bson.Raw(r.raw).Lookup(fieldName)
			if rv.Type == 0 || rv.Type == bson.TypeNull {
				continue
			}
			if rv.Type == bson.TypeString {
				s := rv.StringValue()
				if _, dup := seen[s]; !dup {
					seen[s] = struct{}{}
					vals = append(vals, s)
				}
				continue
			}
			if rv.Type == bson.TypeArray {
				var arr bson.A
				if rv.Unmarshal(&arr) == nil {
					for _, v := range arr {
						k := string(eqPrefix(v))
						if _, dup := seen[k]; !dup {
							seen[k] = struct{}{}
							vals = append(vals, v)
						}
					}
				}
				continue
			}
			var v any
			if rv.Unmarshal(&v) == nil {
				k := string(eqPrefix(v))
				if _, dup := seen[k]; !dup {
					seen[k] = struct{}{}
					vals = append(vals, v)
				}
			}
		}
		return &DistinctResult{vals: vals}
	}
	rows, err := c.execPlan(ctx, n, plan, nil, 0, 0, tbls, defs, hasTTL, false)
	if err != nil {
		return &DistinctResult{err: err}
	}
	parts := splitPath(fieldName)
	seen := map[string]bool{}
	var vals bson.A
	for _, r := range rows {
		for _, v := range expand(resolve(r.doc, parts)) {
			if _, isMiss := v.(missingT); isMiss {
				continue
			}
			k := string(eqPrefix(v))
			if !seen[k] {
				seen[k] = true
				vals = append(vals, v)
			}
		}
	}
	return &DistinctResult{vals: vals}
}

func splitPath(p string) []string {
	var out []string
	start := 0
	for i := 0; i < len(p); i++ {
		if p[i] == '.' {
			out = append(out, p[start:i])
			start = i + 1
		}
	}
	return append(out, p[start:])
}

func (c *Collection) Aggregate(ctx context.Context, pipeline any, _ ...options.Lister[options.AggregateOptions]) (*Cursor, error) {
	arr, err := normal(pipeline)
	if err != nil {
		return nil, err
	}
	var stages []bson.D
	switch x := arr.(type) {
	case bson.A:
		for _, s := range x {
			sd, err := normalDoc(s)
			if err != nil {
				return nil, err
			}
			stages = append(stages, sd)
		}
	default:
		return nil, errorf("pipeline must be an array")
	}

	// Push down leading $match (and optional $sort / $limit) to the indexed planner!
	var initialFilter any = bson.D{}
	var initialSort bson.D
	var initialLimit int64
	consumed := 0
	if len(stages) > 0 && len(stages[0]) == 1 && stages[0][0].Key == "$match" {
		initialFilter = stages[0][0].Value
		consumed = 1
		if len(stages) > 1 && len(stages[1]) == 1 && stages[1][0].Key == "$sort" {
			if sd, err := normalDoc(stages[1][0].Value); err == nil {
				initialSort = sd
				consumed = 2
				if len(stages) > 2 && len(stages[2]) == 1 && stages[2][0].Key == "$limit" {
					if i, f, isInt, ok := number(stages[2][0].Value); ok {
						if !isInt {
							i = int64(f)
						}
						initialLimit = i
						consumed = 3
					}
				}
			}
		}
	}

	n, err := compile(initialFilter)
	if err != nil {
		return nil, err
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return nil, err
	}
	plan := planQuery(n, initialSort, defs)
	rows, err := c.execPlan(ctx, n, plan, initialSort, 0, initialLimit, tbls, defs, hasTTL, false)
	if err != nil {
		return nil, err
	}
	docs := make([]bson.D, len(rows))
	for i, r := range rows {
		docs[i] = r.doc
	}
	out, err := runPipeline(docs, stages[consumed:])
	if err != nil {
		return nil, err
	}
	return &Cursor{docs: out, idx: -1}, nil
}

// ----- Writes -----

func extractOrAssignID(doc bson.D) (bson.D, any, []byte, error) {
	id, ok := lookup(doc, "_id")
	if !ok || id == nil {
		id = uuid.NewString()
		doc = append(bson.D{{Key: "_id", Value: id}}, doc...)
	}
	return doc, id, appendKey(nil, id), nil
}

func (c *Collection) execOp(ctx context.Context, op *txOp) error {
	if tx := txFromContext(ctx); tx != nil {
		tx.stage(op)
		return nil
	}
	for attempt := 0; attempt < 6; attempt++ {
		err := c.client.applySingleOp(ctx, op)
		if err == nil {
			return nil
		}
		if errors.Is(err, errTxConflict) && attempt+1 < 6 {
			time.Sleep(time.Duration(5+rand.IntN(25)) * time.Millisecond)
			// Re-read? No, caller checks optimistic version; wait — errTxConflict means a concurrent writer changed v!
			// For single-doc retry when filter still holds, caller's UpdateOne will re-evaluate filter.
			return err
		}
		return err
	}
	return errTxConflict
}

func (c *Collection) InsertOne(ctx context.Context, document any) (*InsertOneResult, error) {
	doc, err := normalDoc(document)
	if err != nil {
		return nil, err
	}
	doc, id, idKey, err := extractOrAssignID(doc)
	if err != nil {
		return nil, err
	}
	raw, err := marshal(doc)
	if err != nil {
		return nil, err
	}
	op := &txOp{
		KS:       c.ks,
		Col:      c.name,
		IDKey:    idKey,
		NewRaw:   raw,
		IsInsert: true,
	}
	if err := c.execOp(ctx, op); err != nil {
		return nil, err
	}
	return &InsertOneResult{InsertedID: id}, nil
}

func (c *Collection) InsertMany(ctx context.Context, documents []any, opts ...options.Lister[options.InsertManyOptions]) (*InsertManyResult, error) {
	var io options.InsertManyOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&io)
			}
		}
	}
	ordered := io.Ordered == nil || *io.Ordered
	if !ordered && txFromContext(ctx) == nil && len(documents) > 1 {
		inserted := make([]any, len(documents))
		var bulkErrs []BulkWriteError
		var mu sync.Mutex
		g, gctx := errgroup.WithContext(ctx)
		g.SetLimit(16)
		for i, d := range documents {
			i, d := i, d
			g.Go(func() error {
				res, err := c.InsertOne(gctx, d)
				if err != nil {
					var we WriteException
					if errors.As(err, &we) && len(we.WriteErrors) > 0 {
						mu.Lock()
						bulkErrs = append(bulkErrs, BulkWriteError{WriteError: we.WriteErrors[0], Index: i})
						mu.Unlock()
						return nil
					}
					return err
				}
				inserted[i] = res.InsertedID
				return nil
			})
		}
		if err := g.Wait(); err != nil {
			return &InsertManyResult{}, err
		}
		outIDs := make([]any, 0, len(documents))
		for _, id := range inserted {
			if id != nil {
				outIDs = append(outIDs, id)
			}
		}
		if len(bulkErrs) > 0 {
			return &InsertManyResult{InsertedIDs: outIDs}, bulkDupError(bulkErrs)
		}
		return &InsertManyResult{InsertedIDs: outIDs}, nil
	}
	inserted := make([]any, 0, len(documents))
	var bulkErrs []BulkWriteError
	for i, d := range documents {
		res, err := c.InsertOne(ctx, d)
		if err != nil {
			var we WriteException
			if errors.As(err, &we) && len(we.WriteErrors) > 0 {
				bw := BulkWriteError{WriteError: we.WriteErrors[0]}
				bw.Index = i
				bulkErrs = append(bulkErrs, bw)
				if ordered {
					return &InsertManyResult{InsertedIDs: inserted}, bulkDupError(bulkErrs)
				}
				continue
			}
			return &InsertManyResult{InsertedIDs: inserted}, err
		}
		inserted = append(inserted, res.InsertedID)
	}
	if len(bulkErrs) > 0 {
		return &InsertManyResult{InsertedIDs: inserted}, bulkDupError(bulkErrs)
	}
	return &InsertManyResult{InsertedIDs: inserted}, nil
}

func (c *Collection) UpdateOne(ctx context.Context, filter, update any, opts ...options.Lister[options.UpdateOneOptions]) (*UpdateResult, error) {
	var uo options.UpdateOneOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&uo)
			}
		}
	}
	upsert := uo.Upsert != nil && *uo.Upsert
	var af []any
	if uo.ArrayFilters != nil {
		af = uo.ArrayFilters
	}
	return c.updateMatching(ctx, filter, update, upsert, false, af)
}

func (c *Collection) UpdateMany(ctx context.Context, filter, update any, opts ...options.Lister[options.UpdateManyOptions]) (*UpdateResult, error) {
	var uo options.UpdateManyOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&uo)
			}
		}
	}
	upsert := uo.Upsert != nil && *uo.Upsert
	var af []any
	if uo.ArrayFilters != nil {
		af = uo.ArrayFilters
	}
	return c.updateMatching(ctx, filter, update, upsert, true, af)
}

func (c *Collection) updateMatching(ctx context.Context, filter, update any, upsert, multi bool, arrayFilters []any) (*UpdateResult, error) {
	fd, err := normalDoc(filter)
	if err != nil {
		return nil, err
	}
	n, err := compileDoc(fd)
	if err != nil {
		return nil, err
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return nil, err
	}
	prepUpd, err := prepareUpdate(update, arrayFilters)
	if err != nil {
		return nil, err
	}
	res := &UpdateResult{}

	for attempt := 0; attempt < 6; attempt++ {
		plan := planQuery(n, nil, defs)
		var limit int64
		if !multi {
			limit = 1
		}
		rows, err := c.execPlan(ctx, n, plan, nil, 0, limit, tbls, defs, hasTTL, true)
		if err != nil {
			return nil, err
		}
		if len(rows) == 0 {
			if !upsert {
				return res, nil
			}
			// Build new doc from equality fields in filter + update!
			seed := upsertSeedFromFilter(fd)
			newDoc, err := applyPreparedUpdate(seed, prepUpd, fd, true)
			if err != nil {
				return nil, err
			}
			newDoc, id, idKey, err := extractOrAssignID(newDoc)
			if err != nil {
				return nil, err
			}
			raw, err := marshal(newDoc)
			if err != nil {
				return nil, err
			}
			op := &txOp{KS: c.ks, Col: c.name, IDKey: idKey, NewRaw: raw, IsInsert: true}
			if err := c.execOp(ctx, op); err != nil {
				if errors.Is(err, errTxConflict) {
					continue
				}
				return nil, err
			}
			res.UpsertedCount = 1
			res.UpsertedID = id
			return res, nil
		}

		retry := false
		res = &UpdateResult{}
		for _, r := range rows {
			newDoc, err := applyPreparedUpdate(r.doc, prepUpd, fd, false)
			if err != nil {
				return nil, err
			}
			newRaw, err := marshal(newDoc)
			if err != nil {
				return nil, err
			}
			res.MatchedCount++
			if bytes.Equal(r.raw, newRaw) {
				continue
			}
			op := &txOp{
				KS:        c.ks,
				Col:       c.name,
				IDKey:     r.idKey,
				OldRaw:    r.raw,
				NewRaw:    newRaw,
				ExpectVer: r.ver,
			}
			if err := c.execOp(ctx, op); err != nil {
				if errors.Is(err, errTxConflict) && txFromContext(ctx) == nil {
					retry = true
					break
				}
				return nil, err
			}
			res.ModifiedCount++
		}
		if !retry {
			return res, nil
		}
	}
	return nil, errTxConflict
}

// upsertSeedFromFilter extracts top-level equality fields (like _id, tid, sym) for upsert inserts.
func upsertSeedFromFilter(fd bson.D) bson.D {
	var seed bson.D
	for _, e := range fd {
		if len(e.Key) > 0 && e.Key[0] == '$' {
			continue
		}
		if !isOps(e.Value) {
			if _, ok := e.Value.(bson.Regex); !ok {
				setPathDoc(&seed, splitPath(e.Key), e.Value)
			}
		} else if d, ok := e.Value.(bson.D); ok {
			if eqv, ok := lookup(d, "$eq"); ok {
				setPathDoc(&seed, splitPath(e.Key), eqv)
			}
		}
	}
	return seed
}

func (c *Collection) ReplaceOne(ctx context.Context, filter, replacement any, opts ...options.Lister[options.ReplaceOptions]) (*UpdateResult, error) {
	var ro options.ReplaceOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&ro)
			}
		}
	}
	upsert := ro.Upsert != nil && *ro.Upsert
	fd, err := normalDoc(filter)
	if err != nil {
		return nil, err
	}
	n, err := compileDoc(fd)
	if err != nil {
		return nil, err
	}
	rep, err := normalDoc(replacement)
	if err != nil {
		return nil, err
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return nil, err
	}

	for attempt := 0; attempt < 6; attempt++ {
		plan := planQuery(n, nil, defs)
		rows, err := c.execPlan(ctx, n, plan, nil, 0, 1, tbls, defs, hasTTL, true)
		if err != nil {
			return nil, err
		}
		if len(rows) == 0 {
			if !upsert {
				return &UpdateResult{}, nil
			}
			doc := cloneDoc(rep)
			if _, hasID := lookup(doc, "_id"); !hasID {
				if idv, ok := lookup(fd, "_id"); ok {
					doc = append(bson.D{{Key: "_id", Value: idv}}, doc...)
				}
			}
			doc, id, idKey, err := extractOrAssignID(doc)
			if err != nil {
				return nil, err
			}
			raw, err := marshal(doc)
			if err != nil {
				return nil, err
			}
			op := &txOp{KS: c.ks, Col: c.name, IDKey: idKey, NewRaw: raw, IsInsert: true}
			if err := c.execOp(ctx, op); err != nil {
				if errors.Is(err, errTxConflict) {
					continue
				}
				return nil, err
			}
			return &UpdateResult{UpsertedCount: 1, UpsertedID: id}, nil
		}
		r := rows[0]
		doc := cloneDoc(rep)
		oldID, _ := lookup(r.doc, "_id")
		setTopField(&doc, "_id", oldID)
		raw, err := marshal(doc)
		if err != nil {
			return nil, err
		}
		if bytes.Equal(r.raw, raw) {
			return &UpdateResult{MatchedCount: 1}, nil
		}
		op := &txOp{KS: c.ks, Col: c.name, IDKey: r.idKey, OldRaw: r.raw, NewRaw: raw, ExpectVer: r.ver}
		if err := c.execOp(ctx, op); err != nil {
			if errors.Is(err, errTxConflict) && txFromContext(ctx) == nil {
				continue
			}
			return nil, err
		}
		return &UpdateResult{MatchedCount: 1, ModifiedCount: 1}, nil
	}
	return nil, errTxConflict
}

func (c *Collection) DeleteOne(ctx context.Context, filter any) (*DeleteResult, error) {
	return c.deleteMatching(ctx, filter, false)
}

func (c *Collection) DeleteMany(ctx context.Context, filter any) (*DeleteResult, error) {
	return c.deleteMatching(ctx, filter, true)
}

func (c *Collection) FindOneAndDelete(ctx context.Context, filter any, opts ...options.Lister[options.FindOneAndDeleteOptions]) *SingleResult {
	var fo options.FindOneAndDeleteOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&fo)
			}
		}
	}
	var proj bson.D
	if fo.Projection != nil {
		var err error
		if proj, err = normalDoc(fo.Projection); err != nil {
			return &SingleResult{err: err}
		}
	}
	var sortSpec bson.D
	if fo.Sort != nil {
		var err error
		if sortSpec, err = normalDoc(fo.Sort); err != nil {
			return &SingleResult{err: err}
		}
	}
	n, err := compile(filter)
	if err != nil {
		return &SingleResult{err: err}
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return &SingleResult{err: err}
	}
	for attempt := 0; attempt < 6; attempt++ {
		plan := planQuery(n, sortSpec, defs)
		rows, err := c.execPlan(ctx, n, plan, sortSpec, 0, 1, tbls, defs, hasTTL, true)
		if err != nil {
			return &SingleResult{err: err}
		}
		if len(rows) == 0 {
			return &SingleResult{err: ErrNoDocuments}
		}
		r := rows[0]
		op := &txOp{KS: c.ks, Col: c.name, IDKey: r.idKey, OldRaw: r.raw, ExpectVer: r.ver, IsDelete: true}
		if err := c.execOp(ctx, op); err != nil {
			if errors.Is(err, errTxConflict) && txFromContext(ctx) == nil {
				continue
			}
			return &SingleResult{err: err}
		}
		outDoc := r.doc
		if len(proj) > 0 {
			outDoc = projectDoc(outDoc, proj)
		}
		outRaw, err := marshal(outDoc)
		return &SingleResult{raw: outRaw, err: err}
	}
	return &SingleResult{err: errTxConflict}
}

func (c *Collection) deleteMatching(ctx context.Context, filter any, multi bool) (*DeleteResult, error) {
	n, err := compile(filter)
	if err != nil {
		return nil, err
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return nil, err
	}
	plan := planQuery(n, nil, defs)
	var limit int64
	if !multi {
		limit = 1
	}
	rows, err := c.execPlan(ctx, n, plan, nil, 0, limit, tbls, defs, hasTTL, true)
	if err != nil {
		return nil, err
	}
	var deleted int64
	for _, r := range rows {
		op := &txOp{KS: c.ks, Col: c.name, IDKey: r.idKey, OldRaw: r.raw, ExpectVer: r.ver, IsDelete: true}
		if err := c.execOp(ctx, op); err != nil {
			return &DeleteResult{DeletedCount: deleted}, err
		}
		deleted++
	}
	return &DeleteResult{DeletedCount: deleted}, nil
}

func (c *Collection) FindOneAndUpdate(ctx context.Context, filter, update any, opts ...options.Lister[options.FindOneAndUpdateOptions]) *SingleResult {
	var fo options.FindOneAndUpdateOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&fo)
			}
		}
	}
	upsert := fo.Upsert != nil && *fo.Upsert
	retAfter := fo.ReturnDocument != nil && *fo.ReturnDocument == options.After
	var proj bson.D
	if fo.Projection != nil {
		var err error
		if proj, err = normalDoc(fo.Projection); err != nil {
			return &SingleResult{err: err}
		}
	}
	var sortSpec bson.D
	if fo.Sort != nil {
		var err error
		if sortSpec, err = normalDoc(fo.Sort); err != nil {
			return &SingleResult{err: err}
		}
	}
	fd, err := normalDoc(filter)
	if err != nil {
		return &SingleResult{err: err}
	}
	n, err := compileDoc(fd)
	if err != nil {
		return &SingleResult{err: err}
	}
	tbls, defs, hasTTL, err := c.client.schema.colInfo(ctx, c.ks, c.name)
	if err != nil {
		return &SingleResult{err: err}
	}

	for attempt := 0; attempt < 6; attempt++ {
		plan := planQuery(n, sortSpec, defs)
		rows, err := c.execPlan(ctx, n, plan, sortSpec, 0, 1, tbls, defs, hasTTL, true)
		if err != nil {
			return &SingleResult{err: err}
		}
		if len(rows) == 0 {
			if !upsert {
				return &SingleResult{err: ErrNoDocuments}
			}
			seed := upsertSeedFromFilter(fd)
			newDoc, err := applyUpdate(seed, update, fd, nil, true)
			if err != nil {
				return &SingleResult{err: err}
			}
			newDoc, _, idKey, err := extractOrAssignID(newDoc)
			if err != nil {
				return &SingleResult{err: err}
			}
			raw, err := marshal(newDoc)
			if err != nil {
				return &SingleResult{err: err}
			}
			op := &txOp{KS: c.ks, Col: c.name, IDKey: idKey, NewRaw: raw, IsInsert: true}
			if err := c.execOp(ctx, op); err != nil {
				if errors.Is(err, errTxConflict) {
					continue
				}
				return &SingleResult{err: err}
			}
			if !retAfter {
				return &SingleResult{err: ErrNoDocuments}
			}
			if len(proj) > 0 {
				raw, _ = marshal(projectDoc(newDoc, proj))
			}
			return &SingleResult{raw: raw}
		}
		r := rows[0]
		newDoc, err := applyUpdate(r.doc, update, fd, nil, false)
		if err != nil {
			return &SingleResult{err: err}
		}
		newRaw, err := marshal(newDoc)
		if err != nil {
			return &SingleResult{err: err}
		}
		if !bytes.Equal(r.raw, newRaw) {
			op := &txOp{KS: c.ks, Col: c.name, IDKey: r.idKey, OldRaw: r.raw, NewRaw: newRaw, ExpectVer: r.ver}
			if err := c.execOp(ctx, op); err != nil {
				if errors.Is(err, errTxConflict) && txFromContext(ctx) == nil {
					continue
				}
				return &SingleResult{err: err}
			}
		}
		outDoc := r.doc
		if retAfter {
			outDoc = newDoc
		}
		if len(proj) > 0 {
			outDoc = projectDoc(outDoc, proj)
		}
		outRaw, err := marshal(outDoc)
		return &SingleResult{raw: outRaw, err: err}
	}
	return &SingleResult{err: errTxConflict}
}

func (c *Collection) BulkWrite(ctx context.Context, models []WriteModel, opts ...options.Lister[options.BulkWriteOptions]) (*BulkWriteResult, error) {
	var bo options.BulkWriteOptions
	for _, opt := range opts {
		if opt != nil {
			for _, set := range opt.List() {
				_ = set(&bo)
			}
		}
	}
	ordered := bo.Ordered == nil || *bo.Ordered
	res := &BulkWriteResult{UpsertedIDs: map[int64]any{}}
	var bulkErrs []BulkWriteError

	runOne := func(idx int, m WriteModel) error {
		switch x := m.(type) {
		case *InsertOneModel:
			_, err := c.InsertOne(ctx, x.Document)
			if err == nil {
				res.InsertedCount++
			}
			return err
		case *UpdateOneModel:
			var uOpts []options.Lister[options.UpdateOneOptions]
			if x.Upsert != nil && *x.Upsert {
				uOpts = append(uOpts, options.UpdateOne().SetUpsert(true))
			}
			if x.ArrayFilters != nil {
				uOpts = append(uOpts, options.UpdateOne().SetArrayFilters(x.ArrayFilters))
			}
			r, err := c.UpdateOne(ctx, x.Filter, x.Update, uOpts...)
			if err == nil {
				res.MatchedCount += r.MatchedCount
				res.ModifiedCount += r.ModifiedCount
				res.UpsertedCount += r.UpsertedCount
				if r.UpsertedID != nil {
					res.UpsertedIDs[int64(idx)] = r.UpsertedID
				}
			}
			return err
		case *UpdateManyModel:
			var uOpts []options.Lister[options.UpdateManyOptions]
			if x.Upsert != nil && *x.Upsert {
				uOpts = append(uOpts, options.UpdateMany().SetUpsert(true))
			}
			r, err := c.UpdateMany(ctx, x.Filter, x.Update, uOpts...)
			if err == nil {
				res.MatchedCount += r.MatchedCount
				res.ModifiedCount += r.ModifiedCount
				res.UpsertedCount += r.UpsertedCount
			}
			return err
		case *ReplaceOneModel:
			var rOpts []options.Lister[options.ReplaceOptions]
			if x.Upsert != nil && *x.Upsert {
				rOpts = append(rOpts, options.Replace().SetUpsert(true))
			}
			r, err := c.ReplaceOne(ctx, x.Filter, x.Replacement, rOpts...)
			if err == nil {
				res.MatchedCount += r.MatchedCount
				res.ModifiedCount += r.ModifiedCount
				res.UpsertedCount += r.UpsertedCount
				if r.UpsertedID != nil {
					res.UpsertedIDs[int64(idx)] = r.UpsertedID
				}
			}
			return err
		case *DeleteOneModel:
			r, err := c.DeleteOne(ctx, x.Filter)
			if err == nil {
				res.DeletedCount += r.DeletedCount
			}
			return err
		case *DeleteManyModel:
			r, err := c.DeleteMany(ctx, x.Filter)
			if err == nil {
				res.DeletedCount += r.DeletedCount
			}
			return err
		default:
			return errorf("unsupported write model %T", m)
		}
	}

	if ordered || txFromContext(ctx) != nil {
		for idx, m := range models {
			if err := runOne(idx, m); err != nil {
				var we WriteException
				if errors.As(err, &we) && len(we.WriteErrors) > 0 {
					bw := BulkWriteError{WriteError: we.WriteErrors[0]}
					bw.Index = idx
					bulkErrs = append(bulkErrs, bw)
					if ordered {
						return res, bulkDupError(bulkErrs)
					}
					continue
				}
				return res, err
			}
		}
	} else {
		// Unordered outside a tx: run up to 16 models concurrently!
		var mu sync.Mutex
		var firstErr error
		g, gctx := errgroup.WithContext(ctx)
		g.SetLimit(16)
		for idx, m := range models {
			g.Go(func() error {
				err := func() error {
					switch x := m.(type) {
					case *InsertOneModel:
						_, e := c.InsertOne(gctx, x.Document)
						if e == nil {
							mu.Lock()
							res.InsertedCount++
							mu.Unlock()
						}
						return e
					case *UpdateOneModel:
						var uOpts []options.Lister[options.UpdateOneOptions]
						if x.Upsert != nil && *x.Upsert {
							uOpts = append(uOpts, options.UpdateOne().SetUpsert(true))
						}
						r, e := c.UpdateOne(gctx, x.Filter, x.Update, uOpts...)
						if e == nil {
							mu.Lock()
							res.MatchedCount += r.MatchedCount
							res.ModifiedCount += r.ModifiedCount
							res.UpsertedCount += r.UpsertedCount
							if r.UpsertedID != nil {
								res.UpsertedIDs[int64(idx)] = r.UpsertedID
							}
							mu.Unlock()
						}
						return e
					case *ReplaceOneModel:
						var rOpts []options.Lister[options.ReplaceOptions]
						if x.Upsert != nil && *x.Upsert {
							rOpts = append(rOpts, options.Replace().SetUpsert(true))
						}
						r, e := c.ReplaceOne(gctx, x.Filter, x.Replacement, rOpts...)
						if e == nil {
							mu.Lock()
							res.MatchedCount += r.MatchedCount
							res.ModifiedCount += r.ModifiedCount
							res.UpsertedCount += r.UpsertedCount
							if r.UpsertedID != nil {
								res.UpsertedIDs[int64(idx)] = r.UpsertedID
							}
							mu.Unlock()
						}
						return e
					default:
						mu.Lock()
						defer mu.Unlock()
						return runOne(idx, m)
					}
				}()
				if err != nil {
					var we WriteException
					if errors.As(err, &we) && len(we.WriteErrors) > 0 {
						bw := BulkWriteError{WriteError: we.WriteErrors[0]}
						bw.Index = idx
						mu.Lock()
						bulkErrs = append(bulkErrs, bw)
						mu.Unlock()
						return nil
					}
					mu.Lock()
					if firstErr == nil {
						firstErr = err
					}
					mu.Unlock()
				}
				return nil
			})
		}
		_ = g.Wait()
		if firstErr != nil {
			return res, firstErr
		}
	}
	if len(bulkErrs) > 0 {
		return res, bulkDupError(bulkErrs)
	}
	return res, nil
}

// ----- Cursors & Results -----

type Cursor struct {
	Current bson.Raw
	docs    []bson.D
	raws    [][]byte
	idx     int
	err     error
}

func (c *Cursor) Next(context.Context) bool {
	if c.err != nil {
		return false
	}
	c.idx++
	if c.idx >= len(c.docs) {
		return false
	}
	if c.idx < len(c.raws) && len(c.raws[c.idx]) > 0 {
		c.Current = c.raws[c.idx]
		return true
	}
	raw, err := marshal(c.docs[c.idx])
	if err != nil {
		c.err = err
		return false
	}
	c.Current = raw
	return true
}

func (c *Cursor) Decode(val any) error {
	if c.idx < 0 || c.idx >= len(c.docs) {
		return errorf("cursor has no current document")
	}
	if c.Current == nil {
		if c.idx < len(c.raws) && len(c.raws[c.idx]) > 0 {
			c.Current = c.raws[c.idx]
		} else {
			raw, err := marshal(c.docs[c.idx])
			if err != nil {
				return err
			}
			c.Current = raw
		}
	}
	return decodeInto(c.Current, val)
}

func decodeArrayInto(arr bson.A, results any) error {
	if arr == nil {
		arr = bson.A{}
	}
	raw, err := marshal(bson.D{{Key: "v", Value: arr}})
	if err != nil {
		return err
	}
	rv := reflect.ValueOf(results)
	if rv.Kind() != reflect.Pointer || rv.IsNil() {
		return errorf("results must be a non-nil pointer")
	}
	st := reflect.StructOf([]reflect.StructField{{
		Name: "V",
		Type: rv.Type().Elem(),
		Tag:  `bson:"v"`,
	}})
	holder := reflect.New(st)
	if err := decodeInto(raw, holder.Interface()); err != nil {
		return err
	}
	rv.Elem().Set(holder.Elem().Field(0))
	return nil
}

func (c *Cursor) All(ctx context.Context, results any) error {
	if c.err != nil {
		return c.err
	}
	rv := reflect.ValueOf(results)
	if rv.Kind() != reflect.Pointer || rv.IsNil() {
		return errorf("results must be a non-nil pointer")
	}
	dest := rv.Elem()
	if dest.Kind() != reflect.Slice {
		arr := make(bson.A, len(c.docs))
		for i, d := range c.docs {
			arr[i] = d
		}
		return decodeArrayInto(arr, results)
	}
	n := len(c.docs)
	sliceType := dest.Type()
	elemType := sliceType.Elem()
	out := reflect.MakeSlice(sliceType, n, n)
	if n == 0 {
		dest.Set(out)
		return nil
	}
	if elemType == reflect.TypeFor[bson.D]() {
		for i, d := range c.docs {
			if d == nil && i < len(c.raws) && len(c.raws[i]) > 0 {
				var dec bson.D
				_ = bson.Unmarshal(c.raws[i], &dec)
				d = dec
			}
			out.Index(i).Set(reflect.ValueOf(d))
		}
		dest.Set(out)
		return nil
	}
	isPtr := elemType.Kind() == reflect.Pointer
	for i := 0; i < n; i++ {
		var raw bson.Raw
		if i < len(c.raws) && len(c.raws[i]) > 0 {
			raw = c.raws[i]
		} else {
			var err error
			raw, err = marshal(c.docs[i])
			if err != nil {
				return err
			}
		}
		if isPtr {
			elem := reflect.New(elemType.Elem())
			if err := decodeInto(raw, elem.Interface()); err != nil {
				return err
			}
			out.Index(i).Set(elem)
		} else {
			if err := decodeInto(raw, out.Index(i).Addr().Interface()); err != nil {
				return err
			}
		}
	}
	dest.Set(out)
	return nil
}

func (c *Cursor) Err() error         { return c.err }
func (c *Cursor) Close(context.Context) error { return nil }

type SingleResult struct {
	raw bson.Raw
	err error
}

func (sr *SingleResult) Err() error { return sr.err }

func (sr *SingleResult) Raw() (bson.Raw, error) {
	if sr.err != nil {
		return nil, sr.err
	}
	return sr.raw, nil
}

func (sr *SingleResult) Decode(v any) error {
	if sr.err != nil {
		return sr.err
	}
	return decodeInto(sr.raw, v)
}

type DistinctResult struct {
	vals bson.A
	err  error
}

func (dr *DistinctResult) Err() error { return dr.err }

func (dr *DistinctResult) Decode(v any) error {
	if dr.err != nil {
		return dr.err
	}
	return decodeArrayInto(dr.vals, v)
}
