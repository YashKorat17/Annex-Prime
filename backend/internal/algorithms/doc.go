// Package algorithms holds AnnexOne's algorithms, apart from the app that uses them: the statistics and models of
// AnnexOne AI (aimath.go: forecasting ensemble, demand classes, Croston and TSB, BG/NBD and Gamma-Gamma), and in
// package quant (algorithms/quant) the models of the analytics engine, and the books' own rules (settle.go: which
// bills a party's payments paid, and when a customer's dues call for a reminder). Nothing here reads the database or knows a
// company; the app (internal/app) shapes the books and asks.
package algorithms
