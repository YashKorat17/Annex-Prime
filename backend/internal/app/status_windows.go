//go:build windows

package app

import (
	"syscall"
	"unsafe"
)

// The status page's measures of the computer on Windows, from kernel32 (no other package needed).
var (
	kernel32         = syscall.NewLazyDLL("kernel32.dll")
	getSystemTimes   = kernel32.NewProc("GetSystemTimes")
	globalMemoryEx   = kernel32.NewProc("GlobalMemoryStatusEx")
	getDiskFreeSpace = kernel32.NewProc("GetDiskFreeSpaceExW")
)

// cpuTimes is the whole computer's idle and total CPU time since it started, in 100 ns ticks; kernel time counts the
// idle time too.
func cpuTimes() (idle, total uint64, ok bool) {
	var i, k, u syscall.Filetime
	if r, _, _ := getSystemTimes.Call(uintptr(unsafe.Pointer(&i)), uintptr(unsafe.Pointer(&k)), uintptr(unsafe.Pointer(&u))); r == 0 {
		return 0, 0, false
	}
	ticks := func(f syscall.Filetime) uint64 { return uint64(f.HighDateTime)<<32 | uint64(f.LowDateTime) }
	return ticks(i), ticks(k) + ticks(u), true
}

// memoryStatusEx is MEMORYSTATUSEX.
type memoryStatusEx struct {
	Length               uint32
	MemoryLoad           uint32
	TotalPhys            uint64
	AvailPhys            uint64
	TotalPageFile        uint64
	AvailPageFile        uint64
	TotalVirtual         uint64
	AvailVirtual         uint64
	AvailExtendedVirtual uint64
}

// memoryUse is the computer's memory and how much of it is in use.
func memoryUse() (total, used uint64, ok bool) {
	m := memoryStatusEx{Length: uint32(unsafe.Sizeof(memoryStatusEx{}))}
	if r, _, _ := globalMemoryEx.Call(uintptr(unsafe.Pointer(&m))); r == 0 {
		return 0, 0, false
	}
	return m.TotalPhys, m.TotalPhys - m.AvailPhys, true
}

// diskUse is the size of the drive holding dir and what is free on it for the API.
func diskUse(dir string) (total, free uint64, ok bool) {
	p, err := syscall.UTF16PtrFromString(dir)
	if err != nil {
		return 0, 0, false
	}
	var avail, size, freeAll uint64
	if r, _, _ := getDiskFreeSpace.Call(uintptr(unsafe.Pointer(p)), uintptr(unsafe.Pointer(&avail)), uintptr(unsafe.Pointer(&size)), uintptr(unsafe.Pointer(&freeAll))); r == 0 {
		return 0, 0, false
	}
	return size, avail, true
}

// loadAverage: Windows keeps none.
func loadAverage() []float64 { return nil }
