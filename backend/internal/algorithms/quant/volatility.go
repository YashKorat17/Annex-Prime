package quant

import (
	"math"
)

// ---------- GARCH family: GARCH(1,1), GJR-GARCH(1,1), EGARCH(1,1) ----------

// Obs is one reading of a series on a day (days since 1970-01-01), such as the fine rate on a bill.
type Obs struct {
	Day   int
	Value float64
}

// Returns turns readings into log returns scaled to one day (r/√gap), skipping gaps over maxGap days.
func Returns(obs []Obs, maxGap int) (r []float64, gaps []float64) {
	for i := 1; i < len(obs); i++ {
		g := obs[i].Day - obs[i-1].Day
		if g <= 0 || g > maxGap || obs[i].Value <= 0 || obs[i-1].Value <= 0 {
			continue
		}
		r = append(r, math.Log(obs[i].Value/obs[i-1].Value)/math.Sqrt(float64(g)))
		gaps = append(gaps, float64(g))
	}
	return r, gaps
}

type GarchModel struct {
	Name   string  `json:"name"`
	LogLik float64 `json:"logLik"`
	AIC    float64 `json:"aic"`
	Omega  float64 `json:"omega"`
	Alpha  float64 `json:"alpha"`
	Beta   float64 `json:"beta"`
	Gamma  float64 `json:"gamma"` // the leverage term: falls raise volatility more than rises (GJR, EGARCH)
	var1   float64
	lrVar  float64
	pers   float64
}

type GarchFit struct {
	Best       GarchModel   `json:"best"`
	Models     []GarchModel `json:"models"`
	N          int          `json:"n"`
	DailyVol   float64      `json:"dailyVol"`   // tomorrow's standard deviation of the daily return
	LongVol    float64      `json:"longVol"`    // the long-run daily standard deviation
	AnnualVol  float64      `json:"annualVol"`  // √365 × today's
	Persist    float64      `json:"persist"`    // how much of a shock's variance is left the next day
	HalfLife   float64      `json:"halfLife"`   // days for a volatility shock to halve
	Vol30      float64      `json:"vol30"`      // the standard deviation of the 30-day return
	Leverage   bool         `json:"leverage"`   // falls move volatility more than rises
	SampleVol  float64      `json:"sampleVol"`  // the plain standard deviation, for comparison
	Kurtosis   float64      `json:"kurtosis"`   // excess kurtosis of the returns (fat tails above 0)
	ArchLMP    float64      `json:"archLmP"`    // Engle's ARCH-LM test: below 0.05, volatility clusters
	Clustering bool         `json:"clustering"` //
}

func sigmoid(x float64) float64 { return 1 / (1 + math.Exp(-x)) }

// garchLL runs one model over the returns and gives its log-likelihood and tomorrow's variance.
func garchLL(name string, r []float64, x []float64, v0 float64) (ll float64, m GarchModel) {
	m.Name = name
	h := v0
	logh := math.Log(v0)
	switch name {
	case "GARCH(1,1)":
		pi, sh := sigmoid(x[1]), sigmoid(x[2])
		m.Omega, m.Alpha, m.Beta = math.Exp(x[0]), pi*sh, pi*(1-sh)
		m.pers = pi
	case "GJR-GARCH(1,1)":
		pi := sigmoid(x[1])
		ea, eg := math.Exp(x[2]), math.Exp(x[3])
		s := ea + eg + 1
		m.Omega, m.Alpha, m.Gamma, m.Beta = math.Exp(x[0]), pi*ea/s, 2*pi*eg/s, pi/s
		m.pers = pi
	case "EGARCH(1,1)":
		m.Omega, m.Alpha, m.Gamma, m.Beta = x[0], x[1], x[2], math.Tanh(x[3])
		m.pers = math.Abs(m.Beta)
	}
	for _, rt := range r {
		if name == "EGARCH(1,1)" {
			h = math.Exp(logh)
		}
		if h <= 1e-300 || math.IsNaN(h) || math.IsInf(h, 0) {
			return math.Inf(-1), m
		}
		ll += -0.5 * (math.Log(2*math.Pi*h) + rt*rt/h)
		switch name {
		case "GARCH(1,1)":
			h = m.Omega + m.Alpha*rt*rt + m.Beta*h
		case "GJR-GARCH(1,1)":
			neg := 0.0
			if rt < 0 {
				neg = 1
			}
			h = m.Omega + (m.Alpha+m.Gamma*neg)*rt*rt + m.Beta*h
		case "EGARCH(1,1)":
			z := rt / math.Sqrt(h)
			logh = m.Omega + m.Alpha*(math.Abs(z)-math.Sqrt(2/math.Pi)) + m.Gamma*z + m.Beta*logh
			h = math.Exp(logh)
		}
	}
	m.var1 = h
	switch name {
	case "EGARCH(1,1)":
		m.lrVar = math.Exp(m.Omega / (1 - m.Beta))
	default:
		m.lrVar = m.Omega / math.Max(1e-9, 1-m.pers)
	}
	return ll, m
}

// Garch fits the three models to daily returns by maximum likelihood and keeps the one with the lowest AIC.
func Garch(r []float64) GarchFit {
	mean := Mean(r)
	x := make([]float64, len(r))
	for i, v := range r {
		x[i] = v - mean
	}
	v0 := Var(x)
	fit := GarchFit{N: len(x), SampleVol: math.Sqrt(v0)}
	if v0 == 0 {
		return fit
	}
	var m4 float64
	for _, v := range x {
		m4 += v * v * v * v
	}
	fit.Kurtosis = Round(m4/float64(len(x))/(v0*v0)-3, 3)
	fit.ArchLMP = archLM(x, 5)
	fit.Clustering = fit.ArchLMP < 0.05
	starts := map[string][]float64{
		"GARCH(1,1)":     {math.Log(v0 * 0.1), 2, 0.5 - 2},
		"GJR-GARCH(1,1)": {math.Log(v0 * 0.1), 2, -1, -2},
		"EGARCH(1,1)":    {math.Log(v0) * 0.1, 0.1, 0, math.Atanh(0.9)},
	}
	best := -1
	for _, name := range []string{"GARCH(1,1)", "GJR-GARCH(1,1)", "EGARCH(1,1)"} {
		nll := func(p []float64) float64 {
			ll, _ := garchLL(name, x, p, v0)
			return -ll
		}
		p, v := Minimize(nll, starts[name], 0.5, 1500)
		if math.IsInf(v, 1) {
			continue
		}
		ll, m := garchLL(name, x, p, v0)
		m.LogLik = Round(ll, 3)
		m.AIC = Round(2*float64(len(p))-2*ll, 3)
		m.Omega, m.Alpha, m.Beta, m.Gamma = Round(m.Omega, 10), Round(m.Alpha, 4), Round(m.Beta, 4), Round(m.Gamma, 4)
		fit.Models = append(fit.Models, m)
		if best < 0 || m.AIC < fit.Models[best].AIC {
			best = len(fit.Models) - 1
		}
	}
	if best < 0 {
		return fit
	}
	b := fit.Models[best]
	fit.Best = b
	fit.DailyVol = Round(math.Sqrt(b.var1), 6)
	fit.LongVol = Round(math.Sqrt(b.lrVar), 6)
	fit.AnnualVol = Round(math.Sqrt(b.var1*365), 4)
	fit.Persist = Round(b.pers, 4)
	if b.pers > 0 && b.pers < 1 {
		fit.HalfLife = Round(math.Log(0.5)/math.Log(b.pers), 2)
	}
	// The 30-day variance: each day's expected variance decays from tomorrow's towards the long run.
	var v30 float64
	for k := range 30 {
		v30 += b.lrVar + math.Pow(b.pers, float64(k))*(b.var1-b.lrVar)
	}
	fit.Vol30 = Round(math.Sqrt(math.Max(0, v30)), 6)
	// GJR's γ adds to falls' impact; EGARCH's γ multiplies the signed shock, so a negative one is the same effect.
	fit.Leverage = (b.Name == "GJR-GARCH(1,1)" && b.Gamma > 0.02) || (b.Name == "EGARCH(1,1)" && b.Gamma < -0.02)
	fit.SampleVol = Round(fit.SampleVol, 6)
	return fit
}

// archLM is Engle's Lagrange multiplier test: regress squared returns on their lags; n·R² is chi-square.
func archLM(x []float64, lags int) float64 {
	if len(x) < lags+10 {
		return 1
	}
	sq := make([]float64, len(x))
	for i, v := range x {
		sq[i] = v * v
	}
	var rows [][]float64
	var y []float64
	for t := lags; t < len(sq); t++ {
		row := []float64{1}
		for i := 1; i <= lags; i++ {
			row = append(row, sq[t-i])
		}
		rows = append(rows, row)
		y = append(y, sq[t])
	}
	_, resid, _, ok := OLS(rows, y)
	if !ok {
		return 1
	}
	my := Mean(y)
	var ssr, sst float64
	for i := range y {
		ssr += resid[i] * resid[i]
		sst += (y[i] - my) * (y[i] - my)
	}
	if sst == 0 {
		return 1
	}
	r2 := 1 - ssr/sst
	return Round(ChiSqSF(float64(len(y))*r2, lags), 4)
}

// ---------- Stochastic differential equations and Itô's calculus ----------

// GBMFit is geometric Brownian motion dS = μS dt + σS dW fitted to irregular readings. By Itô's lemma
// d(log S) = (μ − σ²/2) dt + σ dW, so the log returns over gaps Δ are normal with mean (μ − σ²/2)Δ and variance
// σ²Δ; the maximum likelihood estimates follow in closed form. Rates are a year (365 days).
type GBMFit struct {
	Mu        float64 `json:"mu"`        // the drift of the price itself (mean growth a year)
	LogDrift  float64 `json:"logDrift"`  // μ − σ²/2, the growth of the median path
	ItoTerm   float64 `json:"itoTerm"`   // σ²/2, the gap between the two (Itô's correction)
	Sigma     float64 `json:"sigma"`     // volatility a year
	MuSE      float64 `json:"muSe"`      // the drift's standard error: drift is hard to tell from noise
	Years     float64 `json:"years"`     // the span of the readings
	N         int     `json:"n"`         //
	Last      float64 `json:"last"`      // the last reading
	Median30  float64 `json:"median30"`  // the price in 30 days: median, mean and the 5–95% band
	Mean30    float64 `json:"mean30"`    //
	Low30     float64 `json:"low30"`     //
	High30    float64 `json:"high30"`    //
	Distinct  bool    `json:"distinct"`  // the drift is more than two standard errors from 0
	MaxGapDay int     `json:"maxGapDay"` //
}

func FitGBM(obs []Obs) GBMFit {
	var r, dt []float64
	f := GBMFit{N: len(obs)}
	for i := 1; i < len(obs); i++ {
		g := obs[i].Day - obs[i-1].Day
		if g <= 0 || obs[i].Value <= 0 || obs[i-1].Value <= 0 {
			continue
		}
		f.MaxGapDay = max(f.MaxGapDay, g)
		r = append(r, math.Log(obs[i].Value/obs[i-1].Value))
		dt = append(dt, float64(g)/365)
	}
	if len(r) < 2 {
		return f
	}
	T := Sum(dt)
	m := Sum(r) / T
	var s2 float64
	for i := range r {
		e := r[i] - m*dt[i]
		s2 += e * e / dt[i]
	}
	s2 /= float64(len(r))
	f.Sigma = math.Sqrt(s2)
	f.LogDrift, f.ItoTerm, f.Mu = m, s2/2, m+s2/2
	f.MuSE = f.Sigma / math.Sqrt(T)
	f.Years = T
	f.Last = obs[len(obs)-1].Value
	h := 30.0 / 365
	f.Median30 = f.Last * math.Exp(m*h)
	f.Mean30 = f.Last * math.Exp(f.Mu*h)
	f.Low30 = f.Last * math.Exp(m*h-1.6449*f.Sigma*math.Sqrt(h))
	f.High30 = f.Last * math.Exp(m*h+1.6449*f.Sigma*math.Sqrt(h))
	f.Distinct = math.Abs(f.Mu) > 2*f.MuSE
	f.Mu, f.LogDrift, f.ItoTerm, f.Sigma, f.MuSE, f.Years = Round(f.Mu, 4), Round(f.LogDrift, 4), Round(f.ItoTerm, 6), Round(f.Sigma, 4), Round(f.MuSE, 4), Round(f.Years, 3)
	f.Median30, f.Mean30, f.Low30, f.High30 = Round(f.Median30, 2), Round(f.Mean30, 2), Round(f.Low30, 2), Round(f.High30, 2)
	return f
}

// OUFit is the Ornstein–Uhlenbeck process dX = θ(μ − X) dt + σ dW, fitted through its exact discretisation, the
// AR(1) X_t+1 = μ + (X_t − μ)e^(−θ) + ε. HalfLife is how many days a busy or slow spell takes to fade by half.
type OUFit struct {
	Theta    float64 `json:"theta"`
	Mu       float64 `json:"mu"`
	Sigma    float64 `json:"sigma"`
	HalfLife float64 `json:"halfLife"`
	Phi      float64 `json:"phi"`      // the day-to-day carry-over e^(−θ)
	Reverts  bool    `json:"reverts"`  // 0 < φ < 1
	ResidSD  float64 `json:"residSd"`  //
	Last     float64 `json:"last"`     //
	Expected float64 `json:"expected"` // E[X] in 7 days from the last value
}

func FitOU(x []float64) OUFit {
	var rows [][]float64
	var y []float64
	for t := 1; t < len(x); t++ {
		rows = append(rows, []float64{1, x[t-1]})
		y = append(y, x[t])
	}
	f := OUFit{}
	if len(y) < 5 {
		return f
	}
	beta, resid, _, ok := OLS(rows, y)
	if !ok {
		return f
	}
	a, b := beta[0], beta[1]
	f.Phi = Round(b, 4)
	f.ResidSD = Std(resid)
	f.Last = x[len(x)-1]
	if b > 0 && b < 1 {
		f.Reverts = true
		f.Theta = -math.Log(b)
		f.Mu = a / (1 - b)
		f.Sigma = f.ResidSD * math.Sqrt(2*f.Theta/(1-b*b))
		f.HalfLife = math.Ln2 / f.Theta
		f.Expected = f.Mu + (f.Last-f.Mu)*math.Pow(b, 7)
	} else {
		f.Mu = Mean(x)
		f.Expected = f.Mu
		if b <= 0 {
			f.HalfLife = 0 // no memory: each day stands alone
		}
	}
	f.Theta, f.Mu, f.Sigma, f.HalfLife, f.ResidSD, f.Last, f.Expected = Round(f.Theta, 4), Round(f.Mu, 2), Round(f.Sigma, 2), Round(f.HalfLife, 2), Round(f.ResidSD, 2), Round(f.Last, 2), Round(f.Expected, 2)
	return f
}

// OUPathsSum simulates paths of the OU process by Euler–Maruyama (dt = one day), floored at 0 as sales are never
// negative, with a weekday multiplier, and returns the h-day sums.
func OUPathsSum(f OUFit, start float64, h, paths int, weekday func(int) float64, seed uint64) []float64 {
	rng := Rng(seed)
	out := make([]float64, paths)
	for p := range paths {
		x, sum := start, 0.0
		for t := range h {
			x += f.Theta*(f.Mu-x) + f.Sigma*rng.NormFloat64()
			v := math.Max(0, x) * weekday(t)
			sum += v
		}
		out[p] = sum
	}
	return out
}
