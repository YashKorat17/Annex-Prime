package docdb

import (
	"annexprime/backend/internal/docdb/options"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// Pipeline represents an aggregation pipeline of BSON stages.
type Pipeline []bson.D

// IndexModel defines a secondary or unique index on a ScyllaDB-backed collection.
type IndexModel struct {
	Keys    any
	Options options.Lister[options.IndexOptions]
}

// WriteModel represents one write operation in BulkWrite.
type WriteModel interface {
	isWriteModel()
}

type InsertOneModel struct{ Document any }

func (InsertOneModel) isWriteModel() {}
func NewInsertOneModel() *InsertOneModel { return &InsertOneModel{} }
func (m *InsertOneModel) SetDocument(d any) *InsertOneModel {
	m.Document = d
	return m
}

type UpdateOneModel struct {
	Filter       any
	Update       any
	Upsert       *bool
	ArrayFilters []any
}

func (UpdateOneModel) isWriteModel() {}
func NewUpdateOneModel() *UpdateOneModel { return &UpdateOneModel{} }
func (m *UpdateOneModel) SetFilter(f any) *UpdateOneModel { m.Filter = f; return m }
func (m *UpdateOneModel) SetUpdate(u any) *UpdateOneModel { m.Update = u; return m }
func (m *UpdateOneModel) SetUpsert(b bool) *UpdateOneModel { m.Upsert = &b; return m }
func (m *UpdateOneModel) SetArrayFilters(af []any) *UpdateOneModel {
	m.ArrayFilters = af
	return m
}

type UpdateManyModel struct {
	Filter any
	Update any
	Upsert *bool
}

func (UpdateManyModel) isWriteModel() {}
func NewUpdateManyModel() *UpdateManyModel { return &UpdateManyModel{} }
func (m *UpdateManyModel) SetFilter(f any) *UpdateManyModel { m.Filter = f; return m }
func (m *UpdateManyModel) SetUpdate(u any) *UpdateManyModel { m.Update = u; return m }
func (m *UpdateManyModel) SetUpsert(b bool) *UpdateManyModel { m.Upsert = &b; return m }

type ReplaceOneModel struct {
	Filter      any
	Replacement any
	Upsert      *bool
}

func (ReplaceOneModel) isWriteModel() {}
func NewReplaceOneModel() *ReplaceOneModel { return &ReplaceOneModel{} }
func (m *ReplaceOneModel) SetFilter(f any) *ReplaceOneModel      { m.Filter = f; return m }
func (m *ReplaceOneModel) SetReplacement(r any) *ReplaceOneModel { m.Replacement = r; return m }
func (m *ReplaceOneModel) SetUpsert(b bool) *ReplaceOneModel     { m.Upsert = &b; return m }

type DeleteOneModel struct{ Filter any }

func (DeleteOneModel) isWriteModel() {}
func NewDeleteOneModel() *DeleteOneModel { return &DeleteOneModel{} }
func (m *DeleteOneModel) SetFilter(f any) *DeleteOneModel { m.Filter = f; return m }

type DeleteManyModel struct{ Filter any }

func (DeleteManyModel) isWriteModel() {}
func NewDeleteManyModel() *DeleteManyModel { return &DeleteManyModel{} }
func (m *DeleteManyModel) SetFilter(f any) *DeleteManyModel { m.Filter = f; return m }

// Result types returned by Collection write methods.
type InsertOneResult struct{ InsertedID any }
type InsertManyResult struct{ InsertedIDs []any }
type UpdateResult struct {
	MatchedCount  int64
	ModifiedCount int64
	UpsertedCount int64
	UpsertedID    any
}
type DeleteResult struct{ DeletedCount int64 }
type BulkWriteResult struct {
	InsertedCount int64
	MatchedCount  int64
	ModifiedCount int64
	DeletedCount  int64
	UpsertedCount int64
	UpsertedIDs   map[int64]any
}
