package quant

import (
	"math"
	"slices"
)

// ---------- Kalman filter: the local linear trend model ----------

// KalmanFit is a series seen through the local linear trend model
//
//	y_t = level_t + ε,  level_t+1 = level_t + slope_t + η,  slope_t+1 = slope_t + ζ
//
// with the three noise variances fitted by maximum likelihood (the prediction error decomposition). Missing days
// (NaN) are predicted through, not updated, so it reads irregular series such as the fine rate as they are.
type KalmanFit struct {
	Level   float64 `json:"level"`
	Slope   float64 `json:"slope"`
	SlopeSE float64 `json:"slopeSe"`
	// Signal is the level noise over the observation noise: near 0 a steady level, large a level that moves with every day.
	Signal float64   `json:"signal"`
	Next   float64   `json:"next"` // the next day's forecast
	NextSE float64   `json:"nextSe"`
	Sum    float64   `json:"sum"` // the next H days added up, with its standard error
	SumSE  float64   `json:"sumSe"`
	H      int       `json:"h"`
	LogLik float64   `json:"logLik"`
	Path   []float64 `json:"path"` // the filtered level, the last 60 days
}

type kalmanState struct {
	a [2]float64
	p [2][2]float64
}

// kalmanRun filters y (scaled) with variances r (observation), ql (level), qs (slope); trend false fixes the slope at 0.
func kalmanRun(y []float64, r, ql, qs float64, trend bool, keep bool) (ll float64, st kalmanState, path []float64) {
	first := -1
	for i, v := range y {
		if !math.IsNaN(v) {
			first = i
			break
		}
	}
	if first < 0 {
		return math.Inf(-1), st, nil
	}
	st.a = [2]float64{y[first], 0}
	big := 1e4
	st.p = [2][2]float64{{big, 0}, {0, 0}}
	if trend {
		st.p[1][1] = big
	}
	seen := 0
	for t := first; t < len(y); t++ {
		if t > first {
			// Predict: a = T·a, P = T·P·Tᵀ + Q with T = [[1,1],[0,1]].
			a0, a1 := st.a[0]+st.a[1], st.a[1]
			p00 := st.p[0][0] + st.p[0][1] + st.p[1][0] + st.p[1][1] + ql
			p01 := st.p[0][1] + st.p[1][1]
			p11 := st.p[1][1]
			if trend {
				p11 += qs
			}
			st.a = [2]float64{a0, a1}
			st.p = [2][2]float64{{p00, p01}, {p01, p11}}
		}
		if v := y[t]; !math.IsNaN(v) {
			e := v - st.a[0]
			f := st.p[0][0] + r
			k0, k1 := st.p[0][0]/f, st.p[1][0]/f
			if seen >= 2 || (!trend && seen >= 1) {
				ll += -0.5 * (math.Log(2*math.Pi*f) + e*e/f)
			}
			seen++
			st.a[0] += k0 * e
			st.a[1] += k1 * e
			p00, p01, p11 := st.p[0][0], st.p[0][1], st.p[1][1]
			st.p = [2][2]float64{{p00 - k0*p00, p01 - k0*p01}, {p01 - k0*p01, p11 - k1*p01}}
		}
		if keep {
			path = append(path, st.a[0])
		}
	}
	return ll, st, path
}

// Kalman fits the model to y (NaN for a day without a reading) and forecasts h days. trend false gives the local
// level model (a random walk seen through noise), right for a price.
func Kalman(y []float64, h int, trend bool) KalmanFit {
	obs := []float64{}
	for _, v := range y {
		if !math.IsNaN(v) {
			obs = append(obs, v)
		}
	}
	scale := Std(obs)
	if scale == 0 {
		scale = math.Max(1, math.Abs(Mean(obs)))
	}
	z := make([]float64, len(y))
	for i, v := range y {
		z[i] = v / scale
	}
	nll := func(p []float64) float64 {
		qs := 0.0
		if trend {
			qs = math.Exp(p[2])
		}
		ll, _, _ := kalmanRun(z, math.Exp(p[0]), math.Exp(p[1]), qs, trend, false)
		return -ll
	}
	start := []float64{math.Log(0.5), math.Log(0.05)}
	if trend {
		start = append(start, math.Log(1e-4))
	}
	best, _ := Minimize(nll, start, 1, 400)
	r, ql, qs := math.Exp(best[0]), math.Exp(best[1]), 0.0
	if trend {
		qs = math.Exp(best[2])
	}
	ll, st, path := kalmanRun(z, r, ql, qs, trend, true)
	fit := KalmanFit{Level: st.a[0] * scale, Slope: st.a[1] * scale, SlopeSE: math.Sqrt(math.Max(0, st.p[1][1])) * scale, Signal: Round(ql/r, 4), H: h, LogLik: Round(ll, 3)}
	// Forecast with the cumulative sum carried as a third state, so the sum's variance counts how the days move together.
	l, b := st.a[0], st.a[1]
	P := [][]float64{{st.p[0][0], st.p[0][1], 0}, {st.p[1][0], st.p[1][1], 0}, {0, 0, 0}}
	T := [][]float64{{1, 1, 0}, {0, 1, 0}, {1, 1, 1}}
	Q := [][]float64{{ql, 0, ql}, {0, qs, 0}, {ql, 0, ql}}
	var cum float64
	for step := 1; step <= h; step++ {
		l += b
		cum += l
		P = MatMul(MatMul(T, P), Transpose(T))
		for i := range 3 {
			for j := range 3 {
				P[i][j] += Q[i][j]
			}
		}
		if step == 1 {
			fit.Next, fit.NextSE = l*scale, math.Sqrt(P[0][0]+r)*scale
		}
	}
	fit.Sum, fit.SumSE = cum*scale, math.Sqrt(math.Max(0, P[2][2]+float64(h)*r))*scale
	for _, v := range path[max(0, len(path)-60):] {
		fit.Path = append(fit.Path, Round(v*scale, 2))
	}
	fit.Level, fit.Slope, fit.SlopeSE, fit.Next, fit.NextSE, fit.Sum, fit.SumSE = Round(fit.Level, 2), Round(fit.Slope, 4), Round(fit.SlopeSE, 4), Round(fit.Next, 2), Round(fit.NextSE, 2), Round(fit.Sum, 2), Round(fit.SumSE, 2)
	return fit
}

// ---------- Particle filter: bills a day as a Poisson count ----------

// ParticleFit tracks the rate of bills a day, a count that is never negative and mostly small, which a Gaussian
// filter reads badly: log rate_t+1 = log rate_t + N(0, q), bills_t ~ Poisson(rate_t), filtered by a bootstrap
// particle filter with systematic resampling; q is picked from a grid by the filter's own likelihood.
type ParticleFit struct {
	Rate      float64   `json:"rate"`      // bills a day now (the filtered mean)
	Low       float64   `json:"low"`       // its 5% and 95% points
	High      float64   `json:"high"`      //
	Before    float64   `json:"before"`    // the filtered rate 14 days ago
	RisingP   float64   `json:"risingP"`   // the share of particles above the rate 14 days ago
	Q         float64   `json:"q"`         // the day-to-day variance of the log rate picked
	Particles int       `json:"particles"` //
	LogLik    float64   `json:"logLik"`    //
	Path      []float64 `json:"path"`      // the filtered rate, the last 60 days
}

func particleRun(counts []float64, q float64, n int, seed uint64, keep bool) (ll float64, x []float64, path []float64, before float64) {
	rng := Rng(seed)
	m := math.Log(math.Max(Mean(counts), 0.05))
	x = make([]float64, n)
	for i := range x {
		x[i] = m + rng.NormFloat64()
	}
	w := make([]float64, n)
	next := make([]float64, n)
	sd := math.Sqrt(q)
	for t, c := range counts {
		if t > 0 {
			for i := range x {
				x[i] += sd * rng.NormFloat64()
			}
		}
		maxW := math.Inf(-1)
		lg, _ := math.Lgamma(c + 1)
		for i, xi := range x {
			w[i] = c*xi - math.Exp(xi) - lg
			maxW = math.Max(maxW, w[i])
		}
		var s float64
		for i := range w {
			w[i] = math.Exp(w[i] - maxW)
			s += w[i]
		}
		ll += maxW + math.Log(s/float64(n))
		// Systematic resampling.
		u := rng.Float64() / float64(n)
		j, acc := 0, w[0]/s
		for i := range n {
			for u > acc && j < n-1 {
				j++
				acc += w[j] / s
			}
			next[i] = x[j]
			u += 1 / float64(n)
		}
		copy(x, next)
		if keep {
			var mean float64
			for _, xi := range x {
				mean += math.Exp(xi)
			}
			path = append(path, mean/float64(n))
			if t == max(0, len(counts)-15) { // 14 days before the last, or the first day of a shorter series
				before = mean / float64(n)
			}
		}
	}
	return ll, x, path, before
}

func Particle(counts []float64, seed uint64) ParticleFit {
	const n = 1000
	best, bestQ := math.Inf(-1), 0.01
	for _, q := range []float64{0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2} {
		if ll, _, _, _ := particleRun(counts, q, n, seed, false); ll > best {
			best, bestQ = ll, q
		}
	}
	ll, x, path, before := particleRun(counts, bestQ, n, seed, true)
	rates := make([]float64, n)
	var above int
	for i, xi := range x {
		rates[i] = math.Exp(xi)
		if rates[i] > before {
			above++
		}
	}
	fit := ParticleFit{Rate: Round(Mean(rates), 3), Low: Round(Quantile(rates, 0.05), 3), High: Round(Quantile(rates, 0.95), 3), Before: Round(before, 3), RisingP: Round(float64(above)/n, 3), Q: bestQ, Particles: n, LogLik: Round(ll, 2)}
	for _, v := range path[max(0, len(path)-60):] {
		fit.Path = append(fit.Path, Round(v, 3))
	}
	return fit
}

// quantiles of a sample, sorted once.
func quantiles(xs []float64, qs ...float64) []float64 {
	s := slices.Clone(xs)
	slices.Sort(s)
	out := make([]float64, len(qs))
	for i, q := range qs {
		h := q * float64(len(s)-1)
		lo := int(math.Floor(h))
		if lo >= len(s)-1 {
			out[i] = s[len(s)-1]
			continue
		}
		out[i] = s[lo] + (h-float64(lo))*(s[lo+1]-s[lo])
	}
	return out
}
