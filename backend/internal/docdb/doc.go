// Package docdb keeps AnnexOne's documents in ScyllaDB and answers the same calls the app made of MongoDB: Find,
// FindOne, CountDocuments, Distinct, Aggregate, InsertOne, UpdateOne, ReplaceOne, DeleteMany, FindOneAndUpdate,
// BulkWrite, indexes and transactions, with the same filters, updates and pipelines (bson.M, bson.D), the same results
// (mongo.UpdateResult…) and the same errors (mongo.ErrNoDocuments, duplicate keys as code 11000). The app's handlers
// so stay as they were, and the mongo-db branch, which keeps MongoDB, takes the same changes to them.
//
// Storage. Each database is a keyspace and each collection three tables:
//
//   - d_<name>: one row a document, by its _id (k, an order-keeping encoding of the _id, see keys.go): the document
//     itself as BSON (doc), a version that grows with every write (v), and the transaction holding it, if one is (lk).
//   - x_<name>: the index entries. An index is a sorted list of keys; the entries of one index for one value of its
//     first field (most often the company, tid) are one partition (i, p), sorted by the rest of the key (c), so a list
//     of a company's records newest first, or its records of one customer, is one read of one partition, in order.
//     Every collection also gets an index of its _id (spread over idBuckets partitions) and one of its company.
//   - u_<name>: one row a value a unique index holds, claimed with a lightweight transaction (IF NOT EXISTS), so two
//     documents never take one code, email or QR code.
//
// Writes. A document changes by compare-and-set on its version (IF v = ?), so concurrent writes are applied one after
// another as in MongoDB. Index entries for the new version are written before the document and the stale ones removed
// after, so a query never misses a document; a query also checks each document it reads against its filter and its
// entry against the document, so an entry left over for a moment is never returned. Multi-document transactions
// (WithTransaction) lock their documents, write a commit record and then apply it; one cut off part-way is finished
// or undone by whoever meets its locks next, or at start (tx.go).
package docdb
