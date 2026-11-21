package quant

import (
	"math"
	"testing"
	"time"
)

// Each test simulates data with known structure and checks the model finds it.

func near(t *testing.T, name string, got, want, tol float64) {
	t.Helper()
	if math.Abs(got-want) > tol {
		t.Errorf("%s = %v, want %v ± %v", name, got, want, tol)
	}
}

func TestLinearAlgebra(t *testing.T) {
	a := [][]float64{{4, 1, 2}, {1, 3, 0}, {2, 0, 5}}
	inv, ok := Inverse(a)
	if !ok {
		t.Fatal("singular")
	}
	p := MatMul(a, inv)
	for i := range 3 {
		for j := range 3 {
			want := 0.0
			if i == j {
				want = 1
			}
			near(t, "A·A⁻¹", p[i][j], want, 1e-9)
		}
	}
	vals, vecs := SymEigen(a)
	for c := range 3 {
		v := []float64{vecs[0][c], vecs[1][c], vecs[2][c]}
		av := MatVec(a, v)
		for i := range 3 {
			near(t, "A·v − λv", av[i], vals[c]*v[i], 1e-8)
		}
	}
	if vals[0] < vals[1] || vals[1] < vals[2] {
		t.Errorf("eigenvalues not sorted: %v", vals)
	}
	l, ok := Cholesky(a)
	if !ok {
		t.Fatal("not positive definite")
	}
	x := CholSolve(l, []float64{1, 2, 3})
	b := MatVec(a, x)
	near(t, "cholesky solve", b[2], 3, 1e-9)
	near(t, "NormInv", NormInv(0.975), 1.959964, 1e-5)
	near(t, "Digamma(1)", Digamma(1), -0.5772156649, 1e-8)
	near(t, "ChiSqSF", ChiSqSF(3.841459, 1), 0.05, 1e-4)
}

func TestDiversity(t *testing.T) {
	d := DiversityOf(map[string]float64{"a": 10, "b": 10, "c": 10, "d": 10}, true)
	near(t, "entropy", d.Entropy, 2, 1e-9)
	near(t, "evenness", d.Evenness, 1, 1e-9)
	near(t, "IoC", d.IoC, 360.0/1560, 1e-4)
	c := DiversityOf(map[string]float64{"a": 97, "b": 1, "c": 1, "d": 1}, true)
	if c.Entropy >= 0.5 || c.IoC < 0.9 || c.Top != "a" {
		t.Errorf("concentrated stream read as %+v", c)
	}
}

func TestSpectralAndWavelet(t *testing.T) {
	rng := Rng(1)
	y := make([]float64, 210)
	noise := make([]float64, 210)
	walk := make([]float64, 512)
	for i := range y {
		y[i] = 10 + 5*math.Sin(2*math.Pi*float64(i)/7) + rng.NormFloat64()
		noise[i] = rng.NormFloat64()
	}
	for i := 1; i < len(walk); i++ {
		walk[i] = walk[i-1] + rng.NormFloat64()
	}
	s := Spectral(y, 3)
	near(t, "weekly period", s.Cycles[0].Period, 7, 0.01)
	if s.P > 0.001 {
		t.Errorf("weekly cycle p = %v", s.P)
	}
	if Spectral(noise, 3).P < 0.01 {
		t.Errorf("white noise looked periodic")
	}
	wn := HaarMODWT(noise, 5)
	ww := HaarMODWT(walk, 5)
	if wn.Levels[0].Share < wn.Levels[4].Share || ww.Levels[4].Share < ww.Levels[0].Share {
		t.Errorf("wavelet variance: noise %+v walk %+v", wn.Levels, ww.Levels)
	}
}

func TestKalmanAndParticle(t *testing.T) {
	rng := Rng(2)
	y := make([]float64, 200)
	for i := range y {
		y[i] = 50 + 0.5*float64(i) + 3*rng.NormFloat64()
		if i%5 == 3 {
			y[i] = math.NaN()
		}
	}
	k := Kalman(y, 30, true)
	near(t, "level", k.Level, 50+0.5*199, 4)
	near(t, "slope", k.Slope, 0.5, 0.1)
	near(t, "30-day sum", k.Sum, 30*(50+0.5*199)+0.5*465, 150)
	c := make([]float64, 150)
	for i := range c {
		c[i] = poissonDraw(rng, 3)
	}
	p := Particle(c, 3)
	near(t, "bills a day", p.Rate, 3, 0.8)
}

func TestArima(t *testing.T) {
	rng := Rng(4)
	y := make([]float64, 400)
	for i := 1; i < len(y); i++ {
		y[i] = 0.6*y[i-1] + rng.NormFloat64()
	}
	for i := range y {
		y[i] += 20
	}
	f, err := Arima(y, 7, 30)
	if err != nil {
		t.Fatal(err)
	}
	if f.D != 0 || f.P < 1 {
		t.Errorf("chose %s for an AR(1)", f.Order)
	}
	if f.P == 1 && f.Q == 0 {
		near(t, "φ", f.Coef[0], 0.6, 0.1)
	}
	near(t, "σ", f.Sigma, 1, 0.1)
	if f.LjungP < 0.05 {
		t.Errorf("residuals still autocorrelated, p = %v", f.LjungP)
	}
	near(t, "long-run forecast", f.Forecast[29], 20, 0.5)
	if !(f.SumLow < f.Sum && f.Sum < f.SumHigh) {
		t.Errorf("interval %v %v %v", f.SumLow, f.Sum, f.SumHigh)
	}
	// A weekly pattern needs the seasonal terms or a large AR.
	w := make([]float64, 280)
	for i := range w {
		w[i] = 10 + 4*float64(i%7) + rng.NormFloat64()
	}
	g, err := Arima(w, 7, 14)
	if err != nil {
		t.Fatal(err)
	}
	naive := SeasonalNaive(w[:266], 7, 14)
	fc, err := g.Refit(w[:266], 14)
	if err != nil {
		t.Fatal(err)
	}
	skill, _, _ := Skill(w[266:], fc, naive)
	if skill < 0 {
		t.Errorf("%s does worse than seasonal naive on a weekly pattern (skill %v)", g.Order, skill)
	}
}

func TestGarch(t *testing.T) {
	rng := Rng(5)
	const omega, alpha, beta = 2e-6, 0.1, 0.85
	r := make([]float64, 3000)
	h := omega / (1 - alpha - beta)
	for i := range r {
		r[i] = math.Sqrt(h) * rng.NormFloat64()
		h = omega + alpha*r[i]*r[i] + beta*h
	}
	g := Garch(r)
	near(t, "persistence", g.Persist, 0.95, 0.04)
	if !g.Clustering {
		t.Errorf("ARCH-LM missed clustering, p = %v", g.ArchLMP)
	}
	near(t, "long-run vol", g.LongVol, math.Sqrt(omega/(1-alpha-beta)), 0.002)
}

func TestSDE(t *testing.T) {
	rng := Rng(6)
	const mu, sigma = 0.12, 0.25
	var obs []Obs
	s, day := 100.0, 0
	for range 1500 {
		gap := 1 + rng.IntN(3)
		dt := float64(gap) / 365
		s *= math.Exp((mu-sigma*sigma/2)*dt + sigma*math.Sqrt(dt)*rng.NormFloat64())
		day += gap
		obs = append(obs, Obs{day, s})
	}
	g := FitGBM(obs)
	near(t, "σ", g.Sigma, sigma, 0.015)
	near(t, "Itô term", g.ItoTerm, sigma*sigma/2, 0.005)
	if math.Abs(g.Mu-mu) > 3*g.MuSE {
		t.Errorf("μ = %v ± %v, want %v", g.Mu, g.MuSE, mu)
	}
	x := make([]float64, 2000)
	x[0] = 10
	for i := 1; i < len(x); i++ {
		x[i] = 10 + 0.8*(x[i-1]-10) + rng.NormFloat64()
	}
	o := FitOU(x)
	near(t, "half-life", o.HalfLife, math.Ln2/-math.Log(0.8), 0.4)
	near(t, "mean", o.Mu, 10, 0.3)
}

func TestHMM(t *testing.T) {
	rng := Rng(7)
	n := 600
	x := make([]float64, n)
	truth := make([]int, n)
	st := 0
	for i := range n {
		if rng.Float64() < 0.05 {
			st = 1 - st
		}
		truth[i] = st
		x[i] = float64(st)*5 + rng.NormFloat64()
	}
	f := HMM(x, func(v float64) float64 { return v })
	if f.K < 2 {
		t.Fatalf("K = %d", f.K)
	}
	near(t, "low mean", f.Means[0], 0, 0.3)
	near(t, "high mean", f.Means[f.K-1], 5, 0.3)
	if f.K == 2 {
		near(t, "stay", f.Trans[0][0], 0.95, 0.04)
	}
	if f.Now != truth[n-1]*(f.K-1) {
		t.Errorf("today's state %d, truth %d", f.Now, truth[n-1])
	}
}

func TestBayes(t *testing.T) {
	rng := Rng(8)
	var obs []PayObs
	for range 150 {
		d := math.Exp(math.Log(21)+0.5*rng.NormFloat64()) - 1
		if rng.Float64() < 0.2 { // still open, seen part way
			obs = append(obs, PayObs{Days: d * rng.Float64(), Open: true, Due: 1000})
			continue
		}
		obs = append(obs, PayObs{Days: d})
	}
	p := PayTimes(obs, 9)
	near(t, "median days to pay", p.Median, 20, 2.5)
	if p.RHat > 1.05 || p.Accept < 0.15 || p.Accept > 0.7 {
		t.Errorf("sampler unhealthy: R̂ %v acceptance %v", p.RHat, p.Accept)
	}
	counts := make([]float64, 140)
	wds := make([]int, 140)
	var saturdays float64
	for i := range counts {
		wds[i] = i % 7
		lam := 3.0
		if wds[i] == 5 {
			lam = 8
		}
		counts[i] = poissonDraw(rng, lam)
		if wds[i] == 5 {
			saturdays += counts[i]
		}
	}
	g := GammaPoisson(counts, wds, 5, 10)
	// With a weak prior the posterior mean sits on the sample mean.
	near(t, "Saturday rate", g.Weekday[5], saturdays/20, 0.05)
	if g.Busiest != 5 || g.BusiestP < 0.9 {
		t.Errorf("busiest %d with %v", g.Busiest, g.BusiestP)
	}
	var pts [][]float64
	for _, c := range [][2]float64{{0, 0}, {6, 0}, {0, 6}} {
		for range 60 {
			pts = append(pts, []float64{c[0] + rng.NormFloat64()*0.5, c[1] + rng.NormFloat64()*0.5})
		}
	}
	v := VBGMM(pts, 8, 11)
	if v.Kept != 3 {
		t.Errorf("VB kept %d segments of 3: %+v", v.Kept, v.Segments)
	}
	var days, vals []float64
	for i := 0; i < 60; i += 1 + rng.IntN(3) {
		days = append(days, float64(i))
		vals = append(vals, 100+10*math.Sin(float64(i)/8)+0.5*rng.NormFloat64())
	}
	gp := GP(days, vals, 60)
	near(t, "GP today", gp.Now, 100+10*math.Sin(60.0/8), 3)
	if gp.AheadSD <= gp.NowSD {
		t.Errorf("GP uncertainty should grow ahead: %v then %v", gp.NowSD, gp.AheadSD)
	}
}

func TestBoostingAndRL(t *testing.T) {
	rng := Rng(12)
	var x [][]float64
	var y []float64
	for range 800 {
		a, b := rng.Float64(), rng.Float64()
		x = append(x, []float64{a, b, rng.Float64()})
		lab := 0.0
		if (a > 0.5) != (b > 0.5) {
			lab = 1
		}
		if rng.Float64() < 0.05 {
			lab = 1 - lab
		}
		y = append(y, lab)
	}
	m := FitGBDT(x[:600], y[:600], 60, 3, 0.2)
	score := make([]float64, 200)
	for i := range score {
		score[i] = m.Prob(x[600+i])
	}
	if auc := AUC(score, y[600:]); auc < 0.85 {
		t.Errorf("AUC %v on XOR", auc)
	}
	if m.Gain[2] > m.Gain[0] || m.Gain[2] > m.Gain[1] {
		t.Errorf("noise feature ranked high: %v", m.Gain)
	}
	weekly := make([]float64, 80)
	for i := range weekly {
		weekly[i] = 100 * poissonDraw(rng, 3)
	}
	p := LearnStock(weekly, 9, 2, 13)
	if p.Cost > p.BaseCost*1.15 {
		t.Errorf("learned policy costs %v, base stock %v", p.Cost, p.BaseCost)
	}
	if p.FillRate < 0.8 {
		t.Errorf("fill rate %v", p.FillRate)
	}
}

// The tape's gradients must match finite differences.
func TestNeuralGradients(t *testing.T) {
	window := []float64{0.5, 1.2, 0.1, 0.9, 1.5, 0.3}
	wds := []int{0, 1, 2, 3, 4, 5}
	for _, m := range []seqModel{newLSTM(3, 1), newAttention(4, len(window), 2)} {
		tp := &tape{}
		out := m.forward(tp, window, wds)
		tp.backward(out)
		w := m.params()
		for _, k := range []int{0, 3, len(w) / 2, len(w) - 2, len(w) - 1} {
			old := w[k]
			const h = 1e-6
			w[k] = old + h
			tp.reset()
			up := tp.val[m.forward(tp, window, wds)]
			w[k] = old - h
			tp.reset()
			down := tp.val[m.forward(tp, window, wds)]
			w[k] = old
			tp.reset()
			m.forward(tp, window, wds)
			out := len(tp.val) - 1
			tp.backward(out)
			near(t, "gradient", tp.grad[k], (up-down)/(2*h), 1e-5)
		}
	}
	rng := Rng(14)
	y := make([]float64, 220)
	for i := range y {
		y[i] = 10 + 6*float64(i%7)/6 + 0.02*float64(i) + 0.5*rng.NormFloat64()
	}
	for _, name := range []string{"LSTM", "Transformer"} {
		f := TrainSeq(name, y, 0, 14, 28, 30, 15, 20*time.Second)
		if len(f.Forecast) != 30 || f.Epochs < 2 || f.Skill < -0.5 {
			t.Errorf("%s: %+v", name, f)
		}
	}
}

func TestStructure(t *testing.T) {
	rng := Rng(16)
	rows := 60
	x := Zeros(rows, 5)
	for i := range rows {
		f := rng.NormFloat64()
		for j := range 4 {
			x[i][j] = f + 0.3*rng.NormFloat64()
		}
		x[i][4] = rng.NormFloat64()
	}
	p := PCA(x, 2)
	if p.Components[0].Explained < 0.6 || p.Components[0].Loadings[4] > 0.3 {
		t.Errorf("PCA %+v", p.Components[0])
	}
	cov := [][]float64{{1, 0, 0}, {0, 4, 0}, {0, 0, 1}}
	h := HRP(cov)
	near(t, "HRP sum", h.Weights[0]+h.Weights[1]+h.Weights[2], 1, 1e-3)
	if !(h.Weights[1] < h.Weights[0]) {
		t.Errorf("HRP gave the volatile item more: %v", h.Weights)
	}
	full := [][]float64{{1, 0.3, 0.1}, {0.3, 1, 0.2}, {0.1, 0.2, 1}}
	prior, view := []float64{0.5, 0.3, 0.2}, []float64{0.2, 0.3, 0.5}
	sure, _ := BlackLitterman(full, prior, view, []float64{1, 1, 1})
	unsure, _ := BlackLitterman(full, prior, view, []float64{0.01, 0.01, 0.01})
	if !(sure.Posterior[2] > unsure.Posterior[2] && unsure.Posterior[2] < 0.3 && sure.Posterior[2] > 0.3) {
		t.Errorf("BL blend: sure %v unsure %v", sure.Posterior, unsure.Posterior)
	}
	k := Kelly(0.15, 0.2, 0.065, 0.02)
	near(t, "Kelly", k.Full, (0.15-0.065)/0.04, 1e-3)
	a := make([]float64, 300)
	b := make([]float64, 300)
	c := make([]float64, 300)
	for i := 1; i < len(a); i++ {
		b[i] = b[i-1] + rng.NormFloat64()
		c[i] = c[i-1] + rng.NormFloat64()
	}
	for i := range a {
		a[i] = 3 + 2*b[i] + rng.NormFloat64()
	}
	ci := Coint(a, b)
	if !ci.Cointegrate {
		t.Errorf("missed cointegration: %+v", ci)
	}
	near(t, "β", ci.Beta, 2, 0.1)
	if Coint(a, c).Cointegrate && Coint(c, b).Cointegrate {
		t.Errorf("independent walks read as cointegrated")
	}
}

func TestShape(t *testing.T) {
	rng := Rng(17)
	var circle [][]float64
	for i := range 40 {
		a := 2 * math.Pi * float64(i) / 40
		circle = append(circle, []float64{math.Cos(a) + 0.03*rng.NormFloat64(), math.Sin(a) + 0.03*rng.NormFloat64()})
	}
	h := Homology(circle)
	if h.MaxLoop < 1 {
		t.Errorf("circle's loop persistence %v", h.MaxLoop)
	}
	var blobs [][]float64
	for _, c := range []float64{0, 10} {
		for range 20 {
			blobs = append(blobs, []float64{c + 0.3*rng.NormFloat64(), 0.3 * rng.NormFloat64()})
		}
	}
	if b := Homology(blobs); b.Clusters != 2 {
		t.Errorf("clusters %d, want 2", b.Clusters)
	}
	y := make([]float64, 140)
	for i := range y {
		y[i] = math.Sin(2*math.Pi*float64(i)/7) + 0.1*rng.NormFloat64()
	}
	if p := Homology(Landmarks(SlidingWindow(y, 7), 50)); p.MaxLoop < 0.5 {
		t.Errorf("weekly series' sliding-window loop %v", p.MaxLoop)
	}
	logistic := make([]float64, 600)
	logistic[0] = 0.3
	for i := 1; i < len(logistic); i++ {
		logistic[i] = 4 * logistic[i-1] * (1 - logistic[i-1])
	}
	if l := Lyapunov(logistic, 18); l.Verdict != "chaotic" {
		t.Errorf("logistic map read as %+v", l)
	}
	noise := make([]float64, 600)
	for i := range noise {
		noise[i] = rng.NormFloat64()
	}
	if l := Lyapunov(noise, 19); l.Verdict == "chaotic" {
		t.Errorf("noise read as chaotic: %+v", l)
	}
	w := Wasserstein1([]Mass{{0, 1}, {1, 1}}, []Mass{{1, 1}, {2, 1}})
	near(t, "W1", w.W1, 1, 1e-9)
	near(t, "shift", w.Shift, 1, 1e-9)
	// x⁴ + x + 1: s_n = s_n−3 ⊕ s_n−4.
	bits := []byte{1, 0, 0, 0}
	for len(bits) < 30 {
		n := len(bits)
		bits = append(bits, bits[n-3]^bits[n-4])
	}
	l, _ := LinearComplexity(bits[:29])
	if l != 4 || NextBit(bits[:29]) != bits[29] {
		t.Errorf("BM complexity %d, next %d want %d", l, NextBit(bits[:29]), bits[29])
	}
	idx, ok := SubsetSum([]int64{1250, 3400, 999, 15000, 220, 4780}, 1250+999+4780, 0)
	if !ok || len(idx) != 3 {
		t.Errorf("subset sum %v %v", idx, ok)
	}
	if _, ok := SubsetSum([]int64{10, 20, 30}, 15, 0); ok {
		t.Errorf("found a sum that is not there")
	}
	v := StockVaR(1e6, 0.0002, 0.01, 30, 16000, 20)
	near(t, "mean value", v.Mean, 1e6*math.Exp((0.0002+0.00005)*30), 3000)
	if v.QMCGain < 2 {
		t.Errorf("QMC gave little: %+v", v)
	}
	if v.VaR95 <= 0 || v.CVaR95 < v.VaR95 {
		t.Errorf("VaR %v CVaR %v", v.VaR95, v.CVaR95)
	}
}
