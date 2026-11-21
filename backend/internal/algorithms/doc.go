// Package algorithms holds AnnexOne's algorithms, apart from the app that uses them: the statistics and models of
// AnnexOne AI (aimath.go: forecasting ensemble, demand classes, Croston and TSB, BG/NBD and Gamma-Gamma), and in
// package quant (algorithms/quant) the models of the analytics engine. Nothing here reads the database or knows a
// company; the app (internal/app) shapes the books and asks.
package algorithms
