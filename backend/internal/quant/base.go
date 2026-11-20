// Package quant holds the numerical models AnnexOne's analytics engine runs on a company's books (see
// app/intel.go): time-series filters and forecasts, volatility and diffusion models, Bayesian samplers, learners,
// portfolio and transport maths, topology and sequence tests. Every function is pure and deterministic: random draws
// come from a seeded generator, so the same books always give the same answer and a cached result never flickers.
package quant

import (
	"math"
	"math/rand/v2"
	"slices"
)

// Rng is a seeded generator; every model that draws makes its own from a fixed seed.
func Rng(seed uint64) *rand.Rand { return rand.New(rand.NewPCG(seed, seed^0x9e3779b97f4a7c15)) }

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

// Var is the sample variance (n − 1).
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

func Std(xs []float64) float64 { return math.Sqrt(Var(xs)) }

// Quantile by linear interpolation between order statistics.
func Quantile(xs []float64, q float64) float64 {
	if len(xs) == 0 {
		return 0
	}
	s := slices.Clone(xs)
	slices.Sort(s)
	h := q * float64(len(s)-1)
	lo := int(math.Floor(h))
	if lo >= len(s)-1 {
		return s[len(s)-1]
	}
	return s[lo] + (h-float64(lo))*(s[lo+1]-s[lo])
}

func Corr(a, b []float64) float64 {
	n := min(len(a), len(b))
	if n < 3 {
		return 0
	}
	ma, mb := Mean(a[:n]), Mean(b[:n])
	var sab, saa, sbb float64
	for i := range n {
		sab += (a[i] - ma) * (b[i] - mb)
		saa += (a[i] - ma) * (a[i] - ma)
		sbb += (b[i] - mb) * (b[i] - mb)
	}
	if saa == 0 || sbb == 0 {
		return 0
	}
	return sab / math.Sqrt(saa*sbb)
}

func NormCDF(z float64) float64 { return 0.5 * math.Erfc(-z/math.Sqrt2) }
func NormPDF(z float64) float64 { return math.Exp(-0.5*z*z) / math.Sqrt(2*math.Pi) }

// NormInv is the standard normal quantile (Acklam's rational approximation, refined by one Halley step).
func NormInv(p float64) float64 {
	if p <= 0 {
		return math.Inf(-1)
	}
	if p >= 1 {
		return math.Inf(1)
	}
	a := [6]float64{-3.969683028665376e+01, 2.209460984245205e+02, -2.759285104469687e+02, 1.383577518672690e+02, -3.066479806614716e+01, 2.506628277459239e+00}
	b := [5]float64{-5.447609879822406e+01, 1.615858368580409e+02, -1.556989798598866e+02, 6.680131188771972e+01, -1.328068155288572e+01}
	c := [6]float64{-7.784894002430293e-03, -3.223964580411365e-01, -2.400758277161838e+00, -2.549732539343734e+00, 4.374664141464968e+00, 2.938163982698783e+00}
	d := [4]float64{7.784695709041462e-03, 3.224671290700398e-01, 2.445134137142996e+00, 3.754408661907416e+00}
	var x float64
	switch {
	case p < 0.02425:
		q := math.Sqrt(-2 * math.Log(p))
		x = (((((c[0]*q+c[1])*q+c[2])*q+c[3])*q+c[4])*q + c[5]) / ((((d[0]*q+d[1])*q+d[2])*q+d[3])*q + 1)
	case p > 1-0.02425:
		q := math.Sqrt(-2 * math.Log(1-p))
		x = -(((((c[0]*q+c[1])*q+c[2])*q+c[3])*q+c[4])*q + c[5]) / ((((d[0]*q+d[1])*q+d[2])*q+d[3])*q + 1)
	default:
		q := p - 0.5
		r := q * q
		x = (((((a[0]*r+a[1])*r+a[2])*r+a[3])*r+a[4])*r + a[5]) * q / (((((b[0]*r+b[1])*r+b[2])*r+b[3])*r+b[4])*r + 1)
	}
	e := NormCDF(x) - p
	u := e * math.Sqrt(2*math.Pi) * math.Exp(x*x/2)
	return x - u/(1+x*u/2)
}

// Digamma ψ(x) by recurrence up to 6 and the asymptotic series.
func Digamma(x float64) float64 {
	r := 0.0
	for x < 6 {
		r -= 1 / x
		x++
	}
	f := 1 / (x * x)
	return r + math.Log(x) - 0.5/x - f*(1.0/12-f*(1.0/120-f*(1.0/252-f*(1.0/240-f/132))))
}

func Clamp(v, lo, hi float64) float64 { return math.Max(lo, math.Min(hi, v)) }

func Round(v float64, d int) float64 {
	if math.IsNaN(v) || math.IsInf(v, 0) {
		return 0
	}
	p := math.Pow(10, float64(d))
	return math.Round(v*p) / p
}

// finite replaces NaN and ±Inf with 0, so a model's JSON never breaks.
func finite(v float64) float64 {
	if math.IsNaN(v) || math.IsInf(v, 0) {
		return 0
	}
	return v
}

// Minimize is Nelder–Mead on f from start (step: the first simplex's size), stopping at maxIter or a flat simplex.
func Minimize(f func([]float64) float64, start []float64, step float64, maxIter int) ([]float64, float64) {
	n := len(start)
	pts := make([][]float64, n+1)
	vals := make([]float64, n+1)
	safe := func(x []float64) float64 {
		v := f(x)
		if math.IsNaN(v) {
			return math.Inf(1)
		}
		return v
	}
	for i := range pts {
		pts[i] = slices.Clone(start)
		if i > 0 {
			d := step
			if start[i-1] != 0 {
				d = step * math.Max(1, math.Abs(start[i-1]))
			}
			pts[i][i-1] += d
		}
		vals[i] = safe(pts[i])
	}
	idx := make([]int, n+1)
	centroid := make([]float64, n)
	at := func(c []float64, x []float64, t float64) []float64 {
		out := make([]float64, n)
		for j := range n {
			out[j] = c[j] + t*(x[j]-c[j])
		}
		return out
	}
	for iter := 0; iter < maxIter; iter++ {
		for i := range idx {
			idx[i] = i
		}
		slices.SortFunc(idx, func(a, b int) int {
			switch {
			case vals[a] < vals[b]:
				return -1
			case vals[a] > vals[b]:
				return 1
			}
			return 0
		})
		best, worst, second := idx[0], idx[n], idx[n-1]
		if math.Abs(vals[worst]-vals[best]) <= 1e-10*(math.Abs(vals[best])+1e-10) {
			break
		}
		for j := range n {
			centroid[j] = 0
			for _, i := range idx[:n] {
				centroid[j] += pts[i][j] / float64(n)
			}
		}
		r := at(centroid, pts[worst], -1)
		fr := safe(r)
		switch {
		case fr < vals[best]:
			e := at(centroid, pts[worst], -2)
			if fe := safe(e); fe < fr {
				pts[worst], vals[worst] = e, fe
			} else {
				pts[worst], vals[worst] = r, fr
			}
		case fr < vals[second]:
			pts[worst], vals[worst] = r, fr
		default:
			c := at(centroid, pts[worst], 0.5)
			if fr < vals[worst] {
				c = at(centroid, pts[worst], -0.5)
			}
			if fc := safe(c); fc < math.Min(fr, vals[worst]) {
				pts[worst], vals[worst] = c, fc
			} else {
				for _, i := range idx[1:] {
					pts[i] = at(pts[best], pts[i], 0.5)
					vals[i] = safe(pts[i])
				}
			}
		}
	}
	b := 0
	for i := range vals {
		if vals[i] < vals[b] {
			b = i
		}
	}
	return pts[b], vals[b]
}

// ---------- Linear algebra ----------

func Zeros(r, c int) [][]float64 {
	m := make([][]float64, r)
	for i := range m {
		m[i] = make([]float64, c)
	}
	return m
}

func Identity(n int) [][]float64 {
	m := Zeros(n, n)
	for i := range n {
		m[i][i] = 1
	}
	return m
}

func MatMul(a, b [][]float64) [][]float64 {
	out := Zeros(len(a), len(b[0]))
	for i := range a {
		for k := range b {
			if a[i][k] == 0 {
				continue
			}
			for j := range b[0] {
				out[i][j] += a[i][k] * b[k][j]
			}
		}
	}
	return out
}

func MatVec(a [][]float64, x []float64) []float64 {
	out := make([]float64, len(a))
	for i := range a {
		for j := range x {
			out[i] += a[i][j] * x[j]
		}
	}
	return out
}

func Transpose(a [][]float64) [][]float64 {
	if len(a) == 0 {
		return nil
	}
	out := Zeros(len(a[0]), len(a))
	for i := range a {
		for j := range a[i] {
			out[j][i] = a[i][j]
		}
	}
	return out
}

// Inverse by Gauss–Jordan with partial pivoting; ok is false for a singular matrix.
func Inverse(a [][]float64) ([][]float64, bool) {
	n := len(a)
	m := Zeros(n, 2*n)
	for i := range n {
		copy(m[i], a[i])
		m[i][n+i] = 1
	}
	for col := range n {
		p := col
		for r := col + 1; r < n; r++ {
			if math.Abs(m[r][col]) > math.Abs(m[p][col]) {
				p = r
			}
		}
		if math.Abs(m[p][col]) < 1e-12 {
			return nil, false
		}
		m[col], m[p] = m[p], m[col]
		inv := 1 / m[col][col]
		for j := range 2 * n {
			m[col][j] *= inv
		}
		for r := range n {
			if r != col && m[r][col] != 0 {
				f := m[r][col]
				for j := range 2 * n {
					m[r][j] -= f * m[col][j]
				}
			}
		}
	}
	out := Zeros(n, n)
	for i := range n {
		copy(out[i], m[i][n:])
	}
	return out, true
}

// Cholesky gives lower-triangular L with L·Lᵀ = a; ok is false when a is not positive definite.
func Cholesky(a [][]float64) ([][]float64, bool) {
	n := len(a)
	l := Zeros(n, n)
	for i := range n {
		for j := 0; j <= i; j++ {
			s := a[i][j]
			for k := range j {
				s -= l[i][k] * l[j][k]
			}
			if i == j {
				if s <= 0 {
					return nil, false
				}
				l[i][i] = math.Sqrt(s)
			} else {
				l[i][j] = s / l[j][j]
			}
		}
	}
	return l, true
}

// CholSolve solves L·Lᵀ·x = b.
func CholSolve(l [][]float64, b []float64) []float64 {
	n := len(l)
	y := make([]float64, n)
	for i := range n {
		s := b[i]
		for k := range i {
			s -= l[i][k] * y[k]
		}
		y[i] = s / l[i][i]
	}
	x := make([]float64, n)
	for i := n - 1; i >= 0; i-- {
		s := y[i]
		for k := i + 1; k < n; k++ {
			s -= l[k][i] * x[k]
		}
		x[i] = s / l[i][i]
	}
	return x
}

// OLS fits y = X·β by the normal equations; it returns β, the residuals and (XᵀX)⁻¹ for standard errors.
func OLS(x [][]float64, y []float64) (beta, resid []float64, xtxInv [][]float64, ok bool) {
	k := len(x[0])
	xtx := Zeros(k, k)
	xty := make([]float64, k)
	for i, row := range x {
		for a := range k {
			xty[a] += row[a] * y[i]
			for b := range k {
				xtx[a][b] += row[a] * row[b]
			}
		}
	}
	if xtxInv, ok = Inverse(xtx); !ok {
		return nil, nil, nil, false
	}
	beta = MatVec(xtxInv, xty)
	resid = make([]float64, len(y))
	for i, row := range x {
		p := 0.0
		for a := range k {
			p += row[a] * beta[a]
		}
		resid[i] = y[i] - p
	}
	return beta, resid, xtxInv, true
}

// SymEigen is the cyclic Jacobi eigen-decomposition of a symmetric matrix: eigenvalues largest first, and the
// eigenvectors as the columns of vecs.
func SymEigen(a [][]float64) (vals []float64, vecs [][]float64) {
	n := len(a)
	m := Zeros(n, n)
	for i := range n {
		copy(m[i], a[i])
	}
	v := Identity(n)
	for sweep := 0; sweep < 100; sweep++ {
		off := 0.0
		for i := range n {
			for j := i + 1; j < n; j++ {
				off += m[i][j] * m[i][j]
			}
		}
		if off < 1e-20 {
			break
		}
		for p := range n {
			for q := p + 1; q < n; q++ {
				if math.Abs(m[p][q]) < 1e-15 {
					continue
				}
				theta := (m[q][q] - m[p][p]) / (2 * m[p][q])
				t := math.Copysign(1, theta) / (math.Abs(theta) + math.Sqrt(theta*theta+1))
				c := 1 / math.Sqrt(t*t+1)
				s := t * c
				for k := range n {
					mkp, mkq := m[k][p], m[k][q]
					m[k][p], m[k][q] = c*mkp-s*mkq, s*mkp+c*mkq
				}
				for k := range n {
					mpk, mqk := m[p][k], m[q][k]
					m[p][k], m[q][k] = c*mpk-s*mqk, s*mpk+c*mqk
				}
				for k := range n {
					vkp, vkq := v[k][p], v[k][q]
					v[k][p], v[k][q] = c*vkp-s*vkq, s*vkp+c*vkq
				}
			}
		}
	}
	order := make([]int, n)
	for i := range order {
		order[i] = i
	}
	slices.SortFunc(order, func(x, y int) int {
		switch {
		case m[x][x] > m[y][y]:
			return -1
		case m[x][x] < m[y][y]:
			return 1
		}
		return 0
	})
	vals = make([]float64, n)
	vecs = Zeros(n, n)
	for c, o := range order {
		vals[c] = m[o][o]
		for r := range n {
			vecs[r][c] = v[r][o]
		}
	}
	return vals, vecs
}
