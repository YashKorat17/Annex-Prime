package docdb

import (
	"errors"
	"fmt"

	"go.mongodb.org/mongo-driver/v2/mongo"
)

// ErrNoDocuments is returned by SingleResult.Decode / Raw when no matching document exists,
// matching mongo.ErrNoDocuments so existing handlers keep working unchanged.
var ErrNoDocuments = mongo.ErrNoDocuments

func errorf(format string, args ...any) error {
	return fmt.Errorf("docdb: "+format, args...)
}

// dupError returns a MongoDB-compatible E11000 WriteException so mongo.IsDuplicateKeyError(err)
// and takenMessage(err) recognise duplicate-key conflicts by index name.
func dupError(indexName string) error {
	return mongo.WriteException{
		WriteErrors: []mongo.WriteError{{
			Code:    11000,
			Message: fmt.Sprintf("E11000 duplicate key error index: %s", indexName),
		}},
	}
}

// bulkDupError returns a BulkWriteException when one or more unordered bulk writes hit unique keys.
func bulkDupError(errs []mongo.BulkWriteError) error {
	return mongo.BulkWriteException{WriteErrors: errs}
}

// IsTimeout reports whether err represents a context timeout or deadline exceeded.
func IsTimeout(err error) bool {
	return errors.Is(err, errTimeout) || mongo.IsTimeout(err)
}

var errTimeout = errors.New("docdb timeout")
