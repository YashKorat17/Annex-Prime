package quant

import (
	"math"
	"slices"
)

// ---------- Markov chain Monte Carlo: Metropolis–Hastings on days to pay ----------

// PayObs is one bill's payment time: Days from the bill to its payment, or, when Open, the days it has been
// waiting so far (right-censored: it is known only to take longer). Due is what is still owed on an open bill.
type PayObs struct {
	Days float64
	Open bool
	Due  float64
}

// PayFit is the posterior of a log-normal time to pay, log(days + 1) ~ N(μ, σ²), sampled by random-walk
// Metropolis–Hastings over (μ, log σ) with weak priors, on two chains so their agreement (R̂) can be checked.
// Open bills count through the survival function, so slow payers still waiting are not left out.
type PayFit struct {
	Paid       int     `json:"paid"`
	Open       int     `json:"open"`
	Median     float64 `json:"median"` // the posterior mean of the median days to pay, and its 90% credible interval
	MedianLow  float64 `json:"medianLow"`
	MedianHigh float64 `json:"medianHigh"`
	Within30   float64 `json:"within30"` // the chance a bill is paid within 30 days
	Within30Lo float64 `json:"within30Low"`
	Within30Hi float64 `json:"within30High"`
	Collect30  float64 `json:"collect30"` // what the open bills are expected to bring in over the next 30 days
	OpenDue    float64 `json:"openDue"`   // what they owe in all
	Accept     float64 `json:"accept"`    // the sampler's acceptance rate (0.2–0.5 is healthy)
	RHat       float64 `json:"rhat"`      // Gelman–Rubin over μ: near 1 means the chains agree
	Samples    int     `json:"samples"`   //
	PosteriorM float64 `json:"posteriorMu"`
	PosteriorS float64 `json:"posteriorSigma"`
}

// payStats are the sufficient statistics of the paid bills (count and the sums of log(days + 1) and its square)
// and the open bills grouped by their whole days waiting, so one step of the sampler costs a few dozen terms,
// not one per bill.
type payStats struct {
	n, s1, s2 float64
	open      map[float64]float64 // log(days + 1) → how many open bills have waited that long
}

func payStatsOf(obs []PayObs) payStats {
	st := payStats{open: map[float64]float64{}}
	for _, o := range obs {
		l := math.Log(o.Days + 1)
		if o.Open {
			st.open[l]++
			continue
		}
		st.n++
		st.s1 += l
		st.s2 += l * l
	}
	return st
}

// payLogPost is the log posterior up to a constant: the paid bills' log-normal density (the Jacobian 1/(d+1) is
// constant in the parameters and left out) and the open bills' survival.
func payLogPost(st payStats, mu, ls float64) float64 {
	s := math.Exp(ls)
	// Priors: μ ~ N(log 15, 2²), log σ ~ N(0, 1).
	lp := -0.5*((mu-math.Log(15))/2)*((mu-math.Log(15))/2) - 0.5*ls*ls
	lp += -st.n*ls - (st.s2-2*mu*st.s1+st.n*mu*mu)/(2*s*s)
	for l, c := range st.open {
		lp += c * math.Log(math.Max(1-NormCDF((l-mu)/s), 1e-300))
	}
	return lp
}

func PayTimes(obs []PayObs, seed uint64) PayFit {
	f := PayFit{}
	var logs []float64
	for _, o := range obs {
		if o.Open {
			f.Open++
			f.OpenDue += o.Due
		} else {
			f.Paid++
			logs = append(logs, math.Log(o.Days+1))
		}
	}
	st := payStatsOf(obs)
	const iters, burn, chains = 12000, 4000, 2
	start := []float64{Mean(logs), math.Log(math.Max(Std(logs), 0.3))}
	draws := make([][][2]float64, chains)
	accepted, total := 0, 0
	for ch := range chains {
		rng := Rng(seed + uint64(ch)*7919)
		mu, ls := start[0]+float64(ch)*0.5-0.25, start[1]
		lp := payLogPost(st, mu, ls)
		step := [2]float64{0.3, 0.2}
		acc := 0
		for it := range iters {
			pm, pl := mu+step[0]*rng.NormFloat64(), ls+step[1]*rng.NormFloat64()
			np := payLogPost(st, pm, pl)
			if math.Log(rng.Float64()) < np-lp {
				mu, ls, lp = pm, pl, np
				acc++
			}
			// Tune the step during burn-in towards a 30–40% acceptance rate, then hold it fixed.
			if it < burn && (it+1)%200 == 0 {
				rate := float64(acc) / 200
				scale := math.Exp(rate - 0.35)
				step[0] *= scale
				step[1] *= scale
				acc = 0
			}
			if it >= burn {
				draws[ch] = append(draws[ch], [2]float64{mu, ls})
				total++
				if it > burn && draws[ch][len(draws[ch])-1] != draws[ch][len(draws[ch])-2] {
					accepted++
				}
			}
		}
	}
	f.Accept = Round(float64(accepted)/float64(max(1, total-chains)), 3)
	f.RHat = Round(rHat(draws), 4)
	var medians, within []float64
	var collect float64
	for _, ch := range draws {
		for i, d := range ch {
			if i%4 != 0 { // thin to cut the chains' autocorrelation
				continue
			}
			mu, s := d[0], math.Exp(d[1])
			medians = append(medians, math.Exp(mu)-1)
			within = append(within, NormCDF((math.Log(31)-mu)/s))
			for _, o := range obs {
				if !o.Open || o.Due <= 0 {
					continue
				}
				sNow := 1 - NormCDF((math.Log(o.Days+1)-mu)/s)
				sLater := 1 - NormCDF((math.Log(o.Days+31)-mu)/s)
				if sNow > 1e-12 {
					collect += o.Due * (sNow - sLater) / sNow
				}
			}
		}
	}
	f.Samples = len(medians)
	q := quantiles(medians, 0.05, 0.95)
	f.Median, f.MedianLow, f.MedianHigh = Round(Mean(medians), 2), Round(q[0], 2), Round(q[1], 2)
	w := quantiles(within, 0.05, 0.95)
	f.Within30, f.Within30Lo, f.Within30Hi = Round(Mean(within), 3), Round(w[0], 3), Round(w[1], 3)
	f.Collect30 = Round(collect/float64(max(1, f.Samples)), 0)
	var mus, sig []float64
	for _, ch := range draws {
		for _, d := range ch {
			mus = append(mus, d[0])
			sig = append(sig, math.Exp(d[1]))
		}
	}
	f.PosteriorM, f.PosteriorS = Round(Mean(mus), 4), Round(Mean(sig), 4)
	return f
}

// rHat is the Gelman–Rubin potential scale reduction over the chains' first parameter.
func rHat(chains [][][2]float64) float64 {
	m := float64(len(chains))
	n := float64(len(chains[0]))
	means := make([]float64, len(chains))
	var w float64
	for i, ch := range chains {
		xs := make([]float64, len(ch))
		for j, d := range ch {
			xs[j] = d[0]
		}
		means[i] = Mean(xs)
		w += Var(xs)
	}
	w /= m
	b := n * Var(means)
	if w == 0 {
		return 1
	}
	vhat := (n-1)/n*w + b/n
	return math.Sqrt(vhat / w)
}

// ---------- Bayesian inference: Gamma–Poisson ----------

// RateFit is the conjugate posterior of a Poisson rate (bills a day) under a Gamma(α₀, β₀) prior, overall and by
// weekday, with the posterior predictive of a day.
type RateFit struct {
	Days       int       `json:"days"`
	Events     float64   `json:"events"`
	Rate       float64   `json:"rate"` // the posterior mean and 90% credible interval of bills a day
	Low        float64   `json:"low"`
	High       float64   `json:"high"`
	Weekday    []float64 `json:"weekday"`    // posterior mean by weekday, Monday first
	AtLeastOne float64   `json:"atLeastOne"` // the chance of at least one bill tomorrow (negative binomial predictive)
	Week       float64   `json:"week"`       // the expected bills in the next 7 days and its 90% predictive interval
	WeekLow    float64   `json:"weekLow"`
	WeekHigh   float64   `json:"weekHigh"`
	Busiest    int       `json:"busiest"`
	BusiestP   float64   `json:"busiestP"` // the posterior chance the busiest weekday really is the busiest
}

// gammaDraw draws Gamma(shape, rate) by Marsaglia–Tsang.
func gammaDraw(rng interface {
	NormFloat64() float64
	Float64() float64
}, shape, rate float64) float64 {
	if shape < 1 {
		return gammaDraw(rng, shape+1, rate) * math.Pow(rng.Float64(), 1/shape)
	}
	d := shape - 1.0/3
	c := 1 / math.Sqrt(9*d)
	for {
		x := rng.NormFloat64()
		v := 1 + c*x
		if v <= 0 {
			continue
		}
		v = v * v * v
		u := rng.Float64()
		if math.Log(u) < 0.5*x*x+d-d*v+d*math.Log(v) {
			return d * v / rate
		}
	}
}

// poissonDraw for a modest mean (Knuth below 30, a normal approximation above).
func poissonDraw(rng interface {
	NormFloat64() float64
	Float64() float64
}, lam float64) float64 {
	if lam > 30 {
		return math.Max(0, math.Round(lam+math.Sqrt(lam)*rng.NormFloat64()))
	}
	l, k, p := math.Exp(-lam), 0.0, 1.0
	for {
		p *= rng.Float64()
		if p <= l {
			return k
		}
		k++
	}
}

// GammaPoisson takes counts by day with each day's weekday (Monday 0) and tomorrow's weekday.
func GammaPoisson(counts []float64, weekdays []int, tomorrow int, seed uint64) RateFit {
	const a0, b0 = 0.5, 0.1 // a weak prior: half a bill over a tenth of a day
	f := RateFit{Days: len(counts), Events: Sum(counts)}
	a, b := a0+f.Events, b0+float64(len(counts))
	f.Rate = a / b
	rng := Rng(seed)
	draws := make([]float64, 4000)
	for i := range draws {
		draws[i] = gammaDraw(rng, a, b)
	}
	q := quantiles(draws, 0.05, 0.95)
	f.Low, f.High = q[0], q[1]
	wa, wb := make([]float64, 7), make([]float64, 7)
	for i := range 7 {
		wa[i], wb[i] = a0, b0
	}
	for i, c := range counts {
		wa[weekdays[i]] += c
		wb[weekdays[i]]++
	}
	f.Weekday = make([]float64, 7)
	for i := range 7 {
		f.Weekday[i] = Round(wa[i]/wb[i], 3)
		if f.Weekday[i] > f.Weekday[f.Busiest] {
			f.Busiest = i
		}
	}
	// Tomorrow: the negative binomial predictive, P(0) = (β/(β+1))^α.
	f.AtLeastOne = Round(1-math.Pow(wb[tomorrow]/(wb[tomorrow]+1), wa[tomorrow]), 3)
	week := make([]float64, 2000)
	wins := 0
	for i := range week {
		var top, topDay float64 = -1, -1
		for d := range 7 {
			lam := gammaDraw(rng, wa[d], wb[d])
			week[i] += poissonDraw(rng, lam)
			if lam > top {
				top, topDay = lam, float64(d)
			}
		}
		if int(topDay) == f.Busiest {
			wins++
		}
	}
	wq := quantiles(week, 0.05, 0.95)
	f.Week, f.WeekLow, f.WeekHigh = Round(Mean(week), 2), wq[0], wq[1]
	f.BusiestP = Round(float64(wins)/float64(len(week)), 3)
	f.Rate, f.Low, f.High = Round(f.Rate, 3), Round(f.Low, 3), Round(f.High, 3)
	return f
}

// ---------- Variational Bayes: a Gaussian mixture with automatic segment count ----------

// Segment is one component the variational mixture kept: its share and its centre in the features' own units.
type Segment struct {
	Share  float64   `json:"share"`
	Centre []float64 `json:"centre"`
	Size   int       `json:"size"`
}

type VBFit struct {
	Start    int       `json:"start"`    // components it started with
	Kept     int       `json:"kept"`     // components with a share over 2%: the segments the data supports
	Segments []Segment `json:"segments"` // largest first
	Bound    float64   `json:"bound"`    // the log of the responsibilities' normalisers summed: what convergence watches
	Iter     int       `json:"iter"`
	Labels   []int     `json:"-"` // each point's segment (index into Segments), -1 when it fell in a pruned one
}

// VBGMM is Bishop's variational Gaussian mixture (Pattern Recognition and Machine Learning §10.2): a Dirichlet
// prior with α₀ well below 1 lets the data switch off the components it does not need, so the number of segments
// is learned, not chosen. Points are standardised first; centres come back in the original units.
func VBGMM(points [][]float64, k int, seed uint64) VBFit {
	n, d := len(points), len(points[0])
	mean, sd := make([]float64, d), make([]float64, d)
	for j := range d {
		col := make([]float64, n)
		for i := range n {
			col[i] = points[i][j]
		}
		mean[j], sd[j] = Mean(col), math.Max(Std(col), 1e-9)
	}
	x := Zeros(n, d)
	for i := range n {
		for j := range d {
			x[i][j] = (points[i][j] - mean[j]) / sd[j]
		}
	}
	const alpha0, beta0 = 1e-3, 1.0
	nu0 := float64(d)
	W0inv := Identity(d) // W₀ = I
	m0 := make([]float64, d)
	// Responsibilities start from k-means++ style seeds.
	rng := Rng(seed)
	r := Zeros(n, k)
	centres := [][]float64{x[rng.IntN(n)]}
	for len(centres) < k {
		dist := make([]float64, n)
		var tot float64
		for i := range n {
			best := math.Inf(1)
			for _, c := range centres {
				var s float64
				for j := range d {
					s += (x[i][j] - c[j]) * (x[i][j] - c[j])
				}
				best = math.Min(best, s)
			}
			dist[i] = best
			tot += best
		}
		u, acc, pick := rng.Float64()*tot, 0.0, n-1
		for i := range n {
			acc += dist[i]
			if acc >= u {
				pick = i
				break
			}
		}
		centres = append(centres, x[pick])
	}
	for i := range n {
		best, arg := math.Inf(1), 0
		for c, ce := range centres {
			var s float64
			for j := range d {
				s += (x[i][j] - ce[j]) * (x[i][j] - ce[j])
			}
			if s < best {
				best, arg = s, c
			}
		}
		r[i][arg] = 1
	}
	alpha, beta, nu := make([]float64, k), make([]float64, k), make([]float64, k)
	m := Zeros(k, d)
	W := make([][][]float64, k)
	fit := VBFit{Start: k}
	prevBound := math.Inf(-1)
	for it := 0; it < 300; it++ {
		fit.Iter = it + 1
		// M step: the variational posteriors of the weights, means and precisions.
		for c := range k {
			var nk float64
			xbar := make([]float64, d)
			for i := range n {
				nk += r[i][c]
				for j := range d {
					xbar[j] += r[i][c] * x[i][j]
				}
			}
			nkSafe := math.Max(nk, 1e-10)
			for j := range d {
				xbar[j] /= nkSafe
			}
			S := Zeros(d, d)
			for i := range n {
				for a := range d {
					for b := range d {
						S[a][b] += r[i][c] * (x[i][a] - xbar[a]) * (x[i][b] - xbar[b])
					}
				}
			}
			alpha[c] = alpha0 + nk
			beta[c] = beta0 + nk
			nu[c] = nu0 + nk
			for j := range d {
				m[c][j] = (beta0*m0[j] + nk*xbar[j]) / beta[c]
			}
			Winv := Zeros(d, d)
			for a := range d {
				for b := range d {
					Winv[a][b] = W0inv[a][b] + S[a][b] + beta0*nk/(beta0+nk)*(xbar[a]-m0[a])*(xbar[b]-m0[b])
				}
			}
			if inv, ok := Inverse(Winv); ok {
				W[c] = inv
			} else {
				W[c] = Identity(d)
			}
		}
		// E step: responsibilities from the expected log weights and log precisions.
		var aSum float64
		for c := range k {
			aSum += alpha[c]
		}
		logPi, logLam := make([]float64, k), make([]float64, k)
		for c := range k {
			logPi[c] = Digamma(alpha[c]) - Digamma(aSum)
			l := float64(d) * math.Ln2
			for j := 1; j <= d; j++ {
				l += Digamma((nu[c] + 1 - float64(j)) / 2)
			}
			l += math.Log(math.Max(det(W[c]), 1e-300))
			logLam[c] = l
		}
		var bound float64
		for i := range n {
			lr := make([]float64, k)
			mx := math.Inf(-1)
			for c := range k {
				diff := make([]float64, d)
				for j := range d {
					diff[j] = x[i][j] - m[c][j]
				}
				q := quad(W[c], diff)
				lr[c] = logPi[c] + 0.5*logLam[c] - float64(d)/(2*beta[c]) - nu[c]/2*q
				mx = math.Max(mx, lr[c])
			}
			var s float64
			for c := range k {
				lr[c] = math.Exp(lr[c] - mx)
				s += lr[c]
			}
			for c := range k {
				r[i][c] = lr[c] / s
			}
			bound += mx + math.Log(s)
		}
		fit.Bound = Round(bound, 3)
		if math.Abs(bound-prevBound) < 1e-6*math.Abs(bound) {
			break
		}
		prevBound = bound
	}
	var aSum float64
	for c := range k {
		aSum += alpha[c]
	}
	type comp struct {
		c     int
		share float64
	}
	var comps []comp
	for c := range k {
		share := alpha[c] / aSum
		if share > 0.02 {
			comps = append(comps, comp{c, share})
		}
	}
	slices.SortFunc(comps, func(a, b comp) int {
		switch {
		case a.share > b.share:
			return -1
		case a.share < b.share:
			return 1
		}
		return 0
	})
	index := map[int]int{}
	for i, cp := range comps {
		index[cp.c] = i
		centre := make([]float64, d)
		for j := range d {
			centre[j] = Round(m[cp.c][j]*sd[j]+mean[j], 3)
		}
		fit.Segments = append(fit.Segments, Segment{Share: Round(cp.share, 3), Centre: centre})
	}
	fit.Kept = len(comps)
	fit.Labels = make([]int, n)
	for i := range n {
		arg := 0
		for c := range k {
			if r[i][c] > r[i][arg] {
				arg = c
			}
		}
		if s, ok := index[arg]; ok {
			fit.Labels[i] = s
			fit.Segments[s].Size++
		} else {
			fit.Labels[i] = -1
		}
	}
	return fit
}

func det(a [][]float64) float64 {
	l, ok := Cholesky(a)
	if !ok {
		return 0
	}
	p := 1.0
	for i := range l {
		p *= l[i][i] * l[i][i]
	}
	return p
}

func quad(a [][]float64, v []float64) float64 {
	var s float64
	for i := range v {
		for j := range v {
			s += v[i] * a[i][j] * v[j]
		}
	}
	return s
}

// ---------- Gaussian processes ----------

// GPFit is Gaussian-process regression with a squared-exponential kernel and white noise, its three
// hyperparameters set by maximising the marginal likelihood (type-II maximum likelihood). It reads irregular,
// sparse readings (such as the fine rate on the days a bill was made) and gives a smooth curve with honest error
// bars that widen away from the data.
type GPFit struct {
	N           int       `json:"n"`
	LengthDays  float64   `json:"lengthDays"` // how far apart two days must be to move independently
	SignalSD    float64   `json:"signalSd"`
	NoiseSD     float64   `json:"noiseSd"`
	LogML       float64   `json:"logMl"`
	At          []float64 `json:"at"`   // the days predicted (relative to the last reading), with mean and 90% band
	Mean        []float64 `json:"mean"` //
	Low         []float64 `json:"low"`  //
	High        []float64 `json:"high"` //
	Now         float64   `json:"now"`  // the prediction today and its standard deviation
	NowSD       float64   `json:"nowSd"`
	Ahead       float64   `json:"ahead"` // the prediction 7 days on
	AheadSD     float64   `json:"aheadSd"`
	LastReading float64   `json:"lastReading"`
}

func gpKernel(a, b, l, sf2 float64) float64 { return sf2 * math.Exp(-(a-b)*(a-b)/(2*l*l)) }

// GP fits days → values and predicts at today (days relative to the same origin) and 7 days on.
func GP(days, values []float64, today float64) GPFit {
	n := len(days)
	if n > 120 { // the newest 120: the cost is n³, and today's rate depends on the latest readings
		days, values = days[n-120:], values[n-120:]
		n = 120
	}
	ym, ys := Mean(values), math.Max(Std(values), 1e-9)
	y := make([]float64, n)
	for i, v := range values {
		y[i] = (v - ym) / ys
	}
	span := math.Max(days[n-1]-days[0], 1)
	nlml := func(p []float64) float64 {
		l, sf2, sn2 := math.Exp(p[0]), math.Exp(p[1]), math.Exp(p[2])
		if l < 0.5 || l > 50*span || sn2 < 1e-6 {
			return math.Inf(1)
		}
		K := Zeros(n, n)
		for i := range n {
			for j := range n {
				K[i][j] = gpKernel(days[i], days[j], l, sf2)
			}
			K[i][i] += sn2
		}
		L, ok := Cholesky(K)
		if !ok {
			return math.Inf(1)
		}
		a := CholSolve(L, y)
		var v float64
		for i := range n {
			v += 0.5*y[i]*a[i] + math.Log(L[i][i])
		}
		return v + 0.5*float64(n)*math.Log(2*math.Pi)
	}
	p, best := Minimize(nlml, []float64{math.Log(span / 4), 0, math.Log(0.1)}, 1, 400)
	l, sf2, sn2 := math.Exp(p[0]), math.Exp(p[1]), math.Exp(p[2])
	K := Zeros(n, n)
	for i := range n {
		for j := range n {
			K[i][j] = gpKernel(days[i], days[j], l, sf2)
		}
		K[i][i] += sn2
	}
	L, ok := Cholesky(K)
	if !ok {
		return GPFit{N: n}
	}
	alpha := CholSolve(L, y)
	predict := func(t float64) (float64, float64) {
		ks := make([]float64, n)
		for i := range n {
			ks[i] = gpKernel(t, days[i], l, sf2)
		}
		var mu float64
		for i := range n {
			mu += ks[i] * alpha[i]
		}
		v := CholSolve(L, ks)
		var s float64
		for i := range n {
			s += ks[i] * v[i]
		}
		return mu*ys + ym, math.Sqrt(math.Max(sf2-s+sn2, 0)) * ys
	}
	f := GPFit{N: n, LengthDays: Round(l, 2), SignalSD: Round(math.Sqrt(sf2)*ys, 4), NoiseSD: Round(math.Sqrt(sn2)*ys, 4), LogML: Round(-best, 3), LastReading: values[n-1]}
	f.Now, f.NowSD = predict(today)
	f.Ahead, f.AheadSD = predict(today + 7)
	from := math.Max(days[0], today-60)
	stepDays := math.Max(1, math.Round((today+7-from)/30))
	for t := from; t <= today+7; t += stepDays {
		mu, sd := predict(t)
		f.At = append(f.At, t-today)
		f.Mean = append(f.Mean, Round(mu, 2))
		f.Low = append(f.Low, Round(mu-1.6449*sd, 2))
		f.High = append(f.High, Round(mu+1.6449*sd, 2))
	}
	f.Now, f.NowSD, f.Ahead, f.AheadSD = Round(f.Now, 2), Round(f.NowSD, 2), Round(f.Ahead, 2), Round(f.AheadSD, 2)
	return f
}
