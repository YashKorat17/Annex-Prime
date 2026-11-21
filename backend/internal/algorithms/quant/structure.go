package quant

import (
	"math"
	"slices"
)

// ---------- Principal component analysis ----------

type Component struct {
	Explained float64   `json:"explained"` // the share of the total variance
	Loadings  []float64 `json:"loadings"`  // one per column, in the columns' order
}

type PCAFit struct {
	Components []Component `json:"components"`
	Kaiser     int         `json:"kaiser"` // eigenvalues above 1: the independent drivers worth naming
	Columns    int         `json:"columns"`
	Rows       int         `json:"rows"`
	Dropped    []int       `json:"-"` // columns left out for having no variance
}

// PCA of the correlation matrix of the columns of x (rows: weeks; columns: products), by Jacobi.
func PCA(x [][]float64, keep int) PCAFit {
	rows, cols := len(x), len(x[0])
	var use []int
	stds := make([]float64, cols)
	means := make([]float64, cols)
	for j := range cols {
		col := make([]float64, rows)
		for i := range rows {
			col[i] = x[i][j]
		}
		means[j], stds[j] = Mean(col), Std(col)
		if stds[j] > 0 {
			use = append(use, j)
		}
	}
	fit := PCAFit{Rows: rows, Columns: len(use)}
	for j := range cols {
		if stds[j] == 0 {
			fit.Dropped = append(fit.Dropped, j)
		}
	}
	k := len(use)
	if k < 2 {
		return fit
	}
	c := Zeros(k, k)
	for a := range k {
		for b := range k {
			var s float64
			for i := range rows {
				s += (x[i][use[a]] - means[use[a]]) / stds[use[a]] * (x[i][use[b]] - means[use[b]]) / stds[use[b]]
			}
			c[a][b] = s / float64(rows-1)
		}
	}
	vals, vecs := SymEigen(c)
	total := Sum(vals)
	for i, v := range vals {
		if v > 1 {
			fit.Kaiser++
		}
		if i >= keep {
			continue
		}
		load := make([]float64, cols)
		// Sign so the largest loading is positive: a component's direction is arbitrary.
		big := 0
		for a := range k {
			if math.Abs(vecs[a][i]) > math.Abs(vecs[big][i]) {
				big = a
			}
		}
		sign := 1.0
		if vecs[big][i] < 0 {
			sign = -1
		}
		for a, j := range use {
			load[j] = Round(sign*vecs[a][i], 4)
		}
		fit.Components = append(fit.Components, Component{Explained: Round(v/total, 4), Loadings: load})
	}
	return fit
}

// ---------- Hierarchical risk parity ----------

// HRPFit splits a budget across items by López de Prado's hierarchical risk parity: single-linkage clustering of
// the correlation distance √((1−ρ)/2), the items reordered so similar ones sit together, then recursive bisection
// giving each half weight in inverse proportion to its variance. It needs no matrix inverse, so it stays stable
// with few weeks of data and many items.
type HRPFit struct {
	Weights []float64 `json:"weights"` // in the columns' order, adding to 1
	Order   []int     `json:"order"`   // the columns in cluster order
	Merges  [][3]float64
}

func HRP(cov [][]float64) HRPFit {
	n := len(cov)
	corr := Zeros(n, n)
	for i := range n {
		for j := range n {
			d := math.Sqrt(cov[i][i] * cov[j][j])
			if d > 0 {
				corr[i][j] = cov[i][j] / d
			}
		}
	}
	dist := Zeros(n, n)
	for i := range n {
		for j := range n {
			dist[i][j] = math.Sqrt(math.Max(0, (1-corr[i][j])/2))
		}
	}
	// Single linkage: merge the closest clusters; each cluster keeps its members in merge order.
	clusters := make([][]int, n)
	for i := range n {
		clusters[i] = []int{i}
	}
	var merges [][3]float64
	for len(clusters) > 1 {
		ba, bb, bd := 0, 1, math.Inf(1)
		for a := range clusters {
			for b := a + 1; b < len(clusters); b++ {
				d := math.Inf(1)
				for _, i := range clusters[a] {
					for _, j := range clusters[b] {
						d = math.Min(d, dist[i][j])
					}
				}
				if d < bd {
					ba, bb, bd = a, b, d
				}
			}
		}
		merges = append(merges, [3]float64{float64(len(clusters[ba])), float64(len(clusters[bb])), bd})
		joined := append(slices.Clone(clusters[ba]), clusters[bb]...)
		clusters = append(clusters[:bb], clusters[bb+1:]...)
		clusters[ba] = joined
	}
	order := clusters[0]
	w := make([]float64, n)
	for i := range w {
		w[i] = 1
	}
	clusterVar := func(items []int) float64 {
		iv := make([]float64, len(items))
		var s float64
		for k, i := range items {
			iv[k] = 1 / math.Max(cov[i][i], 1e-12)
			s += iv[k]
		}
		var v float64
		for a, i := range items {
			for b, j := range items {
				v += iv[a] / s * iv[b] / s * cov[i][j]
			}
		}
		return v
	}
	var split func(items []int)
	split = func(items []int) {
		if len(items) < 2 {
			return
		}
		half := len(items) / 2
		l, r := items[:half], items[half:]
		vl, vr := clusterVar(l), clusterVar(r)
		alpha := 1 - vl/math.Max(vl+vr, 1e-18)
		for _, i := range l {
			w[i] *= alpha
		}
		for _, i := range r {
			w[i] *= 1 - alpha
		}
		split(l)
		split(r)
	}
	split(order)
	for i := range w {
		w[i] = Round(w[i], 4)
	}
	return HRPFit{Weights: w, Order: order, Merges: merges}
}

// ---------- Black–Litterman ----------

// BLFit blends two views of the right mix: the prior is the mix held now (BL's market weights, whose implied
// returns are δΣw); the views are the mix the forecast says will sell, each held with a confidence. The posterior
// is the precision-weighted blend of the two, and the target mix the weights that are optimal for it.
type BLFit struct {
	Prior     []float64 `json:"prior"`
	View      []float64 `json:"view"`
	Posterior []float64 `json:"posterior"`
	Tau       float64   `json:"tau"`
	Delta     float64   `json:"delta"`
}

// BlackLitterman takes the covariance of the items, the weights held, the weights the views favour and each view's
// confidence (0–1; 1 trusts the view as much as the prior).
func BlackLitterman(cov [][]float64, prior, view, conf []float64) (BLFit, bool) {
	n := len(cov)
	const tau, delta = 0.05, 2.5
	pi := MatVec(cov, prior)
	q := MatVec(cov, view)
	for i := range n {
		pi[i] *= delta
		q[i] *= delta
	}
	tauCov := Zeros(n, n)
	for i := range n {
		for j := range n {
			tauCov[i][j] = tau * cov[i][j]
		}
	}
	A, ok := Inverse(tauCov)
	if !ok {
		return BLFit{}, false
	}
	// Ω: the view's variance, He and Litterman's τΣ diagonal scaled down for confident views.
	omegaInv := Zeros(n, n)
	for i := range n {
		c := Clamp(conf[i], 0.01, 1)
		omegaInv[i][i] = c / math.Max(tauCov[i][i], 1e-12)
	}
	M := Zeros(n, n)
	for i := range n {
		for j := range n {
			M[i][j] = A[i][j] + omegaInv[i][j]
		}
	}
	Minv, ok := Inverse(M)
	if !ok {
		return BLFit{}, false
	}
	rhs := MatVec(A, pi)
	ov := MatVec(omegaInv, q)
	for i := range n {
		rhs[i] += ov[i]
	}
	mu := MatVec(Minv, rhs)
	covInv, ok := Inverse(cov)
	if !ok {
		return BLFit{}, false
	}
	w := MatVec(covInv, mu)
	var s float64
	for i := range w {
		w[i] = math.Max(0, w[i]/delta)
		s += w[i]
	}
	if s == 0 {
		return BLFit{}, false
	}
	f := BLFit{Tau: tau, Delta: delta}
	for i := range n {
		f.Prior = append(f.Prior, Round(prior[i], 4))
		f.View = append(f.View, Round(view[i], 4))
		f.Posterior = append(f.Posterior, Round(w[i]/s, 4))
	}
	return f, true
}

// ---------- Kelly criterion ----------

// Kelly is the growth-optimal share of capital in a risky asset with drift mu and volatility sigma (a year) over a
// safe rate: f* = (μ − r)/σ², the continuous-time Kelly bet. Half of it gives three quarters of the growth for half
// the swings, and is what careful traders use.
type KellyFit struct {
	Full   float64 `json:"full"`
	Half   float64 `json:"half"`
	Edge   float64 `json:"edge"`   // μ − r a year
	Growth float64 `json:"growth"` // the expected log growth a year at full Kelly, (μ − r)²/(2σ²)
	Sure   bool    `json:"sure"`   // the edge is more than two standard errors from 0
}

func Kelly(mu, sigma, rf, muSE float64) KellyFit {
	if sigma <= 0 {
		return KellyFit{}
	}
	edge := mu - rf
	f := edge / (sigma * sigma)
	return KellyFit{Full: Round(f, 4), Half: Round(f/2, 4), Edge: Round(edge, 4), Growth: Round(edge*edge/(2*sigma*sigma), 4), Sure: math.Abs(edge) > 2*muSE}
}

// ---------- Cointegration and the vector error correction model ----------

// CointPair is an Engle–Granger test of two series and, when they are cointegrated, the VECM(1)
//
//	Δy_t = c + α·(y1 − β·y2)_t−1 + Γ·Δy_t−1 + ε
//
// whose α are how fast each series closes the gap to their long-run link.
type CointPair struct {
	A, B        int     `json:"-"`
	Beta        float64 `json:"beta"`        // the long-run link y1 = c + β·y2
	ADF         float64 `json:"adf"`         // Dickey–Fuller statistic of the gap (below −3.34: cointegrated at 5%)
	Cointegrate bool    `json:"cointegrate"` //
	AlphaA      float64 `json:"alphaA"`      // each series' error correction speed a period
	AlphaB      float64 `json:"alphaB"`      //
	HalfLife    float64 `json:"halfLife"`    // periods for a gap to halve
	Leader      string  `json:"leader"`      // "a" or "b": the one that does not adjust (weakly exogenous), or ""
	IA, IB      bool    `json:"-"`           // each series has a unit root (I(1)), as cointegration needs
	Corr        float64 `json:"corr"`        // plain correlation of the levels, for comparison
}

func Coint(a, b []float64) CointPair {
	n := min(len(a), len(b))
	a, b = a[:n], b[:n]
	p := CointPair{Corr: Round(Corr(a, b), 3)}
	lags := min(4, int(math.Cbrt(float64(n))))
	ta, okA := ADF(a, lags, true)
	tb, okB := ADF(b, lags, true)
	p.IA, p.IB = okA && ta > -2.86, okB && tb > -2.86
	rows := make([][]float64, n)
	for i := range n {
		rows[i] = []float64{1, b[i]}
	}
	beta, resid, _, ok := OLS(rows, a)
	if !ok {
		return p
	}
	p.Beta = Round(beta[1], 4)
	adf, ok := ADF(resid, lags, false)
	if !ok {
		return p
	}
	p.ADF = Round(adf, 3)
	p.Cointegrate = p.IA && p.IB && adf < -3.34
	// VECM(1) by OLS equation by equation.
	var x [][]float64
	var da, db []float64
	for t := 2; t < n; t++ {
		x = append(x, []float64{1, resid[t-1], a[t-1] - a[t-2], b[t-1] - b[t-2]})
		da = append(da, a[t]-a[t-1])
		db = append(db, b[t]-b[t-1])
	}
	ca, ra, ia, okA := OLS(x, da)
	cb, rb, ib, okB := OLS(x, db)
	if !okA || !okB {
		return p
	}
	p.AlphaA, p.AlphaB = Round(ca[1], 4), Round(cb[1], 4)
	// The gap closes at α_A − β·α_B a period.
	speed := ca[1] - beta[1]*cb[1]
	if speed < 0 && speed > -2 {
		p.HalfLife = Round(math.Log(0.5)/math.Log(1+speed), 2)
	}
	tStat := func(c []float64, r []float64, inv [][]float64) float64 {
		var ss float64
		for _, e := range r {
			ss += e * e
		}
		se := math.Sqrt(ss / float64(len(r)-len(c)) * inv[1][1])
		if se == 0 {
			return 0
		}
		return c[1] / se
	}
	sa, sb := math.Abs(tStat(ca, ra, ia)) > 1.96, math.Abs(tStat(cb, rb, ib)) > 1.96
	switch {
	case sa && !sb:
		p.Leader = "b"
	case sb && !sa:
		p.Leader = "a"
	}
	return p
}
