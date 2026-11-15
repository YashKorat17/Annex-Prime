//go:build !windows && !linux

package app

// The status page shows the computer's load on Windows and Linux only; elsewhere it says it is not known.

func cpuTimes() (idle, total uint64, ok bool)          { return 0, 0, false }
func memoryUse() (total, used uint64, ok bool)         { return 0, 0, false }
func diskUse(dir string) (total, free uint64, ok bool) { return 0, 0, false }
func loadAverage() []float64                           { return nil }
