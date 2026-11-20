package quant

import (
	"math"
	"math/bits"
	"slices"
	"sort"
)

// ---------- Topological data analysis: persistent homology ----------

// Bar is one feature's life in the Vietoris–Rips filtration: born at Birth, gone at Death (distances).
type Bar struct {
	Birth float64 `json:"birth"`
	Death float64 `json:"death"`
}

type Persistence struct {
	Points   int     `json:"points"`
	H0       []Bar   `json:"h0"`       // connected components (clusters), longest first; the last never dies (Death −1)
	H1       []Bar   `json:"h1"`       // loops (cycles), longest first
	Clusters int     `json:"clusters"` // components that survive past the largest gap in H0 deaths
	MaxLoop  float64 `json:"maxLoop"`  // the longest H1 bar's persistence
}

func euclid(a, b []float64) float64 {
	var s float64
	for i := range a {
		s += (a[i] - b[i]) * (a[i] - b[i])
	}
	return math.Sqrt(s)
}

// Landmarks picks k points by max–min (farthest point) sampling, keeping the shape with fewer points.
func Landmarks(pts [][]float64, k int) [][]float64 {
	if len(pts) <= k {
		return pts
	}
	out := [][]float64{pts[0]}
	d := make([]float64, len(pts))
	for i := range pts {
		d[i] = euclid(pts[i], pts[0])
	}
	for len(out) < k {
		far := 0
		for i := range d {
			if d[i] > d[far] {
				far = i
			}
		}
		out = append(out, pts[far])
		for i := range pts {
			d[i] = math.Min(d[i], euclid(pts[i], pts[far]))
		}
	}
	return out
}

// Homology computes H0 (by Kruskal's union–find) and H1 (by reducing the boundary matrix of triangles over Z/2)
// of the Rips filtration of up to ~80 points.
func Homology(pts [][]float64) Persistence {
	n := len(pts)
	p := Persistence{Points: n}
	if n < 2 {
		return p
	}
	type edge struct {
		a, b int
		d    float64
	}
	var edges []edge
	for i := range n {
		for j := i + 1; j < n; j++ {
			edges = append(edges, edge{i, j, euclid(pts[i], pts[j])})
		}
	}
	sort.SliceStable(edges, func(x, y int) bool { return edges[x].d < edges[y].d })
	edgeIdx := map[[2]int]int{}
	for k, e := range edges {
		edgeIdx[[2]int{e.a, e.b}] = k
	}
	parent := make([]int, n)
	for i := range parent {
		parent[i] = i
	}
	var find func(int) int
	find = func(x int) int {
		for parent[x] != x {
			parent[x] = parent[parent[x]]
			x = parent[x]
		}
		return x
	}
	var deaths []float64
	for _, e := range edges {
		ra, rb := find(e.a), find(e.b)
		if ra != rb {
			parent[ra] = rb
			deaths = append(deaths, e.d)
		}
	}
	slices.Sort(deaths)
	for i := len(deaths) - 1; i >= 0; i-- {
		p.H0 = append(p.H0, Bar{0, Round(deaths[i], 4)})
	}
	p.H0 = append(p.H0, Bar{0, -1}) // the component that never dies: Death −1 stands for infinity (JSON has none)
	// Clusters: cut the merge heights at their largest gap.
	p.Clusters = 1
	if len(deaths) >= 2 {
		gap, at := 0.0, len(deaths)
		for i := 1; i < len(deaths); i++ {
			if g := deaths[i] - deaths[i-1]; g > gap {
				gap, at = g, i
			}
		}
		if gap > 0.5*deaths[len(deaths)-1] || gap > 2*Mean(deaths) {
			p.Clusters = len(deaths) - at + 1
		}
	}
	// H1: triangles in filtration order (by their longest edge), each column its three edges.
	type tri struct {
		cols []int // the boundary, as edge indexes sorted ascending
		d    float64
	}
	var tris []tri
	for i := range n {
		for j := i + 1; j < n; j++ {
			for k := j + 1; k < n; k++ {
				e1, e2, e3 := edgeIdx[[2]int{i, j}], edgeIdx[[2]int{i, k}], edgeIdx[[2]int{j, k}]
				cols := []int{e1, e2, e3}
				slices.Sort(cols)
				tris = append(tris, tri{cols, edges[cols[2]].d})
			}
		}
	}
	sort.SliceStable(tris, func(x, y int) bool {
		if tris[x].d != tris[y].d {
			return tris[x].d < tris[y].d
		}
		return tris[x].cols[2] < tris[y].cols[2]
	})
	pivot := map[int][]int{} // low edge → the reduced column that has it
	for _, t := range tris {
		col := t.cols
		for len(col) > 0 {
			low := col[len(col)-1]
			other, taken := pivot[low]
			if !taken {
				pivot[low] = col
				if pers := t.d - edges[low].d; pers > 1e-9 {
					p.H1 = append(p.H1, Bar{Round(edges[low].d, 4), Round(t.d, 4)})
				}
				break
			}
			col = xorSorted(col, other)
		}
	}
	slices.SortFunc(p.H1, func(a, b Bar) int {
		pa, pb := a.Death-a.Birth, b.Death-b.Birth
		switch {
		case pa > pb:
			return -1
		case pa < pb:
			return 1
		}
		return 0
	})
	if len(p.H1) > 0 {
		p.MaxLoop = Round(p.H1[0].Death-p.H1[0].Birth, 4)
	}
	if len(p.H1) > 10 {
		p.H1 = p.H1[:10]
	}
	if len(p.H0) > 10 {
		p.H0 = append(p.H0[:9], p.H0[len(p.H0)-1])
	}
	return p
}

func xorSorted(a, b []int) []int {
	out := make([]int, 0, len(a)+len(b))
	i, j := 0, 0
	for i < len(a) || j < len(b) {
		switch {
		case j >= len(b) || (i < len(a) && a[i] < b[j]):
			out = append(out, a[i])
			i++
		case i >= len(a) || b[j] < a[i]:
			out = append(out, b[j])
			j++
		default:
			i++
			j++
		}
	}
	return out
}

// SlidingWindow embeds a series as points (y_t … y_t+m−1), each centred and scaled to unit length, so a repeating
// pattern of period about m traces a loop (Perea and Harer's SW1PerS): the longest H1 bar measures periodicity.
func SlidingWindow(y []float64, m int) [][]float64 {
	var pts [][]float64
	for t := 0; t+m <= len(y); t++ {
		w := slices.Clone(y[t : t+m])
		mu := Mean(w)
		var nrm float64
		for i := range w {
			w[i] -= mu
			nrm += w[i] * w[i]
		}
		if nrm == 0 {
			continue
		}
		nrm = math.Sqrt(nrm)
		for i := range w {
			w[i] /= nrm
		}
		pts = append(pts, w)
	}
	return pts
}

// ---------- Dynamical systems: the largest Lyapunov exponent ----------

type LyapunovFit struct {
	Lambda   float64 `json:"lambda"`   // a day: above 0, nearby states drift apart (sensitive, chaotic)
	Horizon  float64 `json:"horizon"`  // days for an error to grow e-fold, 1/λ
	Shuffled float64 `json:"shuffled"` // the same estimate on shuffled copies (pure noise with the same values)
	Verdict  string  `json:"verdict"`  // stable, noise or chaotic
	Dim      int     `json:"dim"`
	Points   int     `json:"points"`
}

// rosenstein estimates λ by Rosenstein's method: delay-embed, pair each point with its nearest neighbour outside a
// Theiler window, and fit the slope of the mean log distance as the pairs move on.
func rosenstein(y []float64, dim, theiler, steps int) float64 {
	n := len(y) - dim + 1
	if n < 3*steps {
		return 0
	}
	emb := make([][]float64, n)
	for i := range n {
		emb[i] = y[i : i+dim]
	}
	sum := make([]float64, steps)
	cnt := make([]float64, steps)
	for i := 0; i < n-steps; i++ {
		best, nb := math.Inf(1), -1
		for j := 0; j < n-steps; j++ {
			if abs(i-j) <= theiler {
				continue
			}
			if d := euclid(emb[i], emb[j]); d < best && d > 0 {
				best, nb = d, j
			}
		}
		if nb < 0 {
			continue
		}
		for k := range steps {
			if d := euclid(emb[i+k], emb[nb+k]); d > 0 {
				sum[k] += math.Log(d)
				cnt[k]++
			}
		}
	}
	var xs, ys []float64
	for k := range steps {
		if cnt[k] > 0 {
			xs = append(xs, float64(k))
			ys = append(ys, sum[k]/cnt[k])
		}
	}
	if len(xs) < 3 {
		return 0
	}
	mx, my := Mean(xs), Mean(ys)
	var sxy, sxx float64
	for i := range xs {
		sxy += (xs[i] - mx) * (ys[i] - my)
		sxx += (xs[i] - mx) * (xs[i] - mx)
	}
	return sxy / sxx
}

func abs(x int) int {
	if x < 0 {
		return -x
	}
	return x
}

// Lyapunov compares the series' exponent with shuffled copies: only an exponent above every shuffle says the
// order of the days carries sensitive dynamics rather than noise.
func Lyapunov(y []float64, seed uint64) LyapunovFit {
	const dim, theiler, steps = 5, 7, 8
	z := slices.Clone(y)
	m, s := Mean(z), Std(z)
	if s == 0 {
		return LyapunovFit{Verdict: "stable"}
	}
	for i := range z {
		z[i] = (z[i] - m) / s
	}
	f := LyapunovFit{Dim: dim, Points: len(z)}
	f.Lambda = rosenstein(z, dim, theiler, steps)
	rng := Rng(seed)
	var top float64 = math.Inf(-1)
	var shuffled []float64
	for range 5 {
		c := slices.Clone(z)
		rng.Shuffle(len(c), func(a, b int) { c[a], c[b] = c[b], c[a] })
		v := rosenstein(c, dim, theiler, steps)
		shuffled = append(shuffled, v)
		top = math.Max(top, v)
	}
	f.Shuffled = Round(Mean(shuffled), 4)
	switch {
	case f.Lambda <= 0.01:
		f.Verdict = "stable"
	case f.Lambda > top:
		f.Verdict = "chaotic"
	default:
		f.Verdict = "noise"
	}
	if f.Lambda > 0 {
		f.Horizon = Round(1/f.Lambda, 2)
	}
	f.Lambda = Round(f.Lambda, 4)
	return f
}

// ---------- Optimal transport: the Wasserstein distance ----------

// Mass is weight at a value (grams at a touch, bills at an amount).
type Mass struct {
	At     float64
	Weight float64
}

// Move is one leg of the optimal plan: Weight (as a share of the whole) carried From one value To another.
type Move struct {
	From   float64 `json:"from"`
	To     float64 `json:"to"`
	Weight float64 `json:"weight"`
}

type Transport struct {
	W1    float64 `json:"w1"`    // the earth mover's distance, in the values' units
	Moves []Move  `json:"moves"` // the largest legs of the plan
	Shift float64 `json:"shift"` // mean(b) − mean(a): which way the mass moved
}

// Wasserstein1 is the exact 1-D optimal transport between two distributions, each normalised to one: on a line the
// monotone (north-west corner) coupling of the sorted masses is optimal, and W1 = ∫|F − G|.
func Wasserstein1(a, b []Mass) Transport {
	norm := func(m []Mass) []Mass {
		var s float64
		out := []Mass{}
		for _, x := range m {
			if x.Weight > 0 {
				s += x.Weight
			}
		}
		for _, x := range m {
			if x.Weight > 0 {
				out = append(out, Mass{x.At, x.Weight / s})
			}
		}
		slices.SortFunc(out, func(p, q Mass) int {
			switch {
			case p.At < q.At:
				return -1
			case p.At > q.At:
				return 1
			}
			return 0
		})
		return out
	}
	x, y := norm(a), norm(b)
	var t Transport
	if len(x) == 0 || len(y) == 0 {
		return t
	}
	for _, m := range y {
		t.Shift += m.At * m.Weight
	}
	for _, m := range x {
		t.Shift -= m.At * m.Weight
	}
	i, j := 0, 0
	ri, rj := x[0].Weight, y[0].Weight
	for i < len(x) && j < len(y) {
		w := math.Min(ri, rj)
		if w > 1e-12 {
			t.W1 += w * math.Abs(x[i].At-y[j].At)
			if x[i].At != y[j].At {
				t.Moves = append(t.Moves, Move{x[i].At, y[j].At, w})
			}
		}
		ri -= w
		rj -= w
		if ri <= 1e-12 {
			i++
			if i < len(x) {
				ri = x[i].Weight
			}
		}
		if rj <= 1e-12 {
			j++
			if j < len(y) {
				rj = y[j].Weight
			}
		}
	}
	slices.SortFunc(t.Moves, func(p, q Move) int {
		switch {
		case p.Weight*math.Abs(p.To-p.From) > q.Weight*math.Abs(q.To-q.From):
			return -1
		case p.Weight*math.Abs(p.To-p.From) < q.Weight*math.Abs(q.To-q.From):
			return 1
		}
		return 0
	})
	if len(t.Moves) > 5 {
		t.Moves = t.Moves[:5]
	}
	for k := range t.Moves {
		t.Moves[k].Weight = Round(t.Moves[k].Weight, 4)
	}
	t.W1, t.Shift = Round(t.W1, 4), Round(t.Shift, 4)
	return t
}

// ---------- Berlekamp–Massey ----------

// LinearComplexity is the length of the shortest linear feedback shift register over GF(2) that generates bits,
// found by the Berlekamp–Massey algorithm, with that register's connection polynomial (c[0] = 1). A random
// sequence of n bits has complexity near n/2 (the NIST linear complexity test); a regular pattern far less.
func LinearComplexity(bits []byte) (int, []byte) {
	n := len(bits)
	c, b := make([]byte, n+1), make([]byte, n+1)
	c[0], b[0] = 1, 1
	l, m := 0, -1
	for i := range n {
		d := bits[i]
		for j := 1; j <= l; j++ {
			d ^= c[j] & bits[i-j]
		}
		if d == 0 {
			continue
		}
		t := slices.Clone(c)
		for j := 0; j+i-m <= n; j++ {
			c[j+i-m] ^= b[j]
		}
		if 2*l <= i {
			l, m, b = i+1-l, i, t
		}
	}
	return l, c[:l+1]
}

// NextBit is what the register predicts after bits.
func NextBit(bits []byte) byte {
	l, c := LinearComplexity(bits)
	if l == 0 {
		return 0
	}
	var d byte
	n := len(bits)
	for j := 1; j <= l; j++ {
		d ^= c[j] & bits[n-j]
	}
	return d
}

// Regularity is a weekly sold / not-sold pattern read by Berlekamp–Massey: its linear complexity against the n/2
// of a random one, and how often the register, fitted on the weeks before, called each of the last weeks right.
type Regularity struct {
	Weeks      int     `json:"weeks"`
	Complexity int     `json:"complexity"`
	Expected   float64 `json:"expected"` // n/2 + (4 + parity)/18, the mean for random bits
	Regular    bool    `json:"regular"`  // complexity at most a quarter of the weeks
	Next       int     `json:"next"`     // 1: the register expects a sale next week
	Hits       int     `json:"hits"`     // backtest: right calls over the last Tested weeks
	Tested     int     `json:"tested"`
	Pattern    string  `json:"pattern"` // the last 16 weeks as 1s and 0s
}

func Regular(bits []byte) Regularity {
	n := len(bits)
	l, _ := LinearComplexity(bits)
	r := Regularity{Weeks: n, Complexity: l, Expected: Round(float64(n)/2+float64(4+n%2)/18, 2)}
	r.Regular = n >= 16 && l*4 <= n
	r.Next = int(NextBit(bits))
	for k := max(8, n-8); k < n; k++ {
		r.Tested++
		if NextBit(bits[:k]) == bits[k] {
			r.Hits++
		}
	}
	for _, b := range bits[max(0, n-16):] {
		r.Pattern += string('0' + rune(b))
	}
	return r
}

// ---------- Subset sum: matching a payment to the bills it pays ----------

// SubsetSum finds the bills whose amounts add up to target exactly (within tol), by meet-in-the-middle: every sum
// of each half is listed, one half sorted, and each sum of the other looked up by binary search, an exact
// search of all 2ⁿ subsets in about 2^(n/2) steps; up to 30 bills. Among exact matches it prefers fewer bills.
func SubsetSum(values []int64, target, tol int64) ([]int, bool) {
	n := len(values)
	if n == 0 || n > 30 {
		return nil, false
	}
	half := n / 2
	type sub struct {
		sum  int64
		mask uint64
	}
	list := func(vals []int64) []sub {
		out := make([]sub, 0, 1<<len(vals))
		for mask := uint64(0); mask < 1<<len(vals); mask++ {
			var s int64
			for i := range vals {
				if mask&(1<<i) != 0 {
					s += vals[i]
				}
			}
			out = append(out, sub{s, mask})
		}
		return out
	}
	left, right := list(values[:half]), list(values[half:])
	slices.SortFunc(right, func(a, b sub) int {
		switch {
		case a.sum < b.sum:
			return -1
		case a.sum > b.sum:
			return 1
		}
		return int(popcount(a.mask)) - int(popcount(b.mask))
	})
	bestCount, found := 99, false
	var bestL, bestR uint64
	for _, l := range left {
		want := target - l.sum
		k := sort.Search(len(right), func(i int) bool { return right[i].sum >= want-tol })
		for ; k < len(right) && right[k].sum <= want+tol; k++ {
			c := int(popcount(l.mask) + popcount(right[k].mask))
			if c > 0 && c < bestCount {
				bestCount, bestL, bestR, found = c, l.mask, right[k].mask, true
			}
		}
	}
	if !found {
		return nil, false
	}
	var out []int
	for i := range half {
		if bestL&(1<<i) != 0 {
			out = append(out, i)
		}
	}
	for i := range n - half {
		if bestR&(1<<i) != 0 {
			out = append(out, half+i)
		}
	}
	return out, true
}

func popcount(x uint64) uint64 { return uint64(bits.OnesCount64(x)) }

// ---------- Monte Carlo and quasi-Monte Carlo ----------

var primes = []int{2, 3, 5, 7, 11, 13}

// radicalInverse is the van der Corput digit reversal of i in base b, the Halton sequence's coordinate.
func radicalInverse(i int, b int) float64 {
	f, r := 1.0, 0.0
	for i > 0 {
		f /= float64(b)
		r += f * float64(i%b)
		i /= b
	}
	return r
}

// VaRFit is the 30-day loss on metal stock from a price model, by plain Monte Carlo and by randomised quasi-Monte
// Carlo (a Halton sequence through a Brownian bridge, so its best-spread first coordinates set the path's end, with
// random shifts to measure its error). Both estimate the same numbers; QMCGain is how many times smaller the QMC
// error of the mean is.
type VaRFit struct {
	Value     float64 `json:"value"`     // the stock's value now
	Mean      float64 `json:"mean"`      // the expected value in 30 days
	VaR95     float64 `json:"var95"`     // the loss not exceeded with 95% chance
	CVaR95    float64 `json:"cvar95"`    // the average loss beyond it
	MaxDrawP  float64 `json:"maxDrawP"`  // the chance of a 5% fall at some point in the 30 days
	MCSE      float64 `json:"mcSe"`      // the standard error of the mean, plain Monte Carlo
	QMCMean   float64 `json:"qmcMean"`   //
	QMCSE     float64 `json:"qmcSe"`     // the same by randomised QMC
	QMCGain   float64 `json:"qmcGain"`   // MCSE / QMCSE
	Paths     int     `json:"paths"`     //
	Steps     int     `json:"steps"`     //
	Simulated string  `json:"simulated"` //
}

// StockVaR simulates the price by its geometric Brownian motion (log returns: drift m = μ − σ²/2, volatility s, a
// day) and values the stock at each path's end.
func StockVaR(value, m, s float64, days, paths int, seed uint64) VaRFit {
	f := VaRFit{Value: value, Paths: paths, Steps: days, Simulated: "geometric Brownian motion, exact log-normal steps"}
	rng := Rng(seed)
	ends := make([]float64, paths)
	var draws int
	for p := range paths {
		x, low := 0.0, 0.0
		for range days {
			x += m + s*rng.NormFloat64()
			low = math.Min(low, x)
		}
		ends[p] = value * math.Exp(x)
		if low <= math.Log(0.95) {
			draws++
		}
	}
	f.Mean = Mean(ends)
	f.MCSE = Std(ends) / math.Sqrt(float64(paths))
	losses := make([]float64, paths)
	for i, e := range ends {
		losses[i] = value - e
	}
	f.VaR95 = Quantile(losses, 0.95)
	var tail, nt float64
	for _, l := range losses {
		if l >= f.VaR95 {
			tail += l
			nt++
		}
	}
	if nt > 0 {
		f.CVaR95 = tail / nt
	}
	f.MaxDrawP = float64(draws) / float64(paths)
	// Randomised QMC: 16 random shifts of an n-point van der Corput set (Halton's first coordinate). Built as a
	// Brownian bridge, a path's first coordinate fixes W at the end, and the end alone sets the stock's value, so
	// one well-spread coordinate carries the whole estimate.
	const shifts = 16
	n := paths / shifts
	means := make([]float64, shifts)
	for r := range shifts {
		shift := rng.Float64()
		var sum float64
		for i := 1; i <= n; i++ {
			u := math.Mod(radicalInverse(i, primes[0])+shift, 1)
			wEnd := math.Sqrt(float64(days)) * NormInv(Clamp(u, 1e-12, 1-1e-12))
			sum += value * math.Exp(m*float64(days)+s*wEnd)
		}
		means[r] = sum / float64(n)
	}
	f.QMCMean = Mean(means)
	f.QMCSE = Std(means) / math.Sqrt(shifts)
	if f.QMCSE > 0 {
		f.QMCGain = Round(f.MCSE/f.QMCSE, 1)
	}
	f.Mean, f.VaR95, f.CVaR95, f.MCSE, f.QMCMean, f.QMCSE, f.MaxDrawP = Round(f.Mean, 0), Round(f.VaR95, 0), Round(f.CVaR95, 0), Round(f.MCSE, 2), Round(f.QMCMean, 0), Round(f.QMCSE, 2), Round(f.MaxDrawP, 4)
	return f
}

// Bootstrap30 is the distribution of the next h days' sales by a weekly block bootstrap: whole weeks of the last
// year drawn at random and laid end to end, keeping each week's weekday shape.
func Bootstrap30(y []float64, h, paths int, seed uint64) (p10, p50, p90, beatLast float64) {
	n := len(y)
	weeks := (n - 7) / 7
	if weeks < 2 {
		return
	}
	last := Sum(y[max(0, n-h):])
	rng := Rng(seed)
	sums := make([]float64, paths)
	var beat int
	for p := range paths {
		var s float64
		for d := 0; d < h; d += 7 {
			start := n - 7*(1+rng.IntN(weeks))
			for k := 0; k < 7 && d+k < h; k++ {
				s += y[start+k]
			}
		}
		sums[p] = s
		if s > last {
			beat++
		}
	}
	q := quantiles(sums, 0.1, 0.5, 0.9)
	return q[0], q[1], q[2], float64(beat) / float64(paths)
}
