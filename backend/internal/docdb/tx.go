package docdb

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"math/rand/v2"
	"sync"
	"time"

	"github.com/gocql/gocql"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
)

type txCtxKey struct{}

// txOp represents one document write within a write-ahead transaction or single-doc CAS.
type txOp struct {
	KS        string       `bson:"ks"`
	Col       string       `bson:"col"`
	IDKey     []byte       `bson:"id_key"`
	OldRaw    []byte       `bson:"old_raw,omitempty"` // nil on insert
	NewRaw    []byte       `bson:"new_raw,omitempty"` // nil on delete
	ExpectVer int64        `bson:"ver"`               // 0 on insert
	IsInsert  bool         `bson:"ins,omitempty"`
	IsDelete  bool         `bson:"del,omitempty"`
	TTLSec    int32        `bson:"ttl,omitempty"`
	OldX      []indexEntry `bson:"-"`
	NewX      []indexEntry `bson:"-"`
	OldU      []indexEntry `bson:"-"`
	NewU      []indexEntry `bson:"-"`
}

type txState struct {
	client *Client
	id     string
	mu     sync.Mutex
	ops    []*txOp
	// overlay maps "ks.col|idKey" -> latest staged op so reads inside a tx see prior writes in the same tx.
	overlay map[string]*txOp
}

func txFromContext(ctx context.Context) *txState {
	if tx, ok := ctx.Value(txCtxKey{}).(*txState); ok {
		return tx
	}
	return nil
}

func overlayKey(ks, col string, idKey []byte) string {
	return ks + "." + col + "|" + string(idKey)
}

func (tx *txState) stage(op *txOp) {
	tx.mu.Lock()
	defer tx.mu.Unlock()
	k := overlayKey(op.KS, op.Col, op.IDKey)
	if prev, ok := tx.overlay[k]; ok {
		// Merge with earlier staged op on the same document in this transaction:
		// keep the original DB ExpectVer and OldRaw!
		op.ExpectVer = prev.ExpectVer
		op.OldRaw = prev.OldRaw
		if prev.IsInsert {
			if op.IsDelete {
				// Inserted then deleted within the same tx -> net no-op!
				delete(tx.overlay, k)
				for i, p := range tx.ops {
					if p == prev {
						tx.ops = append(tx.ops[:i], tx.ops[i+1:]...)
						break
					}
				}
				return
			}
			op.IsInsert = true
		}
		for i, p := range tx.ops {
			if p == prev {
				tx.ops[i] = op
				break
			}
		}
		tx.overlay[k] = op
		return
	}
	tx.ops = append(tx.ops, op)
	tx.overlay[k] = op
}

func (tx *txState) getOverlay(ks, col string, idKey []byte) (*txOp, bool) {
	tx.mu.Lock()
	defer tx.mu.Unlock()
	op, ok := tx.overlay[overlayKey(ks, col, idKey)]
	return op, ok
}

// ttlSeconds computes remaining TTL in seconds for a document in a TTL-indexed collection, or 0 if none.
func docTTLSeconds(doc bson.D, defs []*indexDef) int32 {
	now := time.Now().UTC()
	for _, d := range defs {
		if d.expireAfter <= 0 || d.expireField == "" {
			continue
		}
		v, ok := lookup(doc, d.expireField)
		if !ok {
			continue
		}
		if dt, ok := v.(bson.DateTime); ok {
			exp := dt.Time().Add(time.Duration(d.expireAfter) * time.Second)
			rem := int32(time.Until(exp).Seconds())
			if rem < 1 {
				rem = 1
			}
			return rem
		}
	}
	_ = now
	return 0
}

// isDocExpired checks whether a document has passed its TTL index expiration.
func isDocExpired(doc bson.D, defs []*indexDef) bool {
	for _, d := range defs {
		if d.expireAfter <= 0 || d.expireField == "" {
			continue
		}
		v, ok := lookup(doc, d.expireField)
		if !ok {
			continue
		}
		if dt, ok := v.(bson.DateTime); ok {
			if time.Now().UTC().After(dt.Time().Add(time.Duration(d.expireAfter) * time.Second)) {
				return true
			}
		}
	}
	return false
}

var errTxConflict = errors.New("docdb: concurrent transaction conflict")

// applySingleOp executes a single-document write directly via ScyllaDB LWT without 2PC overhead.
func (c *Client) applySingleOp(ctx context.Context, op *txOp) error {
	tbls, err := c.schema.ensureCollection(ctx, op.KS, op.Col)
	if err != nil {
		return err
	}
	defs := c.schema.getIndexes(ctx, op.KS, op.Col)
	if err := c.computeEntries(op, defs); err != nil {
		return err
	}
	if !op.IsDelete && len(defs) > 0 {
		var doc bson.D
		if err := bson.Unmarshal(op.NewRaw, &doc); err == nil {
			op.TTLSec = docTTLSeconds(doc, defs)
		}
	}

	// 1. Claim new unique keys first (only ones not already held by old document).
	claimedU, err := c.claimUniqueKeys(ctx, tbls.uTable, op.IDKey, op.OldU, op.NewU, op.TTLSec)
	if err != nil {
		return err
	}

	// 2. Write new index entries BEFORE updating d_<col> so queries never miss the document.
	if err := c.writeIndexEntries(ctx, tbls.xTable, op.IDKey, op.OldX, op.NewX, op.TTLSec); err != nil {
		c.releaseUniqueKeys(ctx, tbls.uTable, op.IDKey, claimedU)
		return err
	}

	// 3. Apply CAS on d_<col>.
	var applied bool
	if op.IsInsert {
		ttlClause := ""
		args := []any{op.IDKey, op.NewRaw, int64(1), ""}
		if op.TTLSec > 0 {
			ttlClause = fmt.Sprintf(" USING TTL %d", op.TTLSec)
		}
		cql := fmt.Sprintf(`INSERT INTO %s (k, doc, v, lk) VALUES (?, ?, ?, ?) IF NOT EXISTS%s`, tbls.dTable, ttlClause)
		applied, err = c.session.Query(cql, args...).WithContext(ctx).MapScanCAS(map[string]any{})
		if err == nil && !applied {
			c.releaseUniqueKeys(ctx, tbls.uTable, op.IDKey, claimedU)
			c.deleteIndexEntries(ctx, tbls.xTable, op.IDKey, diffIndexEntries(op.NewX, nil))
			return dupError("_id_1")
		}
	} else if op.IsDelete {
		cql := fmt.Sprintf(`DELETE FROM %s WHERE k = ? IF v = ? AND lk = ''`, tbls.dTable)
		m := map[string]any{}
		applied, err = c.session.Query(cql, op.IDKey, op.ExpectVer).WithContext(ctx).MapScanCAS(m)
		if err == nil && !applied {
			if prevLK, _ := m["lk"].(string); prevLK != "" {
				_ = c.resolveStaleLock(ctx, op.KS, prevLK)
			}
			c.releaseUniqueKeys(ctx, tbls.uTable, op.IDKey, claimedU)
			return errTxConflict
		}
	} else {
		ttlClause := ""
		if op.TTLSec > 0 {
			ttlClause = fmt.Sprintf(" USING TTL %d", op.TTLSec)
		}
		cql := fmt.Sprintf(`UPDATE %s%s SET doc = ?, v = ?, lk = '' WHERE k = ? IF v = ? AND lk = ''`, tbls.dTable, ttlClause)
		m := map[string]any{}
		applied, err = c.session.Query(cql, op.NewRaw, op.ExpectVer+1, op.IDKey, op.ExpectVer).WithContext(ctx).MapScanCAS(m)
		if err == nil && !applied {
			if prevLK, _ := m["lk"].(string); prevLK != "" {
				_ = c.resolveStaleLock(ctx, op.KS, prevLK)
			}
			c.releaseUniqueKeys(ctx, tbls.uTable, op.IDKey, claimedU)
			c.deleteIndexEntries(ctx, tbls.xTable, op.IDKey, diffIndexEntries(op.NewX, op.OldX))
			return errTxConflict
		}
	}
	if err != nil {
		c.releaseUniqueKeys(ctx, tbls.uTable, op.IDKey, claimedU)
		return err
	}

	// 4. Clean up stale index entries and stale unique keys after d_<col> committed.
	c.deleteIndexEntries(ctx, tbls.xTable, op.IDKey, diffIndexEntries(op.OldX, op.NewX))
	c.releaseUniqueKeys(ctx, tbls.uTable, op.IDKey, diffUniqueEntries(op.OldU, op.NewU))
	return nil
}

// commitTx runs atomic 2PC over ScyllaDB LWT for multi-document transactions.
func (c *Client) commitTx(ctx context.Context, tx *txState) error {
	if len(tx.ops) == 0 {
		return nil
	}
	if len(tx.ops) == 1 {
		return c.applySingleOp(ctx, tx.ops[0])
	}

	// Primary keyspace for the z_tx commit record: main keyspace (or first op's keyspace).
	coordKS := tx.ops[0].KS
	if c.defaultKS != "" {
		coordKS = c.defaultKS
	}
	if err := c.schema.ensureKeyspace(ctx, coordKS); err != nil {
		return err
	}

	// Prepare index entries and TTLs for all ops.
	for _, op := range tx.ops {
		if _, err := c.schema.ensureCollection(ctx, op.KS, op.Col); err != nil {
			return err
		}
		defs := c.schema.getIndexes(ctx, op.KS, op.Col)
		if err := c.computeEntries(op, defs); err != nil {
			return err
		}
		if !op.IsDelete && len(defs) > 0 {
			var doc bson.D
			if bson.Unmarshal(op.NewRaw, &doc) == nil {
				op.TTLSec = docTTLSeconds(doc, defs)
			}
		}
	}

	// 1. Claim unique keys across all ops.
	type claimedRec struct {
		uTable string
		idKey  []byte
		list   []indexEntry
	}
	var allClaimed []claimedRec
	rollbackClaims := func() {
		for _, cl := range allClaimed {
			c.releaseUniqueKeys(ctx, cl.uTable, cl.idKey, cl.list)
		}
	}
	for _, op := range tx.ops {
		tbls, _ := c.schema.ensureCollection(ctx, op.KS, op.Col)
		cl, err := c.claimUniqueKeys(ctx, tbls.uTable, op.IDKey, op.OldU, op.NewU, op.TTLSec)
		if err != nil {
			rollbackClaims()
			return err
		}
		if len(cl) > 0 {
			allClaimed = append(allClaimed, claimedRec{uTable: tbls.uTable, idKey: op.IDKey, list: cl})
		}
	}

	// 2. Acquire document locks in d_<col> for every op.
	var lockedOps []*txOp
	rollbackLocks := func() {
		for _, lop := range lockedOps {
			tbls, _ := c.schema.ensureCollection(ctx, lop.KS, lop.Col)
			if lop.IsInsert {
				_, _ = c.session.Query(fmt.Sprintf(`DELETE FROM %s WHERE k = ? IF lk = ?`, tbls.dTable), lop.IDKey, tx.id).WithContext(ctx).MapScanCAS(map[string]any{})
			} else {
				_, _ = c.session.Query(fmt.Sprintf(`UPDATE %s SET lk = '' WHERE k = ? IF lk = ?`, tbls.dTable), lop.IDKey, tx.id).WithContext(ctx).MapScanCAS(map[string]any{})
			}
		}
		rollbackClaims()
	}

	for _, op := range tx.ops {
		tbls, _ := c.schema.ensureCollection(ctx, op.KS, op.Col)
		if op.IsInsert {
			m := map[string]any{}
			applied, err := c.session.Query(
				fmt.Sprintf(`INSERT INTO %s (k, doc, v, lk) VALUES (?, ?, 0, ?) IF NOT EXISTS`, tbls.dTable),
				op.IDKey, []byte{}, tx.id,
			).WithContext(ctx).MapScanCAS(m)
			if err != nil {
				rollbackLocks()
				return err
			}
			if !applied {
				if plk, _ := m["lk"].(string); plk != "" {
					_ = c.resolveStaleLock(ctx, coordKS, plk)
				}
				rollbackLocks()
				return dupError("_id_1")
			}
			lockedOps = append(lockedOps, op)
		} else {
			m := map[string]any{}
			applied, err := c.session.Query(
				fmt.Sprintf(`UPDATE %s SET lk = ? WHERE k = ? IF v = ? AND lk = ''`, tbls.dTable),
				tx.id, op.IDKey, op.ExpectVer,
			).WithContext(ctx).MapScanCAS(m)
			if err != nil {
				rollbackLocks()
				return err
			}
			if !applied {
				if plk, _ := m["lk"].(string); plk != "" {
					_ = c.resolveStaleLock(ctx, coordKS, plk)
				}
				rollbackLocks()
				return errTxConflict
			}
			lockedOps = append(lockedOps, op)
		}
	}

	// 3. Persist committed intent record in z_tx (point of no return!).
	opsRaw, err := bson.Marshal(bson.D{{Key: "ops", Value: tx.ops}})
	if err != nil {
		rollbackLocks()
		return err
	}
	if err := c.session.Query(
		fmt.Sprintf(`INSERT INTO %s.z_tx (id, state, ops, exp) VALUES (?, 'committed', ?, ?)`, coordKS),
		tx.id, opsRaw, time.Now().UTC().Add(5*time.Minute),
	).WithContext(ctx).Exec(); err != nil {
		rollbackLocks()
		return err
	}

	// 4. Apply all ops & release locks.
	return c.finishCommittedTx(ctx, coordKS, tx.id, tx.ops)
}

func (c *Client) finishCommittedTx(ctx context.Context, coordKS, txID string, ops []*txOp) error {
	for _, op := range ops {
		tbls, err := c.schema.ensureCollection(ctx, op.KS, op.Col)
		if err != nil {
			return err
		}
		defs := c.schema.getIndexes(ctx, op.KS, op.Col)
		if len(op.OldX) == 0 && len(op.NewX) == 0 {
			_ = c.computeEntries(op, defs)
		}
		if err := c.writeIndexEntries(ctx, tbls.xTable, op.IDKey, op.OldX, op.NewX, op.TTLSec); err != nil {
			return err
		}
		if op.IsDelete {
			_, err = c.session.Query(fmt.Sprintf(`DELETE FROM %s WHERE k = ? IF lk = ?`, tbls.dTable), op.IDKey, txID).WithContext(ctx).MapScanCAS(map[string]any{})
		} else {
			ttlClause := ""
			if op.TTLSec > 0 {
				ttlClause = fmt.Sprintf(" USING TTL %d", op.TTLSec)
			}
			_, err = c.session.Query(
				fmt.Sprintf(`UPDATE %s%s SET doc = ?, v = ?, lk = '' WHERE k = ? IF lk = ?`, tbls.dTable, ttlClause),
				op.NewRaw, op.ExpectVer+1, op.IDKey, txID,
			).WithContext(ctx).MapScanCAS(map[string]any{})
		}
		if err != nil {
			return err
		}
		c.deleteIndexEntries(ctx, tbls.xTable, op.IDKey, diffIndexEntries(op.OldX, op.NewX))
		c.releaseUniqueKeys(ctx, tbls.uTable, op.IDKey, diffUniqueEntries(op.OldU, op.NewU))
	}
	_ = c.session.Query(fmt.Sprintf(`DELETE FROM %s.z_tx WHERE id = ?`, coordKS), txID).WithContext(ctx).Exec()
	return nil
}

// resolveStaleLock finishes a committed tx or cleans up an expired uncommitted lock.
func (c *Client) resolveStaleLock(ctx context.Context, coordKS, txID string) error {
	if txID == "" {
		return nil
	}
	var state string
	var opsRaw []byte
	var exp time.Time
	err := c.session.Query(fmt.Sprintf(`SELECT state, ops, exp FROM %s.z_tx WHERE id = ?`, coordKS), txID).WithContext(ctx).Scan(&state, &opsRaw, &exp)
	if err != nil {
		return nil
	}
	if state == "committed" {
		var wrap struct {
			Ops []*txOp `bson:"ops"`
		}
		if bson.Unmarshal(opsRaw, &wrap) == nil && len(wrap.Ops) > 0 {
			return c.finishCommittedTx(ctx, coordKS, txID, wrap.Ops)
		}
	}
	return nil
}

// recoverPendingTxs finishes any committed transactions left over from a previous crash on startup.
func (c *Client) recoverPendingTxs(ctx context.Context, ks string) {
	if err := c.schema.ensureKeyspace(ctx, ks); err != nil {
		return
	}
	iter := c.session.Query(fmt.Sprintf(`SELECT id, state, ops FROM %s.z_tx`, ks)).WithContext(ctx).Iter()
	var id, state string
	var opsRaw []byte
	for iter.Scan(&id, &state, &opsRaw) {
		if state == "committed" {
			var wrap struct {
				Ops []*txOp `bson:"ops"`
			}
			if bson.Unmarshal(opsRaw, &wrap) == nil && len(wrap.Ops) > 0 {
				_ = c.finishCommittedTx(ctx, ks, id, wrap.Ops)
			}
		}
	}
	_ = iter.Close()
}

func (c *Client) computeEntries(op *txOp, defs []*indexDef) error {
	if len(op.OldRaw) > 0 {
		var oldDoc bson.D
		if err := bson.Unmarshal(op.OldRaw, &oldDoc); err != nil {
			return err
		}
		op.OldX, op.OldU = buildDocIndexEntries(oldDoc, op.IDKey, defs)
	}
	if !op.IsDelete && len(op.NewRaw) > 0 {
		var newDoc bson.D
		if err := bson.Unmarshal(op.NewRaw, &newDoc); err != nil {
			return err
		}
		op.NewX, op.NewU = buildDocIndexEntries(newDoc, op.IDKey, defs)
	}
	return nil
}

func (c *Client) claimUniqueKeys(ctx context.Context, uTable string, idKey []byte, oldU, newU []indexEntry, ttlSec int32) ([]indexEntry, error) {
	toClaim := diffUniqueEntries(newU, oldU)
	if len(toClaim) == 0 {
		return nil, nil
	}
	ttlClause := ""
	if ttlSec > 0 {
		ttlClause = fmt.Sprintf(" USING TTL %d", ttlSec)
	}
	var claimed []indexEntry
	for _, u := range toClaim {
		m := map[string]any{}
		applied, err := c.session.Query(
			fmt.Sprintf(`INSERT INTO %s (i, k, id) VALUES (?, ?, ?) IF NOT EXISTS%s`, uTable, ttlClause),
			u.i, u.uk, idKey,
		).WithContext(ctx).MapScanCAS(m)
		if err != nil {
			c.releaseUniqueKeys(ctx, uTable, idKey, claimed)
			return nil, err
		}
		curID, _ := m["id"].([]byte)
		if !applied && !bytes.Equal(curID, idKey) {
			c.releaseUniqueKeys(ctx, uTable, idKey, claimed)
			return nil, dupError(u.i)
		}
		if applied {
			claimed = append(claimed, u)
		}
	}
	return claimed, nil
}

func (c *Client) releaseUniqueKeys(ctx context.Context, uTable string, idKey []byte, list []indexEntry) {
	for _, u := range list {
		_, _ = c.session.Query(fmt.Sprintf(`DELETE FROM %s WHERE i = ? AND k = ? IF id = ?`, uTable), u.i, u.uk, idKey).WithContext(ctx).MapScanCAS(map[string]any{})
	}
}

func nonNilBytes(b []byte) []byte {
	if b == nil {
		return []byte{}
	}
	return b
}

func (c *Client) writeIndexEntries(ctx context.Context, xTable string, idKey []byte, oldX, newX []indexEntry, ttlSec int32) error {
	toWrite := newX
	if ttlSec == 0 {
		toWrite = diffIndexEntries(newX, oldX)
	}
	if len(toWrite) == 0 {
		return nil
	}
	ttlClause := ""
	if ttlSec > 0 {
		ttlClause = fmt.Sprintf(" USING TTL %d", ttlSec)
	}
	cql := fmt.Sprintf(`INSERT INTO %s (i, p, c, id) VALUES (?, ?, ?, ?)%s`, xTable, ttlClause)
	// Batch writes in small groups or concurrent unlogged batches for speed.
	for i := 0; i < len(toWrite); i += 32 {
		end := min(i+32, len(toWrite))
		if end-i == 1 {
			e := toWrite[i]
			if err := c.session.Query(cql, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey).WithContext(ctx).Exec(); err != nil {
				return err
			}
			continue
		}
		b := c.session.Batch(gocql.UnloggedBatch).WithContext(ctx)
		for _, e := range toWrite[i:end] {
			b.Query(cql, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey)
		}
		if err := c.session.ExecuteBatch(b); err != nil {
			return err
		}
	}
	return nil
}

func (c *Client) deleteIndexEntries(ctx context.Context, xTable string, idKey []byte, toDel []indexEntry) {
	if len(toDel) == 0 {
		return
	}
	cql := fmt.Sprintf(`DELETE FROM %s WHERE i = ? AND p = ? AND c = ? AND id = ?`, xTable)
	for i := 0; i < len(toDel); i += 32 {
		end := min(i+32, len(toDel))
		if end-i == 1 {
			e := toDel[i]
			_ = c.session.Query(cql, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey).WithContext(ctx).Exec()
			continue
		}
		b := c.session.Batch(gocql.UnloggedBatch).WithContext(ctx)
		for _, e := range toDel[i:end] {
			b.Query(cql, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey)
		}
		_ = c.session.ExecuteBatch(b)
	}
}

func diffIndexEntries(a, b []indexEntry) []indexEntry {
	if len(b) == 0 {
		return a
	}
	bSet := make(map[string]struct{}, len(b))
	for _, e := range b {
		bSet[e.i+"|"+string(e.p)+"|"+string(e.c)] = struct{}{}
	}
	var out []indexEntry
	for _, e := range a {
		if _, ok := bSet[e.i+"|"+string(e.p)+"|"+string(e.c)]; !ok {
			out = append(out, e)
		}
	}
	return out
}

func diffUniqueEntries(a, b []indexEntry) []indexEntry {
	if len(b) == 0 {
		return a
	}
	bSet := make(map[string]struct{}, len(b))
	for _, e := range b {
		bSet[e.i+"|"+string(e.uk)] = struct{}{}
	}
	var out []indexEntry
	for _, e := range a {
		if _, ok := bSet[e.i+"|"+string(e.uk)]; !ok {
			out = append(out, e)
		}
	}
	return out
}

// Session implements MongoDB-compatible StartSession / WithTransaction / EndSession.
type Session struct {
	client *Client
}

func (s *Session) EndSession(context.Context) {}

func (s *Session) WithTransaction(ctx context.Context, fn func(context.Context) (any, error)) (any, error) {
	const maxAttempts = 6
	for attempt := 0; attempt < maxAttempts; attempt++ {
		tx := &txState{
			client:  s.client,
			id:      uuid.NewString(),
			overlay: map[string]*txOp{},
		}
		txCtx := context.WithValue(ctx, txCtxKey{}, tx)
		res, err := fn(txCtx)
		if err != nil {
			return nil, err
		}
		err = s.client.commitTx(ctx, tx)
		if err == nil {
			return res, nil
		}
		if errors.Is(err, errTxConflict) && attempt+1 < maxAttempts {
			time.Sleep(time.Duration(10+rand.IntN(40)) * time.Millisecond)
			continue
		}
		return nil, err
	}
	return nil, errTxConflict
}
