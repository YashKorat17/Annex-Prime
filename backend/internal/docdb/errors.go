package docdb

import (
	"context"
	"errors"
	"fmt"
)

// ErrNoDocuments is returned by SingleResult.Decode / Raw when no matching document exists.
var ErrNoDocuments = errors.New("docdb: no documents in result")

func errorf(format string, args ...any) error {
	return fmt.Errorf("docdb: "+format, args...)
}

// WriteError describes a single write error (Code 11000 for unique index violations).
type WriteError struct {
	Code    int
	Message string
}

func (e WriteError) Error() string { return e.Message }

// WriteException is returned when a single write fails on a unique constraint.
type WriteException struct {
	WriteErrors []WriteError
}

func (e WriteException) Error() string {
	if len(e.WriteErrors) > 0 {
		return e.WriteErrors[0].Message
	}
	return "docdb: write exception"
}

// BulkWriteError describes one failed write within InsertMany or BulkWrite.
type BulkWriteError struct {
	WriteError
	Index int
}

// BulkWriteException aggregates write errors from InsertMany or BulkWrite.
type BulkWriteException struct {
	WriteErrors []BulkWriteError
}

func (e BulkWriteException) Error() string {
	if len(e.WriteErrors) > 0 {
		return e.WriteErrors[0].Message
	}
	return "docdb: bulk write exception"
}

func dupError(indexName string) error {
	return WriteException{
		WriteErrors: []WriteError{{
			Code:    11000,
			Message: fmt.Sprintf("duplicate key error index: %s", indexName),
		}},
	}
}

func bulkDupError(errs []BulkWriteError) error {
	return BulkWriteException{WriteErrors: errs}
}

// IsDuplicateKeyError reports whether err is a unique constraint conflict (Code 11000).
func IsDuplicateKeyError(err error) bool {
	var we WriteException
	if errors.As(err, &we) {
		for _, e := range we.WriteErrors {
			if e.Code == 11000 {
				return true
			}
		}
	}
	var bwe BulkWriteException
	if errors.As(err, &bwe) {
		for _, e := range bwe.WriteErrors {
			if e.Code == 11000 {
				return true
			}
		}
	}
	return false
}

// IsTimeout reports whether err represents a context timeout or deadline exceeded.
func IsTimeout(err error) bool {
	return errors.Is(err, errTimeout) || errors.Is(err, context.DeadlineExceeded)
}

var errTimeout = errors.New("docdb timeout")
