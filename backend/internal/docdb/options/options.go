// Package options provides query, update, index, and bulk write options for docdb over ScyllaDB.
package options

// ReturnDocument specifies whether FindOneAndUpdate returns the document before or after the update.
type ReturnDocument int

const (
	Before ReturnDocument = iota
	After
)

// Lister applies option setters onto a target options struct.
type Lister[T any] interface {
	List() []func(*T) error
}

type funcLister[T any] struct {
	fns []func(*T) error
}

func (l *funcLister[T]) List() []func(*T) error { return l.fns }

// FindOptions configures Collection.Find.
type FindOptions struct {
	Sort       any
	Projection any
	Limit      *int64
	Skip       *int64
	BatchSize  *int32
	Hint       any
}

// FindOptionsBuilder builds FindOptions.
type FindOptionsBuilder struct{ funcLister[FindOptions] }

func Find() *FindOptionsBuilder { return &FindOptionsBuilder{} }

func (b *FindOptionsBuilder) SetSort(sort any) *FindOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOptions) error { o.Sort = sort; return nil })
	return b
}
func (b *FindOptionsBuilder) SetProjection(proj any) *FindOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOptions) error { o.Projection = proj; return nil })
	return b
}
func (b *FindOptionsBuilder) SetLimit(limit int64) *FindOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOptions) error { o.Limit = &limit; return nil })
	return b
}
func (b *FindOptionsBuilder) SetSkip(skip int64) *FindOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOptions) error { o.Skip = &skip; return nil })
	return b
}
func (b *FindOptionsBuilder) SetBatchSize(size int32) *FindOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOptions) error { o.BatchSize = &size; return nil })
	return b
}
func (b *FindOptionsBuilder) SetHint(hint any) *FindOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOptions) error { o.Hint = hint; return nil })
	return b
}

// FindOneOptions configures Collection.FindOne.
type FindOneOptions struct {
	Sort       any
	Projection any
	Skip       *int64
	Hint       any
}

// FindOneOptionsBuilder builds FindOneOptions.
type FindOneOptionsBuilder struct{ funcLister[FindOneOptions] }

func FindOne() *FindOneOptionsBuilder { return &FindOneOptionsBuilder{} }

func (b *FindOneOptionsBuilder) SetSort(sort any) *FindOneOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneOptions) error { o.Sort = sort; return nil })
	return b
}
func (b *FindOneOptionsBuilder) SetProjection(proj any) *FindOneOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneOptions) error { o.Projection = proj; return nil })
	return b
}
func (b *FindOneOptionsBuilder) SetSkip(skip int64) *FindOneOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneOptions) error { o.Skip = &skip; return nil })
	return b
}
func (b *FindOneOptionsBuilder) SetHint(hint any) *FindOneOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneOptions) error { o.Hint = hint; return nil })
	return b
}

// CountOptions configures Collection.CountDocuments.
type CountOptions struct {
	Limit *int64
	Hint  any
}

// CountOptionsBuilder builds CountOptions.
type CountOptionsBuilder struct{ funcLister[CountOptions] }

func Count() *CountOptionsBuilder { return &CountOptionsBuilder{} }

func (b *CountOptionsBuilder) SetLimit(limit int64) *CountOptionsBuilder {
	b.fns = append(b.fns, func(o *CountOptions) error { o.Limit = &limit; return nil })
	return b
}
func (b *CountOptionsBuilder) SetHint(hint any) *CountOptionsBuilder {
	b.fns = append(b.fns, func(o *CountOptions) error { o.Hint = hint; return nil })
	return b
}

// UpdateOneOptions configures Collection.UpdateOne.
type UpdateOneOptions struct {
	Upsert       *bool
	ArrayFilters []any
}

// UpdateOneOptionsBuilder builds UpdateOneOptions.
type UpdateOneOptionsBuilder struct{ funcLister[UpdateOneOptions] }

func UpdateOne() *UpdateOneOptionsBuilder { return &UpdateOneOptionsBuilder{} }

func (b *UpdateOneOptionsBuilder) SetUpsert(upsert bool) *UpdateOneOptionsBuilder {
	b.fns = append(b.fns, func(o *UpdateOneOptions) error { o.Upsert = &upsert; return nil })
	return b
}
func (b *UpdateOneOptionsBuilder) SetArrayFilters(af []any) *UpdateOneOptionsBuilder {
	b.fns = append(b.fns, func(o *UpdateOneOptions) error { o.ArrayFilters = af; return nil })
	return b
}

// UpdateManyOptions configures Collection.UpdateMany.
type UpdateManyOptions struct {
	Upsert       *bool
	ArrayFilters []any
}

// UpdateManyOptionsBuilder builds UpdateManyOptions.
type UpdateManyOptionsBuilder struct{ funcLister[UpdateManyOptions] }

func UpdateMany() *UpdateManyOptionsBuilder { return &UpdateManyOptionsBuilder{} }

func (b *UpdateManyOptionsBuilder) SetUpsert(upsert bool) *UpdateManyOptionsBuilder {
	b.fns = append(b.fns, func(o *UpdateManyOptions) error { o.Upsert = &upsert; return nil })
	return b
}
func (b *UpdateManyOptionsBuilder) SetArrayFilters(af []any) *UpdateManyOptionsBuilder {
	b.fns = append(b.fns, func(o *UpdateManyOptions) error { o.ArrayFilters = af; return nil })
	return b
}

// ReplaceOptions configures Collection.ReplaceOne.
type ReplaceOptions struct {
	Upsert *bool
}

// ReplaceOptionsBuilder builds ReplaceOptions.
type ReplaceOptionsBuilder struct{ funcLister[ReplaceOptions] }

func Replace() *ReplaceOptionsBuilder { return &ReplaceOptionsBuilder{} }

func (b *ReplaceOptionsBuilder) SetUpsert(upsert bool) *ReplaceOptionsBuilder {
	b.fns = append(b.fns, func(o *ReplaceOptions) error { o.Upsert = &upsert; return nil })
	return b
}

// InsertManyOptions configures Collection.InsertMany.
type InsertManyOptions struct {
	Ordered *bool
}

// InsertManyOptionsBuilder builds InsertManyOptions.
type InsertManyOptionsBuilder struct{ funcLister[InsertManyOptions] }

func InsertMany() *InsertManyOptionsBuilder { return &InsertManyOptionsBuilder{} }

func (b *InsertManyOptionsBuilder) SetOrdered(ordered bool) *InsertManyOptionsBuilder {
	b.fns = append(b.fns, func(o *InsertManyOptions) error { o.Ordered = &ordered; return nil })
	return b
}

// BulkWriteOptions configures Collection.BulkWrite.
type BulkWriteOptions struct {
	Ordered *bool
}

// BulkWriteOptionsBuilder builds BulkWriteOptions.
type BulkWriteOptionsBuilder struct{ funcLister[BulkWriteOptions] }

func BulkWrite() *BulkWriteOptionsBuilder { return &BulkWriteOptionsBuilder{} }

func (b *BulkWriteOptionsBuilder) SetOrdered(ordered bool) *BulkWriteOptionsBuilder {
	b.fns = append(b.fns, func(o *BulkWriteOptions) error { o.Ordered = &ordered; return nil })
	return b
}

// AggregateOptions configures Collection.Aggregate.
type AggregateOptions struct {
	AllowDiskUse *bool
}

// AggregateOptionsBuilder builds AggregateOptions.
type AggregateOptionsBuilder struct{ funcLister[AggregateOptions] }

func Aggregate() *AggregateOptionsBuilder { return &AggregateOptionsBuilder{} }

func (b *AggregateOptionsBuilder) SetAllowDiskUse(allow bool) *AggregateOptionsBuilder {
	b.fns = append(b.fns, func(o *AggregateOptions) error { o.AllowDiskUse = &allow; return nil })
	return b
}

// FindOneAndUpdateOptions configures Collection.FindOneAndUpdate.
type FindOneAndUpdateOptions struct {
	Sort           any
	Projection     any
	Upsert         *bool
	ReturnDocument *ReturnDocument
}

// FindOneAndUpdateOptionsBuilder builds FindOneAndUpdateOptions.
type FindOneAndUpdateOptionsBuilder struct{ funcLister[FindOneAndUpdateOptions] }

func FindOneAndUpdate() *FindOneAndUpdateOptionsBuilder { return &FindOneAndUpdateOptionsBuilder{} }

func (b *FindOneAndUpdateOptionsBuilder) SetSort(sort any) *FindOneAndUpdateOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneAndUpdateOptions) error { o.Sort = sort; return nil })
	return b
}
func (b *FindOneAndUpdateOptionsBuilder) SetProjection(proj any) *FindOneAndUpdateOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneAndUpdateOptions) error { o.Projection = proj; return nil })
	return b
}
func (b *FindOneAndUpdateOptionsBuilder) SetUpsert(upsert bool) *FindOneAndUpdateOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneAndUpdateOptions) error { o.Upsert = &upsert; return nil })
	return b
}
func (b *FindOneAndUpdateOptionsBuilder) SetReturnDocument(rd ReturnDocument) *FindOneAndUpdateOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneAndUpdateOptions) error { o.ReturnDocument = &rd; return nil })
	return b
}

// FindOneAndDeleteOptions configures Collection.FindOneAndDelete.
type FindOneAndDeleteOptions struct {
	Sort       any
	Projection any
}

// FindOneAndDeleteOptionsBuilder builds FindOneAndDeleteOptions.
type FindOneAndDeleteOptionsBuilder struct{ funcLister[FindOneAndDeleteOptions] }

func FindOneAndDelete() *FindOneAndDeleteOptionsBuilder { return &FindOneAndDeleteOptionsBuilder{} }

func (b *FindOneAndDeleteOptionsBuilder) SetSort(sort any) *FindOneAndDeleteOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneAndDeleteOptions) error { o.Sort = sort; return nil })
	return b
}
func (b *FindOneAndDeleteOptionsBuilder) SetProjection(proj any) *FindOneAndDeleteOptionsBuilder {
	b.fns = append(b.fns, func(o *FindOneAndDeleteOptions) error { o.Projection = proj; return nil })
	return b
}

// IndexOptions configures IndexModel.
type IndexOptions struct {
	Name                    *string
	Unique                  *bool
	PartialFilterExpression any
	ExpireAfterSeconds      *int32
}

// IndexOptionsBuilder builds IndexOptions.
type IndexOptionsBuilder struct{ funcLister[IndexOptions] }

func Index() *IndexOptionsBuilder { return &IndexOptionsBuilder{} }

func (b *IndexOptionsBuilder) SetName(name string) *IndexOptionsBuilder {
	b.fns = append(b.fns, func(o *IndexOptions) error { o.Name = &name; return nil })
	return b
}
func (b *IndexOptionsBuilder) SetUnique(unique bool) *IndexOptionsBuilder {
	b.fns = append(b.fns, func(o *IndexOptions) error { o.Unique = &unique; return nil })
	return b
}
func (b *IndexOptionsBuilder) SetPartialFilterExpression(expr any) *IndexOptionsBuilder {
	b.fns = append(b.fns, func(o *IndexOptions) error { o.PartialFilterExpression = expr; return nil })
	return b
}
func (b *IndexOptionsBuilder) SetExpireAfterSeconds(sec int32) *IndexOptionsBuilder {
	b.fns = append(b.fns, func(o *IndexOptions) error { o.ExpireAfterSeconds = &sec; return nil })
	return b
}
