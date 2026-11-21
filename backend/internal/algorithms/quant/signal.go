package quant

import (
	"math"
	"slices"
)

// ---------- Shannon entropy and the index of coincidence ----------

// Diversity measures how spread a stream of events is over its categories (products sold, customers' spend,
// payment methods, weekdays). Entropy is in bits; Evenness is entropy over its maximum (1: perfectly even);
// Effective is 2^H, the number of equally sized categories that would give the same entropy. IoC is the chance
// that two events drawn without replacement fall in the same category (Friedman's index of coincidence; for
// weighted streams Σp², the Herfindahl index); IoCRandom is its value for an even spread (1/K), so IoC/IoCRandom
// above 1 means concentration.
type Diversity struct {
	N          float64 `json:"n"`
	K          int     `json:"k"`
	Entropy    float64 `json:"entropy"`
	MaxEntropy float64 `json:"maxEntropy"`
	Evenness   float64 `json:"evenness"`
	Effective  float64 `json:"effective"`
	IoC        float64 `json:"ioc"`
	IoCRandom  float64 `json:"iocRandom"`
	TopShare   float64 `json:"topShare"`
	Top        string  `json:"top"`
}

// DiversityOf reads counts (or weights) by category; counted is true when they are whole events, so the index of
// coincidence uses n(n−1) as Friedman's does.
func DiversityOf(by map[string]float64, counted bool) Diversity {
	d := Diversity{}
	for k, v := range by {
		if v <= 0 {
			continue
		}
		d.N += v
		d.K++
		if v > d.TopShare || (v == d.TopShare && k < d.Top) {
			d.TopShare, d.Top = v, k
		}
	}
	if d.N == 0 {
		return d
	}
	d.TopShare /= d.N
	var coinc float64
	for _, v := range by {
		if v <= 0 {
			continue
		}
		p := v / d.N
		d.Entropy -= p * math.Log2(p)
		if counted {
			coinc += v * (v - 1)
		} else {
			coinc += p * p
		}
	}
	d.IoC = coinc
	if counted {
		d.IoC = 0
		if d.N > 1 {
			d.IoC = coinc / (d.N * (d.N - 1))
		}
	}
	d.MaxEntropy = math.Log2(float64(d.K))
	if d.K > 1 {
		d.Evenness = d.Entropy / d.MaxEntropy
	} else {
		d.Evenness = 0
	}
	d.Effective = math.Pow(2, d.Entropy)
	d.IoCRandom = 1 / float64(d.K)
	d.Entropy, d.MaxEntropy, d.Evenness, d.Effective, d.IoC, d.IoCRandom, d.TopShare = Round(d.Entropy, 3), Round(d.MaxEntropy, 3), Round(d.Evenness, 3), Round(d.Effective, 2), Round(d.IoC, 4), Round(d.IoCRandom, 4), Round(d.TopShare, 3)
	return d
}

// ---------- Fourier: the periodogram and Fisher's g test ----------

// Cycle is one peak of the periodogram: its period in days and its share of the series' variance.
type Cycle struct {
	Period float64 `json:"period"`
	Share  float64 `json:"share"`
}

type Spectrum struct {
	N      int     `json:"n"`
	Cycles []Cycle `json:"cycles"`
	// G is Fisher's statistic (the largest peak's share of the periodogram) and P its p-value under white noise
	// (the Bonferroni bound m(1−g)^(m−1), exact enough when it matters, below 0.1).
	G float64 `json:"g"`
	P float64 `json:"p"`
}

// Periodogram of a series after removing its mean and a straight-line trend, at the Fourier frequencies k/n
// (k = 1…n/2). The exact DFT is used, as zero-padding to a power of two would smear the weekly peak.
func Periodogram(y []float64) (freq, power []float64) {
	n := len(y)
	x := detrend(y)
	for k := 1; k <= n/2; k++ {
		var re, im float64
		w := 2 * math.Pi * float64(k) / float64(n)
		for t, v := range x {
			re += v * math.Cos(w*float64(t))
			im -= v * math.Sin(w*float64(t))
		}
		freq = append(freq, float64(k)/float64(n))
		power = append(power, (re*re+im*im)/float64(n))
	}
	return freq, power
}

func detrend(y []float64) []float64 {
	n := float64(len(y))
	var st, sy, stt, sty float64
	for t, v := range y {
		ft := float64(t)
		st, sy, stt, sty = st+ft, sy+v, stt+ft*ft, sty+ft*v
	}
	den := n*stt - st*st
	b := 0.0
	if den != 0 {
		b = (n*sty - st*sy) / den
	}
	a := (sy - b*st) / n
	out := make([]float64, len(y))
	for t, v := range y {
		out[t] = v - a - b*float64(t)
	}
	return out
}

// Spectral finds the strongest cycles of a daily series and tests the strongest against white noise.
func Spectral(y []float64, top int) Spectrum {
	freq, power := Periodogram(y)
	s := Spectrum{N: len(y)}
	total := Sum(power)
	if total == 0 {
		return s
	}
	idx := make([]int, len(power))
	for i := range idx {
		idx[i] = i
	}
	slices.SortFunc(idx, func(a, b int) int {
		switch {
		case power[a] > power[b]:
			return -1
		case power[a] < power[b]:
			return 1
		}
		return 0
	})
	for _, i := range idx[:min(top, len(idx))] {
		s.Cycles = append(s.Cycles, Cycle{Period: Round(1/freq[i], 2), Share: Round(power[i]/total, 3)})
	}
	m := float64(len(power))
	s.G = power[idx[0]] / total
	s.P = Round(math.Min(1, m*math.Pow(1-s.G, m-1)), 4)
	s.G = Round(s.G, 4)
	return s
}

// ---------- Wavelets: the Haar MODWT ----------

// WaveletLevel is one scale of the maximal-overlap discrete wavelet transform: changes over Scale days, and the
// share of the series' variance at that scale.
type WaveletLevel struct {
	Scale int     `json:"scale"`
	Share float64 `json:"share"`
}

type Wavelet struct {
	Levels []WaveletLevel `json:"levels"`
	// Smooth is the series smoothed at the coarsest level (the scaling coefficients), the last 60 days.
	Smooth []float64 `json:"smooth"`
	// TrendChange is the smooth's change over its last Scale days of the coarsest level, as a share of its mean.
	TrendChange float64 `json:"trendChange"`
}

// HaarMODWT decomposes a series into J scales (1, 2, 4 … 2^(J−1) days). The wavelet variance at each level
// averages the squared coefficients that do not wrap around the start; it splits the variance by time scale.
func HaarMODWT(y []float64, levels int) Wavelet {
	n := len(y)
	v := slices.Clone(y)
	var w Wavelet
	vars := make([]float64, 0, levels)
	for j := 1; j <= levels; j++ {
		lag := 1 << (j - 1)
		width := 1 << j // the Haar filter's width at this level, from the original series
		if width > n {
			break
		}
		wj, vj := make([]float64, n), make([]float64, n)
		for t := range n {
			prev := v[(t-lag+n)%n]
			wj[t] = (v[t] - prev) / 2
			vj[t] = (v[t] + prev) / 2
		}
		var s float64
		var c int
		for t := width - 1; t < n; t++ {
			s += wj[t] * wj[t]
			c++
		}
		if c > 0 {
			vars = append(vars, s/float64(c))
		}
		v = vj
	}
	total := Sum(vars)
	for j, x := range vars {
		share := 0.0
		if total > 0 {
			share = x / total
		}
		w.Levels = append(w.Levels, WaveletLevel{Scale: 1 << j, Share: Round(share, 3)})
	}
	from := max(0, n-60)
	for _, x := range v[from:] {
		w.Smooth = append(w.Smooth, Round(x, 2))
	}
	if span := 1 << len(vars); n > span {
		m := Mean(v)
		if m != 0 {
			w.TrendChange = Round((v[n-1]-v[n-1-span/2])/m, 3)
		}
	}
	return w
}
