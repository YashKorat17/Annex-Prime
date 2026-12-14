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
	"golang.org/x/sync/errgroup"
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
	// reads caches raw documents read by ID during this tx attempt to avoid duplicate ScyllaDB reads.
	reads map[string]*txRead
}

type txRead struct {
	raw []byte
	ver int64
}

func txFromContext(ctx context.Context) *txState {
	if tx, ok := ctx.Value(txCtxKey{}).(*txState); ok {
		return tx
	}
	return nil
}

// InTx reports whether ctx carries an active multi-statement transaction.
func InTx(ctx context.Context) bool {
	return txFromContext(ctx) != nil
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

func (tx *txState) getRead(ks, col string, idKey []byte) (*txRead, bool) {
	tx.mu.Lock()
	defer tx.mu.Unlock()
	if tx.reads == nil {
		return nil, false
	}
	r, ok := tx.reads[overlayKey(ks, col, idKey)]
	return r, ok
}

func (tx *txState) putRead(ks, col string, idKey []byte, raw []byte, ver int64) {
	tx.mu.Lock()
	defer tx.mu.Unlock()
	if tx.reads == nil {
		tx.reads = map[string]*txRead{}
	}
	tx.reads[overlayKey(ks, col, idKey)] = &txRead{raw: raw, ver: ver}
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
	tbls, defs, hasTTL, err := c.schema.colInfo(ctx, op.KS, op.Col)
	if err != nil {
		return err
	}
	if err := c.computeEntries(op, defs); err != nil {
		return err
	}
	if !op.IsDelete && hasTTL {
		var doc bson.D
		if err := bson.Unmarshal(op.NewRaw, &doc); err == nil {
			op.TTLSec = docTTLSeconds(doc, defs)
		}
	}

	var claimed []indexEntry
	if op.IsInsert {
		// On inserts, claim unique keys and write secondary index rows concurrently before inserting d_<col>.
		var wg sync.WaitGroup
		var claimErr, writeErr error
		wg.Add(1)
		go func() {
			defer wg.Done()
			claimed, claimErr = c.claimUniqueKeys(ctx, tbls, op.IDKey, op.OldU, op.NewU, op.TTLSec)
		}()
		writeErr = c.writeIndexEntries(ctx, tbls, op.IDKey, op.OldX, op.NewX, op.TTLSec)
		wg.Wait()
		if claimErr != nil {
			if writeErr == nil {
				c.deleteIndexEntries(ctx, tbls, op.IDKey, diffIndexEntries(op.NewX, nil))
			}
			return claimErr
		}
		if writeErr != nil {
			c.releaseUniqueKeys(ctx, tbls, op.IDKey, claimed)
			return writeErr
		}
	} else {
		// 1. Claim new unique keys first (only ones not already held by old document).
		claimed, err = c.claimUniqueKeys(ctx, tbls, op.IDKey, op.OldU, op.NewU, op.TTLSec)
		if err != nil {
			return err
		}

		// 2. Write new index entries BEFORE updating d_<col> so queries never miss the document.
		if err := c.writeIndexEntries(ctx, tbls, op.IDKey, op.OldX, op.NewX, op.TTLSec); err != nil {
			c.releaseUniqueKeys(ctx, tbls, op.IDKey, claimed)
			return err
		}
	}
	claimedU := claimed

	// 3. Apply CAS on d_<col>.
	var applied bool
	if op.IsInsert {
		if op.TTLSec > 0 {
			applied, err = c.session.Query(tbls.qInsertDocTTL, op.IDKey, op.NewRaw, int64(1), "", op.TTLSec).WithContext(ctx).MapScanCAS(map[string]any{})
		} else {
			applied, err = c.session.Query(tbls.qInsertDoc, op.IDKey, op.NewRaw, int64(1), "").WithContext(ctx).MapScanCAS(map[string]any{})
		}
		if err == nil && !applied {
			c.releaseUniqueKeys(ctx, tbls, op.IDKey, claimedU)
			c.deleteIndexEntries(ctx, tbls, op.IDKey, diffIndexEntries(op.NewX, nil))
			return dupError("_id_1")
		}
	} else if op.IsDelete {
		m := map[string]any{}
		applied, err = c.session.Query(tbls.qDeleteDoc, op.IDKey, op.ExpectVer).WithContext(ctx).MapScanCAS(m)
		if err == nil && !applied {
			if prevLK, _ := m["lk"].(string); prevLK != "" {
				mVer, _ := m["v"].(int64)
				_ = c.resolveStaleLock(ctx, op.KS, tbls, op.IDKey, mVer, prevLK)
			}
			c.releaseUniqueKeys(ctx, tbls, op.IDKey, claimedU)
			return errTxConflict
		}
	} else {
		m := map[string]any{}
		if op.TTLSec > 0 {
			applied, err = c.session.Query(tbls.qUpdateDocTTL, op.TTLSec, op.NewRaw, op.ExpectVer+1, op.IDKey, op.ExpectVer).WithContext(ctx).MapScanCAS(m)
		} else {
			applied, err = c.session.Query(tbls.qUpdateDoc, op.NewRaw, op.ExpectVer+1, op.IDKey, op.ExpectVer).WithContext(ctx).MapScanCAS(m)
		}
		if err == nil && !applied {
			if prevLK, _ := m["lk"].(string); prevLK != "" {
				mVer, _ := m["v"].(int64)
				_ = c.resolveStaleLock(ctx, op.KS, tbls, op.IDKey, mVer, prevLK)
			}
			c.releaseUniqueKeys(ctx, tbls, op.IDKey, claimedU)
			c.deleteIndexEntries(ctx, tbls, op.IDKey, diffIndexEntries(op.NewX, op.OldX))
			return errTxConflict
		}
	}
	if err != nil {
		c.releaseUniqueKeys(ctx, tbls, op.IDKey, claimedU)
		return err
	}

	// 4. Clean up stale index entries and stale unique keys after d_<col> committed (concurrently when both exist).
	delX := diffIndexEntries(op.OldX, op.NewX)
	relU := diffUniqueEntries(op.OldU, op.NewU)
	if len(delX) > 0 && len(relU) > 0 {
		var wg sync.WaitGroup
		wg.Add(1)
		go func() {
			defer wg.Done()
			c.deleteIndexEntries(ctx, tbls, op.IDKey, delX)
		}()
		c.releaseUniqueKeys(ctx, tbls, op.IDKey, relU)
		wg.Wait()
	} else {
		c.deleteIndexEntries(ctx, tbls, op.IDKey, delX)
		c.releaseUniqueKeys(ctx, tbls, op.IDKey, relU)
	}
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
	opTables := make([]colTables, len(tx.ops))
	for i, op := range tx.ops {
		tbls, defs, hasTTL, err := c.schema.colInfo(ctx, op.KS, op.Col)
		if err != nil {
			return err
		}
		opTables[i] = tbls
		if err := c.computeEntries(op, defs); err != nil {
			return err
		}
		if !op.IsDelete && hasTTL {
			var doc bson.D
			if bson.Unmarshal(op.NewRaw, &doc) == nil {
				op.TTLSec = docTTLSeconds(doc, defs)
			}
		}
	}

	// 1. Claim unique keys across all ops (in parallel when multiple ops exist).
	type claimedRec struct {
		tbls  colTables
		idKey []byte
		list  []indexEntry
	}
	var allClaimed []claimedRec
	var claimMu sync.Mutex
	rollbackClaims := func() {
		for _, cl := range allClaimed {
			c.releaseUniqueKeys(ctx, cl.tbls, cl.idKey, cl.list)
		}
	}
	cg, cgctx := errgroup.WithContext(ctx)
	cg.SetLimit(16)
	for i, op := range tx.ops {
		if len(diffUniqueEntries(op.NewU, op.OldU)) == 0 {
			continue
		}
		i, op := i, op
		cg.Go(func() error {
			cl, err := c.claimUniqueKeys(cgctx, opTables[i], op.IDKey, op.OldU, op.NewU, op.TTLSec)
			if err != nil {
				return err
			}
			if len(cl) > 0 {
				claimMu.Lock()
				allClaimed = append(allClaimed, claimedRec{tbls: opTables[i], idKey: op.IDKey, list: cl})
				claimMu.Unlock()
			}
			return nil
		})
	}
	if err := cg.Wait(); err != nil {
		rollbackClaims()
		return err
	}

	// 2. Acquire document locks in d_<col> for every op in parallel.
	type lockedOp struct {
		op   *txOp
		tbls colTables
	}
	var lockedOps []lockedOp
	var lockMu sync.Mutex
	rollbackLocks := func() {
		rctx, rcancel := context.WithTimeout(context.WithoutCancel(ctx), 5*time.Second)
		defer rcancel()
		rg, rgctx := errgroup.WithContext(rctx)
		rg.SetLimit(16)
		for _, l := range lockedOps {
			l := l
			rg.Go(func() error {
				if l.op.IsInsert {
					_, _ = c.session.Query(l.tbls.qUnlockDelDoc, l.op.IDKey, tx.id).WithContext(rgctx).MapScanCAS(map[string]any{})
				} else {
					_, _ = c.session.Query(l.tbls.qUnlockUpdDoc, l.op.IDKey, tx.id).WithContext(rgctx).MapScanCAS(map[string]any{})
				}
				return nil
			})
		}
		_ = rg.Wait()
		rollbackClaims()
	}

	lg, lgctx := errgroup.WithContext(ctx)
	lg.SetLimit(16)
	for i, op := range tx.ops {
		i, op := i, op
		tbls := opTables[i]
		lg.Go(func() error {
			if op.IsInsert {
				m := map[string]any{}
				applied, err := c.session.Query(tbls.qLockInsertDoc, op.IDKey, []byte{}, tx.id).WithContext(lgctx).MapScanCAS(m)
				if err != nil {
					return err
				}
				if !applied {
					if plk, _ := m["lk"].(string); plk != "" {
						mVer, _ := m["v"].(int64)
						_ = c.resolveStaleLock(lgctx, coordKS, tbls, op.IDKey, mVer, plk)
					}
					return dupError("_id_1")
				}
			} else {
				m := map[string]any{}
				applied, err := c.session.Query(tbls.qLockUpdateDoc, tx.id, op.IDKey, op.ExpectVer).WithContext(lgctx).MapScanCAS(m)
				if err != nil {
					return err
				}
				if !applied {
					if plk, _ := m["lk"].(string); plk != "" {
						mVer, _ := m["v"].(int64)
						_ = c.resolveStaleLock(lgctx, coordKS, tbls, op.IDKey, mVer, plk)
					}
					return errTxConflict
				}
			}
			lockMu.Lock()
			lockedOps = append(lockedOps, lockedOp{op: op, tbls: tbls})
			lockMu.Unlock()
			return nil
		})
	}
	if err := lg.Wait(); err != nil {
		rollbackLocks()
		return err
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
	applyOne := func(qctx context.Context, op *txOp) error {
		tbls, defs, _, err := c.schema.colInfo(qctx, op.KS, op.Col)
		if err != nil {
			return err
		}
		if len(op.OldX) == 0 && len(op.NewX) == 0 {
			_ = c.computeEntries(op, defs)
		}
		if err := c.writeIndexEntries(qctx, tbls, op.IDKey, op.OldX, op.NewX, op.TTLSec); err != nil {
			return err
		}
		if op.IsDelete {
			_, err = c.session.Query(tbls.qCommitDelDoc, op.IDKey, txID).WithContext(qctx).MapScanCAS(map[string]any{})
		} else if op.TTLSec > 0 {
			_, err = c.session.Query(tbls.qCommitUpdDocTTL, op.TTLSec, op.NewRaw, op.ExpectVer+1, op.IDKey, txID).WithContext(qctx).MapScanCAS(map[string]any{})
		} else {
			_, err = c.session.Query(tbls.qCommitUpdDoc, op.NewRaw, op.ExpectVer+1, op.IDKey, txID).WithContext(qctx).MapScanCAS(map[string]any{})
		}
		if err != nil {
			return err
		}
		delX := diffIndexEntries(op.OldX, op.NewX)
		relU := diffUniqueEntries(op.OldU, op.NewU)
		if len(delX) > 0 && len(relU) > 0 {
			var wg sync.WaitGroup
			wg.Add(1)
			go func() {
				defer wg.Done()
				c.deleteIndexEntries(qctx, tbls, op.IDKey, delX)
			}()
			c.releaseUniqueKeys(qctx, tbls, op.IDKey, relU)
			wg.Wait()
		} else {
			c.deleteIndexEntries(qctx, tbls, op.IDKey, delX)
			c.releaseUniqueKeys(qctx, tbls, op.IDKey, relU)
		}
		return nil
	}
	if len(ops) == 1 {
		if err := applyOne(ctx, ops[0]); err != nil {
			return err
		}
	} else {
		g, gctx := errgroup.WithContext(ctx)
		g.SetLimit(16)
		for _, op := range ops {
			op := op
			g.Go(func() error { return applyOne(gctx, op) })
		}
		if err := g.Wait(); err != nil {
			return err
		}
	}
	_ = c.session.Query(fmt.Sprintf(`DELETE FROM %s.z_tx WHERE id = ?`, coordKS), txID).WithContext(ctx).Exec()
	return nil
}

// resolveStaleLock finishes a committed tx or cleans up an expired or missing uncommitted lock.
func (c *Client) resolveStaleLock(ctx context.Context, coordKS string, tbls colTables, idKey []byte, rowVer int64, txID string) error {
	if txID == "" {
		return nil
	}
	unlock := func() {
		if rowVer == 0 {
			_, _ = c.session.Query(tbls.qUnlockDelDoc, idKey, txID).WithContext(ctx).MapScanCAS(map[string]any{})
			return
		}
		_, _ = c.session.Query(tbls.qUnlockUpdDoc, idKey, txID).WithContext(ctx).MapScanCAS(map[string]any{})
	}
	var state string
	var opsRaw []byte
	var exp time.Time
	err := c.session.Query(fmt.Sprintf(`SELECT state, ops, exp FROM %s.z_tx WHERE id = ?`, coordKS), txID).WithContext(ctx).Scan(&state, &opsRaw, &exp)
	if err != nil {
		if errors.Is(err, gocql.ErrNotFound) {
			unlock()
		}
		return nil
	}
	if state == "committed" {
		var wrap struct {
			Ops []*txOp `bson:"ops"`
		}
		if bson.Unmarshal(opsRaw, &wrap) == nil && len(wrap.Ops) > 0 {
			return c.finishCommittedTx(ctx, coordKS, txID, wrap.Ops)
		}
		return nil
	}
	if time.Now().UTC().After(exp) {
		applied, _ := c.session.Query(fmt.Sprintf(`UPDATE %s.z_tx SET state = 'aborted' WHERE id = ? IF state = ?`, coordKS), txID, state).WithContext(ctx).MapScanCAS(map[string]any{})
		if applied || state == "aborted" {
			unlock()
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

func (c *Client) claimUniqueKeys(ctx context.Context, tbls colTables, idKey []byte, oldU, newU []indexEntry, ttlSec int32) ([]indexEntry, error) {
	toClaim := diffUniqueEntries(newU, oldU)
	if len(toClaim) == 0 {
		return nil, nil
	}
	if len(toClaim) == 1 {
		u := toClaim[0]
		m := map[string]any{}
		var applied bool
		var err error
		if ttlSec > 0 {
			applied, err = c.session.Query(tbls.qClaimUTTL, u.i, u.uk, idKey, ttlSec).WithContext(ctx).MapScanCAS(m)
		} else {
			applied, err = c.session.Query(tbls.qClaimU, u.i, u.uk, idKey).WithContext(ctx).MapScanCAS(m)
		}
		if err != nil {
			return nil, err
		}
		curID, _ := m["id"].([]byte)
		if !applied && !bytes.Equal(curID, idKey) {
			return nil, dupError(u.i)
		}
		if applied {
			return []indexEntry{u}, nil
		}
		return nil, nil
	}
	var claimMu sync.Mutex
	var claimed []indexEntry
	g, gctx := errgroup.WithContext(ctx)
	g.SetLimit(8)
	for _, u := range toClaim {
		u := u
		g.Go(func() error {
			m := map[string]any{}
			var applied bool
			var err error
			if ttlSec > 0 {
				applied, err = c.session.Query(tbls.qClaimUTTL, u.i, u.uk, idKey, ttlSec).WithContext(gctx).MapScanCAS(m)
			} else {
				applied, err = c.session.Query(tbls.qClaimU, u.i, u.uk, idKey).WithContext(gctx).MapScanCAS(m)
			}
			if err != nil {
				return err
			}
			curID, _ := m["id"].([]byte)
			if !applied && !bytes.Equal(curID, idKey) {
				return dupError(u.i)
			}
			if applied {
				claimMu.Lock()
				claimed = append(claimed, u)
				claimMu.Unlock()
			}
			return nil
		})
	}
	if err := g.Wait(); err != nil {
		c.releaseUniqueKeys(ctx, tbls, idKey, claimed)
		return nil, err
	}
	return claimed, nil
}

func (c *Client) releaseUniqueKeys(ctx context.Context, tbls colTables, idKey []byte, list []indexEntry) {
	if len(list) == 0 {
		return
	}
	if len(list) == 1 {
		_, _ = c.session.Query(tbls.qReleaseU, list[0].i, list[0].uk, idKey).WithContext(ctx).MapScanCAS(map[string]any{})
		return
	}
	g, gctx := errgroup.WithContext(ctx)
	g.SetLimit(8)
	for _, u := range list {
		g.Go(func() error {
			_, _ = c.session.Query(tbls.qReleaseU, u.i, u.uk, idKey).WithContext(gctx).MapScanCAS(map[string]any{})
			return nil
		})
	}
	_ = g.Wait()
}

func nonNilBytes(b []byte) []byte {
	if b == nil {
		return []byte{}
	}
	return b
}

func groupByIndexPartition(entries []indexEntry) [][]indexEntry {
	byPart := make(map[string][]indexEntry, len(entries))
	order := make([]string, 0, len(entries))
	for _, e := range entries {
		pk := e.i + "\x00" + string(e.p)
		if _, ok := byPart[pk]; !ok {
			order = append(order, pk)
		}
		byPart[pk] = append(byPart[pk], e)
	}
	groups := make([][]indexEntry, len(order))
	for i, pk := range order {
		groups[i] = byPart[pk]
	}
	return groups
}

func (c *Client) writeIndexEntries(ctx context.Context, tbls colTables, idKey []byte, oldX, newX []indexEntry, ttlSec int32) error {
	toWrite := newX
	if ttlSec == 0 {
		toWrite = diffIndexEntries(newX, oldX)
	}
	if len(toWrite) == 0 {
		return nil
	}
	execOne := func(qctx context.Context, e indexEntry) error {
		if ttlSec > 0 {
			return c.session.Query(tbls.qWriteXTTL, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey, ttlSec).WithContext(qctx).Exec()
		}
		return c.session.Query(tbls.qWriteX, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey).WithContext(qctx).Exec()
	}
	if len(toWrite) == 1 {
		return execOne(ctx, toWrite[0])
	}
	if len(toWrite) <= 32 {
		b := c.session.Batch(gocql.UnloggedBatch).WithContext(ctx)
		for _, e := range toWrite {
			if ttlSec > 0 {
				b.Query(tbls.qWriteXTTL, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey, ttlSec)
			} else {
				b.Query(tbls.qWriteX, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey)
			}
		}
		return c.session.ExecuteBatch(b)
	}
	// Group by partition (i, p) so large batches hit each ScyllaDB partition together.
	groups := groupByIndexPartition(toWrite)
	execGroup := func(qctx context.Context, part []indexEntry) error {
		if len(part) == 1 {
			return execOne(qctx, part[0])
		}
		for i := 0; i < len(part); i += 32 {
			end := min(i+32, len(part))
			if end-i == 1 {
				if err := execOne(qctx, part[i]); err != nil {
					return err
				}
				continue
			}
			b := c.session.Batch(gocql.UnloggedBatch).WithContext(qctx)
			for _, e := range part[i:end] {
				if ttlSec > 0 {
					b.Query(tbls.qWriteXTTL, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey, ttlSec)
				} else {
					b.Query(tbls.qWriteX, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey)
				}
			}
			if err := c.session.ExecuteBatch(b); err != nil {
				return err
			}
		}
		return nil
	}
	if len(groups) == 1 {
		return execGroup(ctx, groups[0])
	}
	g, gctx := errgroup.WithContext(ctx)
	g.SetLimit(8)
	for _, grp := range groups {
		g.Go(func() error { return execGroup(gctx, grp) })
	}
	return g.Wait()
}

func (c *Client) deleteIndexEntries(ctx context.Context, tbls colTables, idKey []byte, toDel []indexEntry) {
	if len(toDel) == 0 {
		return
	}
	if len(toDel) == 1 {
		e := toDel[0]
		_ = c.session.Query(tbls.qDeleteX, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey).WithContext(ctx).Exec()
		return
	}
	if len(toDel) <= 32 {
		b := c.session.Batch(gocql.UnloggedBatch).WithContext(ctx)
		for _, e := range toDel {
			b.Query(tbls.qDeleteX, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey)
		}
		_ = c.session.ExecuteBatch(b)
		return
	}
	groups := groupByIndexPartition(toDel)
	execGroup := func(qctx context.Context, part []indexEntry) error {
		if len(part) == 1 {
			e := part[0]
			_ = c.session.Query(tbls.qDeleteX, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey).WithContext(qctx).Exec()
			return nil
		}
		for i := 0; i < len(part); i += 32 {
			end := min(i+32, len(part))
			if end-i == 1 {
				e := part[i]
				_ = c.session.Query(tbls.qDeleteX, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey).WithContext(qctx).Exec()
				continue
			}
			b := c.session.Batch(gocql.UnloggedBatch).WithContext(qctx)
			for _, e := range part[i:end] {
				b.Query(tbls.qDeleteX, e.i, nonNilBytes(e.p), nonNilBytes(e.c), idKey)
			}
			_ = c.session.ExecuteBatch(b)
		}
		return nil
	}
	if len(groups) == 1 {
		_ = execGroup(ctx, groups[0])
		return
	}
	g, gctx := errgroup.WithContext(ctx)
	g.SetLimit(8)
	for _, grp := range groups {
		g.Go(func() error { return execGroup(gctx, grp) })
	}
	_ = g.Wait()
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
	const maxAttempts = 12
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
			time.Sleep(time.Duration(5+rand.IntN(25)) * time.Millisecond)
			continue
		}
		return nil, err
	}
	return nil, errTxConflict
}
