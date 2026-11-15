//go:build linux

package app

import (
	"os"
	"strconv"
	"strings"
	"syscall"
)

// The status page's measures of the computer on Linux (the Docker image), from /proc and statfs.

// cpuTimes is the whole computer's idle (with I/O wait) and total CPU time since it started, in clock ticks.
func cpuTimes() (idle, total uint64, ok bool) {
	raw, err := os.ReadFile("/proc/stat")
	if err != nil {
		return 0, 0, false
	}
	line, _, _ := strings.Cut(string(raw), "\n")
	f := strings.Fields(line)
	if len(f) < 6 || f[0] != "cpu" {
		return 0, 0, false
	}
	for i, v := range f[1:] {
		n, err := strconv.ParseUint(v, 10, 64)
		if err != nil {
			return 0, 0, false
		}
		// guest and guest_nice (9th and 10th) are already counted in user and nice.
		if i < 8 {
			total += n
		}
		if i == 3 || i == 4 {
			idle += n
		}
	}
	return idle, total, true
}

// memoryUse is the computer's memory and how much of it is in use (all but what is available).
func memoryUse() (total, used uint64, ok bool) {
	raw, err := os.ReadFile("/proc/meminfo")
	if err != nil {
		return 0, 0, false
	}
	var avail uint64
	for _, line := range strings.Split(string(raw), "\n") {
		f := strings.Fields(line)
		if len(f) < 2 {
			continue
		}
		n, err := strconv.ParseUint(f[1], 10, 64)
		if err != nil {
			continue
		}
		switch f[0] {
		case "MemTotal:":
			total = n * 1024
		case "MemAvailable:":
			avail = n * 1024
		}
	}
	if total == 0 || avail > total {
		return 0, 0, false
	}
	return total, total - avail, true
}

// diskUse is the size of the file system holding dir and what is free on it for the API.
func diskUse(dir string) (total, free uint64, ok bool) {
	var s syscall.Statfs_t
	if syscall.Statfs(dir, &s) != nil {
		return 0, 0, false
	}
	return s.Blocks * uint64(s.Bsize), s.Bavail * uint64(s.Bsize), true
}

// loadAverage is the 1, 5 and 15 minute load averages.
func loadAverage() []float64 {
	raw, err := os.ReadFile("/proc/loadavg")
	if err != nil {
		return nil
	}
	f := strings.Fields(string(raw))
	if len(f) < 3 {
		return nil
	}
	out := make([]float64, 0, 3)
	for _, v := range f[:3] {
		n, err := strconv.ParseFloat(v, 64)
		if err != nil {
			return nil
		}
		out = append(out, n)
	}
	return out
}
