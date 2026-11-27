package algorithms

import (
	"annexprime/backend/internal/algorithms/quant"
	"math"
	"slices"
)

// The mathematics behind AnnexOne AI (internal/app/ai.go); package quant beside it is the analytics engine's
// (internal/app/intelmodels.go). Every model is a published, explainable one, worked out on the
// server from the company's own bills; nothing is sent anywhere.
//   - Sales forecasting: an ensemble of six models, each weighed by how well it foretold the last four weeks
//     held back: damped Holt-Winters (weekly season), the Theta method (Assimakopoulos and Nikolopoulos),
//     harmonic regression (trend, weekdays and yearly Fourier terms, ridge least squares), a seasonal naive,
//     and from the analytics engine SARIMA (order by AIC) and a Kalman filter (local linear trend, damped).
//     Ranges use the held-back errors, widened for their autocorrelation.
//   - Product demand: each product's daily demand is classed by ADI and CV² (Syntetos-Boylan) and smoothed by
//     the method made for its class: simple exponential smoothing, Croston with the Syntetos-Boylan correction,
//     or Teunter-Syntetos-Babai for lumpy demand that may be dying out. The chance of a sale comes from a
//     negative binomial (Poisson when not over-dispersed); trends are Mann-Kendall tests with Sen's slope.
//   - Customers: the BG/NBD model (Fader, Hardie and Lee) of who is still buying and how often, and the
//     Gamma-Gamma model of how much, both fitted by maximum likelihood (Nelder-Mead), give each customer's
//     chance of being active and expected purchases and value over the next 12 months.

// ---------- Basic statistics ----------

func Sum(xs []float64) float64 {
	s := 0.0
	for _, x := range xs {
		s += x
	}
	return s
}
func Mean(xs []float64) float64 {
	if len(xs) == 0 {
		return 0
	}
	return Sum(xs) / float64(len(xs))
}

// Var is the sample variance.
func Var(xs []float64) float64 {
	if len(xs) < 2 {
		return 0
	}
	m, s := Mean(xs), 0.0
	for _, x := range xs {
		s += (x - m) * (x - m)
	}
	return s / float64(len(xs)-1)
}

// Quantile interpolates between the nearest ranks.
func Quantile(xs []float64, q float64) float64 {
	if len(xs) == 0 {
		return 0
	}
	s := slices.Clone(xs)
	slices.Sort(s)
	pos := q * float64(len(s)-1)
	lo, hi := int(math.Floor(pos)), int(math.Ceil(pos))
	return s[lo] + (s[hi]-s[lo])*(pos-float64(lo))
}
func Median(xs []float64) float64 { return Quantile(xs, 0.5) }
func Clamp(v, lo, hi float64) float64 {
	return math.Min(hi, math.Max(lo, v))
}
func normCDF(z float64) float64 { return 0.5 * math.Erfc(-z/math.Sqrt2) }
func lgamma(x float64) float64 {
	v, _ := math.Lgamma(x)
	return v
}
func logSumExp(a, b float64) float64 {
	m := math.Max(a, b)
	return m + math.Log(math.Exp(a-m)+math.Exp(b-m))
}

// lag1 is the lag-one autocorrelation of a series.
func lag1(xs []float64) float64 {
	if len(xs) < 3 {
		return 0
	}
	m, num, den := Mean(xs), 0.0, 0.0
	for i, x := range xs {
		den += (x - m) * (x - m)
		if i > 0 {
			num += (x - m) * (xs[i-1] - m)
		}
	}
	if den == 0 {
		return 0
	}
	return num / den
}

// ---------- Trend: Mann-Kendall test and Sen's slope ----------

// TrendTest says whether a series goes one way more than chance would: Kendall's tau, the two-sided p-value
// (ties corrected) and Sen's slope, the median of every pairwise slope, per step of the series.
type TrendTest struct {
	Tau   float64 `json:"tau"`
	P     float64 `json:"p"`
	Slope float64 `json:"slope"`
}

func MannKendall(x []float64) TrendTest {
	n := len(x)
	if n < 4 {
		return TrendTest{P: 1}
	}
	s, slopes := 0, make([]float64, 0, n*(n-1)/2)
	for i := 0; i < n-1; i++ {
		for j := i + 1; j < n; j++ {
			d := x[j] - x[i]
			if d > 0 {
				s++
			} else if d < 0 {
				s--
			}
			slopes = append(slopes, d/float64(j-i))
		}
	}
	ties := map[float64]int{}
	for _, v := range x {
		ties[v]++
	}
	varS := float64(n * (n - 1) * (2*n + 5))
	for _, t := range ties {
		if t > 1 {
			varS -= float64(t * (t - 1) * (2*t + 5))
		}
	}
	varS /= 18
	z := 0.0
	if varS > 0 {
		if s > 0 {
			z = float64(s-1) / math.Sqrt(varS)
		} else if s < 0 {
			z = float64(s+1) / math.Sqrt(varS)
		}
	}
	return TrendTest{Tau: float64(s) / (0.5 * float64(n*(n-1))), P: 2 * (1 - normCDF(math.Abs(z))), Slope: Median(slopes)}
}

// ---------- Nelder-Mead ----------

// nelderMead minimises f from start (the downhill simplex: reflection 1, expansion 2, contraction and shrink ½).
func nelderMead(f func([]float64) float64, start []float64, step float64, maxIter int) ([]float64, float64) {
	n := len(start)
	pts := make([][]float64, n+1)
	vals := make([]float64, n+1)
	for i := range pts {
		p := slices.Clone(start)
		if i > 0 {
			p[i-1] += step
		}
		pts[i], vals[i] = p, f(p)
	}
	order := make([]int, n+1)
	for iter := 0; iter < maxIter; iter++ {
		for i := range order {
			order[i] = i
		}
		slices.SortFunc(order, func(a, b int) int {
			switch {
			case vals[a] < vals[b] || math.IsNaN(vals[b]):
				return -1
			case vals[a] > vals[b] || math.IsNaN(vals[a]):
				return 1
			}
			return 0
		})
		best, worst, second := order[0], order[n], order[n-1]
		if math.Abs(vals[worst]-vals[best]) <= 1e-9*(1+math.Abs(vals[best])) {
			break
		}
		centroid := make([]float64, n)
		for _, i := range order[:n] {
			for k := range centroid {
				centroid[k] += pts[i][k] / float64(n)
			}
		}
		along := func(t float64) []float64 {
			p := make([]float64, n)
			for k := range p {
				p[k] = centroid[k] + t*(pts[worst][k]-centroid[k])
			}
			return p
		}
		r := along(-1)
		fr := f(r)
		switch {
		case fr < vals[best]:
			e := along(-2)
			if fe := f(e); fe < fr {
				pts[worst], vals[worst] = e, fe
			} else {
				pts[worst], vals[worst] = r, fr
			}
		case fr < vals[second]:
			pts[worst], vals[worst] = r, fr
		default:
			c := along(0.5)
			if fr < vals[worst] {
				c = along(-0.5)
			}
			if fc := f(c); fc < math.Min(fr, vals[worst]) {
				pts[worst], vals[worst] = c, fc
				continue
			}
			for _, i := range order[1:] {
				for k := range pts[i] {
					pts[i][k] = pts[best][k] + 0.5*(pts[i][k]-pts[best][k])
				}
				vals[i] = f(pts[i])
			}
		}
	}
	bi := 0
	for i := range vals {
		if vals[i] < vals[bi] {
			bi = i
		}
	}
	return pts[bi], vals[bi]
}

// ---------- Sales forecasting ----------

// hwFit is a fitted damped additive Holt-Winters model.
type hwFit struct {
	level, trend, phi, alpha, beta, gamma, sigma float64
	season                                       []float64
}

// hwPass runs the model once over y; sse counts one-step-ahead errors after the first two seasons.
func hwPass(y []float64, m int, seasonal bool, alpha, beta, gamma, phi float64) (float64, hwFit) {
	n := len(y)
	start := min(n, 2*m)
	level := Mean(y[:start])
	trend, sse, count := 0.0, 0.0, 0
	season := make([]float64, m)
	if seasonal {
		cycles := min(n, 4*m) / m
		for c := 0; c < cycles; c++ {
			part := y[c*m : c*m+m]
			mean := Mean(part)
			for j, v := range part {
				season[j] += (v - mean) / float64(cycles)
			}
		}
	}
	for t := 0; t < n; t++ {
		s := 0.0
		if seasonal {
			s = season[t%m]
		}
		err := y[t] - (level + phi*trend + s)
		if t >= start {
			sse += err * err
			count++
		}
		next := alpha*(y[t]-s) + (1-alpha)*(level+phi*trend)
		trend = beta*(next-level) + (1-beta)*phi*trend
		if seasonal {
			season[t%m] = gamma*(y[t]-next) + (1-gamma)*s
		}
		level = next
	}
	fit := hwFit{level: level, trend: trend, phi: phi, alpha: alpha, beta: beta, gamma: gamma, sigma: math.Sqrt(sse / math.Max(1, float64(count)))}
	if seasonal {
		fit.season = season
	}
	return sse, fit
}

// holtWinters picks the smoothing that best foretold each next day; a weekly season needs four full weeks.
func holtWinters(y []float64) hwFit {
	const m = 7
	seasonal := len(y) >= 4*m
	gammas := []float64{0}
	if seasonal {
		gammas = []float64{0.05, 0.15, 0.3}
	}
	var best hwFit
	least := math.Inf(1)
	for _, alpha := range []float64{0.05, 0.1, 0.2, 0.35, 0.5} {
		for _, beta := range []float64{0, 0.02, 0.08} {
			for _, gamma := range gammas {
				for _, phi := range []float64{0.9, 0.98} {
					if sse, fit := hwPass(y, m, seasonal, alpha, beta, gamma, phi); sse < least {
						least, best = sse, fit
					}
				}
			}
		}
	}
	return best
}

// hwAhead is the forecast h days after a series of n days.
func hwAhead(f hwFit, n, h int) float64 {
	damp, p := 0.0, 1.0
	for i := 1; i <= h; i++ {
		p *= f.phi
		damp += p
	}
	v := f.level + damp*f.trend
	if len(f.season) > 0 {
		v += f.season[(n+h-1)%len(f.season)]
	}
	return v
}

// weekdayIndex is each weekday's average lift over the series (additive), from up to its last 26 weeks.
// w0 is the weekday (0 Monday) of y[0].
func weekdayIndex(y []float64, w0 int) [7]float64 {
	var idx [7]float64
	var cnt [7]float64
	from := max(0, len(y)-182)
	mean := Mean(y[from:])
	for t := from; t < len(y); t++ {
		w := (w0 + t) % 7
		idx[w] += y[t] - mean
		cnt[w]++
	}
	for w := range idx {
		if cnt[w] > 0 {
			idx[w] /= cnt[w]
		}
	}
	return idx
}

// thetaForecast is the Theta method: simple exponential smoothing of the weekday-adjusted series plus half its
// straight-line slope (the theta = 2 and theta = 0 lines combined), weekdays added back. It returns the forecast
// for days 1..H and the one-step error spread.
func thetaForecast(y []float64, w0, H int) ([]float64, float64) {
	n := len(y)
	idx := weekdayIndex(y, w0)
	ds := make([]float64, n)
	for t := range y {
		ds[t] = y[t] - idx[(w0+t)%7]
	}
	// Least-squares slope of the adjusted series.
	tm, ym := float64(n-1)/2, Mean(ds)
	num, den := 0.0, 0.0
	for t, v := range ds {
		num += (float64(t) - tm) * (v - ym)
		den += (float64(t) - tm) * (float64(t) - tm)
	}
	b := 0.0
	if den > 0 {
		b = num / den
	}
	bestA, bestL, least := 0.1, ds[0], math.Inf(1)
	for _, alpha := range []float64{0.05, 0.1, 0.2, 0.3, 0.5, 0.7} {
		level, sse := ds[0], 0.0
		for t := 1; t < n; t++ {
			e := ds[t] - level
			sse += e * e
			level += alpha * e
		}
		if sse < least {
			least, bestA, bestL = sse, alpha, level
		}
	}
	out := make([]float64, H)
	decay := math.Pow(1-bestA, float64(n))
	for h := 1; h <= H; h++ {
		out[h-1] = bestL + b/2*(float64(h-1)+1/bestA-decay/bestA) + idx[(w0+n+h-1)%7]
	}
	return out, math.Sqrt(least / math.Max(1, float64(n-1)))
}

// harmonicForecast is a ridge least-squares regression of daily sales on a damped trend, the weekday and, from
// a year of days, three yearly Fourier pairs (festival and wedding seasons). doy0 is the day of the year of y[0].
func harmonicForecast(y []float64, w0, doy0, H int) ([]float64, float64) {
	n := len(y)
	fourier := 0
	if n >= 365 {
		fourier = 3
	}
	p := 2 + 6 + 2*fourier
	row := func(t float64, day int) []float64 {
		x := make([]float64, p)
		x[0], x[1] = 1, t/float64(n)
		if w := (w0 + day) % 7; w < 6 {
			x[2+w] = 1
		}
		for k := 1; k <= fourier; k++ {
			a := 2 * math.Pi * float64(k) * float64(doy0+day) / 365.25
			x[6+2*k], x[7+2*k] = math.Cos(a), math.Sin(a)
		}
		return x
	}
	xtx := make([][]float64, p)
	for i := range xtx {
		xtx[i] = make([]float64, p)
	}
	xty := make([]float64, p)
	for t := 0; t < n; t++ {
		x := row(float64(t), t)
		for i := 0; i < p; i++ {
			xty[i] += x[i] * y[t]
			for j := 0; j < p; j++ {
				xtx[i][j] += x[i] * x[j]
			}
		}
	}
	scale := 0.0
	for i := 0; i < p; i++ {
		scale += xtx[i][i]
	}
	for i := 1; i < p; i++ { // ridge on everything but the intercept keeps short series stable
		xtx[i][i] += 1e-4 * scale / float64(p)
	}
	beta, okSolve := choleskySolve(xtx, xty)
	if !okSolve {
		return nil, 0
	}
	fitted := func(x []float64) float64 {
		v := 0.0
		for i := range x {
			v += x[i] * beta[i]
		}
		return v
	}
	sse := 0.0
	for t := 0; t < n; t++ {
		e := y[t] - fitted(row(float64(t), t))
		sse += e * e
	}
	out := make([]float64, H)
	damp, pw := 0.0, 1.0
	for h := 1; h <= H; h++ {
		pw *= 0.98 // the trend flattens out ahead, as Holt-Winters' does
		damp += pw
		out[h-1] = fitted(row(float64(n-1)+damp, n-1+h))
	}
	return out, math.Sqrt(sse / math.Max(1, float64(n-p)))
}

// choleskySolve solves A x = b for a symmetric positive definite A.
func choleskySolve(A [][]float64, b []float64) ([]float64, bool) {
	n := len(b)
	L := make([][]float64, n)
	for i := range L {
		L[i] = make([]float64, n)
	}
	for i := 0; i < n; i++ {
		for j := 0; j <= i; j++ {
			s := A[i][j]
			for k := 0; k < j; k++ {
				s -= L[i][k] * L[j][k]
			}
			if i == j {
				if s <= 0 {
					return nil, false
				}
				L[i][i] = math.Sqrt(s)
			} else {
				L[i][j] = s / L[j][j]
			}
		}
	}
	z := make([]float64, n)
	for i := 0; i < n; i++ {
		s := b[i]
		for k := 0; k < i; k++ {
			s -= L[i][k] * z[k]
		}
		z[i] = s / L[i][i]
	}
	x := make([]float64, n)
	for i := n - 1; i >= 0; i-- {
		s := z[i]
		for k := i + 1; k < n; k++ {
			s -= L[k][i] * x[k]
		}
		x[i] = s / L[i][i]
	}
	return x, true
}

// seasonalNaive repeats the average of each weekday over the last four weeks.
func seasonalNaive(y []float64, w0, H int) []float64 {
	var tot, cnt [7]float64
	for t := max(0, len(y)-28); t < len(y); t++ {
		w := (w0 + t) % 7
		tot[w] += y[t]
		cnt[w]++
	}
	out := make([]float64, H)
	for h := 1; h <= H; h++ {
		w := (w0 + len(y) + h - 1) % 7
		if cnt[w] > 0 {
			out[h-1] = tot[w] / cnt[w]
		}
	}
	return out
}

// ModelScore is one model of the ensemble: its share of the forecast and its error on the held-back weeks.
type ModelScore struct {
	Name   string  `json:"name"`
	Weight float64 `json:"weight"`
	Error  float64 `json:"error"` // mean absolute error a day on the held-back days, in the measure's units
}

// Ensemble is what the forecast models together say of the H days after the series.
type Ensemble struct {
	Path     []float64 // daily forecast, before month factors
	Sigma    float64   // the spread of a day's error
	Rho      float64   // how much one day's error carries into the next
	Accuracy *float64  // 1 − the held-back weeks' total error as a share of their sales
	Models   []ModelScore
}

// RunModels forecasts H days from plain (already freed of month factors) with every model the series is long
// enough for. raw is the series with its month factors, which the harmonic regression models itself.
func RunModels(plain, raw []float64, w0, doy0, H int) (names []string, paths [][]float64, sigmas []float64) {
	hw := holtWinters(plain)
	p := make([]float64, H)
	for h := 1; h <= H; h++ {
		p[h-1] = hwAhead(hw, len(plain), h)
	}
	names, paths, sigmas = append(names, "Holt-Winters"), append(paths, p), append(sigmas, hw.sigma)
	if len(plain) >= 21 {
		th, s := thetaForecast(plain, w0, H)
		names, paths, sigmas = append(names, "Theta"), append(paths, th), append(sigmas, s)
	}
	if len(raw) >= 56 {
		if hr, s := harmonicForecast(raw, w0, doy0, H); hr != nil {
			names, paths, sigmas = append(names, "Harmonic regression"), append(paths, hr), append(sigmas, s)
		}
	}
	if len(plain) >= 14 {
		names, paths, sigmas = append(names, "Seasonal naive"), append(paths, seasonalNaive(plain, w0, H)), append(sigmas, 0)
	}
	// From the analytics engine (package quant): SARIMA picked by AIC, and a Kalman filter's level and slope.
	if len(plain) >= 56 {
		if f, err := quant.Arima(plain, 7, H); err == nil {
			p := make([]float64, H)
			for h := range H {
				p[h] = math.Max(0, f.Forecast[h])
			}
			names, paths, sigmas = append(names, "SARIMA"), append(paths, p), append(sigmas, f.Sigma)
		}
	}
	if len(plain) >= 21 {
		names, paths, sigmas = append(names, "Kalman filter"), append(paths, kalmanPath(plain, w0, H)), append(sigmas, 0)
	}
	return
}

// kalmanPath forecasts with the local linear trend model fitted by its own likelihood on the series freed of the
// weekday pattern, then puts the pattern back. Its slope is damped (2% a day), so a trend read from a few weeks
// does not run on unchecked over a quarter.
func kalmanPath(y []float64, w0, H int) []float64 {
	idx := weekdayIndex(y, w0) // each weekday's difference from the average day
	adj := make([]float64, len(y))
	for i, v := range y {
		adj[i] = v - idx[(w0+i)%7]
	}
	k := quant.Kalman(adj, 1, true)
	out := make([]float64, H)
	reach := 0.0
	for h := range H {
		reach += math.Pow(0.98, float64(h+1))
		out[h] = math.Max(0, k.Level+k.Slope*reach+idx[(w0+len(y)+h)%7])
	}
	return out
}

// ForecastEnsemble weighs the models by their held-back error (the last 28 days, once 12 weeks exist) and
// combines their forecasts. factor(i) is the month factor of day i of the series (i ≥ n: days ahead); the
// harmonic regression's path already carries it, so it is divided out to combine with the others.
func ForecastEnsemble(y []float64, w0, doy0, H int, factor func(int) float64) Ensemble {
	n := len(y)
	plain := make([]float64, n)
	for i, v := range y {
		plain[i] = v / factor(i)
	}
	const hold = 28
	weights := map[string]float64{}
	errs := map[string]float64{}
	var out Ensemble
	if n >= 84 {
		cut := n - hold
		names, paths, _ := RunModels(plain[:cut], y[:cut], w0, doy0, hold)
		total := 0.0
		for k, name := range names {
			mae := 0.0
			for i := 0; i < hold; i++ {
				f := factor(cut + i)
				g := paths[k][i] * f
				if name == "Harmonic regression" {
					g = paths[k][i]
				}
				mae += math.Abs(math.Max(0, g) - y[cut+i])
			}
			mae /= hold
			errs[name] = mae
			weights[name] = 1 / (mae*mae + 1e-9)
			total += weights[name]
		}
		for k := range weights {
			weights[k] /= total
		}
		// The combined forecast of the held-back days: its errors give the ranges.
		resid := make([]float64, hold)
		guess, real := 0.0, 0.0
		for i := 0; i < hold; i++ {
			v := 0.0
			for k, name := range names {
				g := paths[k][i] * factor(cut+i)
				if name == "Harmonic regression" {
					g = paths[k][i]
				}
				v += weights[name] * math.Max(0, g)
			}
			resid[i] = y[cut+i] - v
			guess += v
			real += y[cut+i]
		}
		out.Sigma = math.Sqrt(Mean(func() []float64 {
			sq := make([]float64, hold)
			for i, r := range resid {
				sq[i] = r * r
			}
			return sq
		}()))
		out.Rho = Clamp(lag1(resid), -0.5, 0.9)
		if real > 0 {
			absErr := 0.0
			for _, r := range resid {
				absErr += math.Abs(r)
			}
			acc := Clamp(1-absErr/real, 0, 1)
			out.Accuracy = &acc
		}
	}
	names, paths, sigmas := RunModels(plain, y, w0, doy0, H)
	if len(weights) == 0 {
		for _, name := range names {
			weights[name] = 1 / float64(len(names))
		}
		var sigSum, sigCount float64
		for _, s := range sigmas {
			if s > 0 {
				sigSum += s
				sigCount++
			}
		}
		if sigCount > 0 {
			out.Sigma = sigSum / sigCount
		} else if len(sigmas) > 0 {
			out.Sigma = sigmas[0]
		}
	}
	sumW := 0.0
	for _, name := range names {
		sumW += weights[name]
	}
	out.Path = make([]float64, H)
	for k, name := range names {
		w := weights[name] / sumW
		for h := 0; h < H; h++ {
			v := paths[k][h]
			if name == "Harmonic regression" {
				v /= factor(n + h)
			}
			out.Path[h] += w * v
		}
		out.Models = append(out.Models, ModelScore{Name: name, Weight: w, Error: errs[name]})
	}
	slices.SortFunc(out.Models, func(a, b ModelScore) int { return CmpFloat(b.Weight, a.Weight) })
	return out
}

func CmpFloat(a, b float64) int {
	switch {
	case a < b:
		return -1
	case a > b:
		return 1
	}
	return 0
}

// SumSpread is the spread of n days' total: σ√n, widened by (1+ρ)/(1−ρ) when errors run on from day to day.
func SumSpread(sigma, rho float64, n int) float64 {
	return sigma * math.Sqrt(float64(n)*(1+rho)/(1-rho))
}

// MonthFactors: each calendar month's average day against the whole series', from 13+ months of days. A month
// seen on few days leans back towards 1, and none goes beyond a fifth or five times the average.
func MonthFactors(months []int, y []float64) []float64 {
	if len(y) < 395 {
		return nil
	}
	total, count := make([]float64, 12), make([]float64, 12)
	for i, mo := range months {
		total[mo] += y[i]
		count[mo]++
	}
	avg := Mean(y)
	if avg <= 0 {
		return nil
	}
	out := make([]float64, 12)
	for i := range out {
		out[i] = 1
		if count[i] > 0 {
			raw := Clamp(total[i]/count[i]/avg, 0.2, 5)
			out[i] = 1 + (raw-1)*math.Min(1, count[i]/60)
		}
	}
	return out
}

// ---------- Product demand ----------

// Demand classes (Syntetos, Boylan and Croston): by the average days between sales (ADI) and how much the
// size of a sale varies (CV²).
const (
	adiCut = 1.32
	cv2Cut = 0.49
)

func DemandClass(y []float64) (class string, adi, cv2 float64) {
	var sizes []float64
	for _, v := range y {
		if v > 0 {
			sizes = append(sizes, v)
		}
	}
	if len(sizes) == 0 {
		return "", 0, 0
	}
	adi = float64(len(y)) / float64(len(sizes))
	if m := Mean(sizes); m > 0 && len(sizes) > 1 {
		cv2 = Var(sizes) / (m * m)
	}
	switch {
	case adi < adiCut && cv2 < cv2Cut:
		class = "smooth"
	case adi < adiCut:
		class = "erratic"
	case cv2 < cv2Cut:
		class = "intermittent"
	default:
		class = "lumpy"
	}
	return
}

// SESLevel is simple exponential smoothing's last level, the smoothing picked by the smallest one-step error.
func SESLevel(y []float64) float64 {
	best, least := Mean(y), math.Inf(1)
	for _, alpha := range []float64{0.02, 0.05, 0.1, 0.2, 0.3} {
		level, sse := Mean(y[:min(len(y), 14)]), 0.0
		for _, v := range y {
			e := v - level
			sse += e * e
			level += alpha * e
		}
		if sse < least {
			least, best = sse, level
		}
	}
	return math.Max(0, best)
}

// Croston is Croston's method with the Syntetos-Boylan correction: sale size and the days between sales are
// smoothed apart. since is how many days ago the last sale was.
func Croston(y []float64, alpha float64) (rate, interval float64, since int, ok bool) {
	count := 0
	for _, v := range y {
		if v > 0 {
			count++
		}
	}
	if count == 0 {
		return 0, 0, 0, false
	}
	// The average gap starts the smoothing: the days before the first sale say only when the history began.
	size, gap := 0.0, 1
	interval = float64(len(y)) / float64(count)
	for _, v := range y {
		if v > 0 {
			if !ok {
				size, ok = v, true
			} else {
				size += alpha * (v - size)
				interval += alpha * (float64(gap) - interval)
			}
			gap = 1
		} else {
			gap++
		}
	}
	if !ok {
		return 0, 0, 0, false
	}
	interval = math.Max(1, interval)
	return (1 - alpha/2) * size / interval, interval, gap - 1, true
}

// TSB is the Teunter-Syntetos-Babai method: the chance of a sale on a day is smoothed every day, so demand that
// is dying out fades instead of holding its last rate as Croston's does.
func TSB(y []float64, alphaP, alphaZ float64) float64 {
	var sizes []float64
	for _, v := range y {
		if v > 0 {
			sizes = append(sizes, v)
		}
	}
	if len(sizes) == 0 {
		return 0
	}
	p, z := float64(len(sizes))/float64(len(y)), Mean(sizes)
	for _, v := range y {
		if v > 0 {
			p += alphaP * (1 - p)
			z += alphaZ * (v - z)
		} else {
			p -= alphaP * p
		}
	}
	return p * z
}

// NoSaleChance is the chance of no sale in k weeks, from weekly counts of sale days: a negative binomial fitted
// by moments when the counts vary more than a Poisson's, a Poisson otherwise; mu scales the expected count.
func NoSaleChance(weekly []float64, scale, k float64) float64 {
	mu, v := Mean(weekly)*scale, Var(weekly)*scale*scale
	if mu <= 0 {
		return 1
	}
	if v > mu*1.05 {
		r := mu * mu / (v - mu)
		return math.Pow(r/(r+mu), r*k)
	}
	return math.Exp(-mu * k)
}

// ---------- Customers: BG/NBD and Gamma-Gamma ----------

// BGNBD holds the BG/NBD parameters: purchase rates are gamma(r, α) across customers, and the chance of
// dropping out after a purchase is beta(a, b).
type BGNBD struct{ r, alpha, a, b float64 }

// Params are the fitted r, α, a and b.
func (p BGNBD) Params() (r, alpha, a, b float64) { return p.r, p.alpha, p.a, p.b }

// bgnbdLL is the model's log-likelihood of each customer's repeat purchases x, the time of the last one tx and
// their age T (weeks since their first purchase); w is how many customers share those three numbers.
func bgnbdLL(p BGNBD, x, tx, T, w []float64) float64 {
	ll := 0.0
	base := -lgamma(p.r) + p.r*math.Log(p.alpha) + lgamma(p.a+p.b) - lgamma(p.b)
	for i := range x {
		a12 := base + lgamma(p.r+x[i]) + lgamma(p.b+x[i]) - lgamma(p.a+p.b+x[i])
		a3 := -(p.r + x[i]) * math.Log(p.alpha+T[i])
		if x[i] > 0 {
			a4 := math.Log(p.a) - math.Log(p.b+x[i]-1) - (p.r+x[i])*math.Log(p.alpha+tx[i])
			ll += w[i] * (a12 + logSumExp(a3, a4))
		} else {
			ll += w[i] * (a12 + a3)
		}
	}
	return ll
}

// FitBGNBD fits the model by maximum likelihood (Nelder-Mead on the parameters' logarithms).
func FitBGNBD(x, tx, T, w []float64) (BGNBD, bool) {
	from := []float64{0, math.Log(math.Max(1, Mean(T)/2)), 0, 0}
	neg := func(v []float64) float64 {
		for _, k := range v {
			if k < -8 || k > 8 {
				return math.Inf(1)
			}
		}
		ll := bgnbdLL(BGNBD{math.Exp(v[0]), math.Exp(v[1]), math.Exp(v[2]), math.Exp(v[3])}, x, tx, T, w)
		if math.IsNaN(ll) || math.IsInf(ll, 0) {
			return math.Inf(1)
		}
		return -ll
	}
	best, val := nelderMead(neg, from, 0.5, 2000)
	best, val = nelderMead(neg, best, 0.1, 2000) // a restart leaves a false stop behind
	if math.IsInf(val, 0) || math.IsNaN(val) {
		return BGNBD{}, false
	}
	return BGNBD{math.Exp(best[0]), math.Exp(best[1]), math.Exp(best[2]), math.Exp(best[3])}, true
}

// alive is the chance a customer with x repeat purchases, the last at tx, aged T, still buys.
func (p BGNBD) Alive(x, tx, T float64) float64 {
	if x == 0 {
		return 1
	}
	v := 1 / (1 + p.a/(p.b+x-1)*math.Pow((p.alpha+T)/(p.alpha+tx), p.r+x))
	if math.IsNaN(v) || math.IsInf(v, 0) {
		return 0
	}
	return Clamp(v, 0, 1)
}

// expected is how many purchases the customer is expected to make in the next t weeks. The closed form needs
// a > 1; otherwise their rate's posterior mean times the chance they still buy stands in.
func (p BGNBD) Expected(x, tx, T, t float64) float64 {
	fallback := func() float64 {
		v := p.Alive(x, tx, T) * t * (p.r + x) / math.Max(1e-6, p.alpha+T)
		if math.IsNaN(v) || math.IsInf(v, 0) || v < 0 {
			return 0
		}
		return v
	}
	if p.a <= 1.001 {
		return fallback()
	}
	z := t / (p.alpha + T + t)
	head := (p.a + p.b + x - 1) / (p.a - 1)
	body := 1 - math.Pow((p.alpha+T)/(p.alpha+T+t), p.r+x)*hyp2f1(p.r+x, p.b+x, p.a+p.b+x-1, z)
	den := 1.0
	if x > 0 {
		den += p.a / (p.b + x - 1) * math.Pow((p.alpha+T)/(p.alpha+tx), p.r+x)
	}
	v := head * body / den
	if math.IsNaN(v) || math.IsInf(v, 0) || v < 0 {
		return fallback()
	}
	return v
}

// hyp2f1 is Gauss's hypergeometric function by its series, for 0 ≤ z < 1.
func hyp2f1(a, b, c, z float64) float64 {
	term, s := 1.0, 1.0
	for k := 0; k < 20000; k++ {
		fk := float64(k)
		term *= (a + fk) * (b + fk) / ((c + fk) * (fk + 1)) * z
		s += term
		if math.Abs(term) < 1e-12*math.Abs(s) {
			break
		}
	}
	return s
}

// GammaGamma holds the Gamma-Gamma parameters of how much customers spend a visit.
type GammaGamma struct{ p, q, g float64 }

// Params are the fitted p, q and γ.
func (gg GammaGamma) Params() (p, q, g float64) { return gg.p, gg.q, gg.g }

// FitGammaGamma fits the model to repeat buyers' visit counts n and average spend m (both > 0), by maximum
// likelihood. Spends are scaled to their median for the fit, and g scaled back.
func FitGammaGamma(n, m []float64) (GammaGamma, bool) {
	scale := Median(m)
	if scale <= 0 || len(n) < 10 {
		return GammaGamma{}, false
	}
	ms := make([]float64, len(m))
	for i := range m {
		ms[i] = m[i] / scale
	}
	neg := func(v []float64) float64 {
		for _, k := range v {
			if k < -12 || k > 12 {
				return math.Inf(1)
			}
		}
		p, q, g := math.Exp(v[0]), math.Exp(v[1]), math.Exp(v[2])
		ll := 0.0
		for i := range n {
			px := p * n[i]
			ll += lgamma(px+q) - lgamma(px) - lgamma(q) + q*math.Log(g) + (px-1)*math.Log(ms[i]) + px*math.Log(n[i]) - (px+q)*math.Log(g+ms[i]*n[i])
		}
		if math.IsNaN(ll) {
			return math.Inf(1)
		}
		return -ll
	}
	best, val := nelderMead(neg, []float64{0, 1, 0}, 0.5, 2000)
	best, val = nelderMead(neg, best, 0.1, 2000)
	if math.IsInf(val, 0) || math.IsNaN(val) || math.Exp(best[1]) <= 1 {
		return GammaGamma{}, false
	}
	return GammaGamma{math.Exp(best[0]), math.Exp(best[1]), math.Exp(best[2]) * scale}, true
}

// spend is a customer's expected spend a visit, from n visits averaging m: their own average shrunk towards
// everyone's by how little they have shown.
func (gg GammaGamma) Spend(n, m float64) float64 {
	return (gg.g + m*n) * gg.p / (gg.p*n + gg.q - 1)
}
