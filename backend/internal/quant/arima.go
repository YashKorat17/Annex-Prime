package quant

import (
	"fmt"
	"math"
)

// ---------- Tests used across the models ----------

// GammaP is the regularized lower incomplete gamma P(a, x) (series below a+1, Lentz's continued fraction above).
func GammaP(a, x float64) float64 {
	if x <= 0 {
		return 0
	}
	lg, _ := math.Lgamma(a)
	if x < a+1 {
		sum, term := 1/a, 1/a
		for n := 1; n < 500; n++ {
			term *= x / (a + float64(n))
			sum += term
			if math.Abs(term) < math.Abs(sum)*1e-14 {
				break
			}
		}
		return sum * math.Exp(-x+a*math.Log(x)-lg)
	}
	b := x + 1 - a
	c, d := 1/1e-300, 1/b
	h := d
	for i := 1; i < 500; i++ {
		an := -float64(i) * (float64(i) - a)
		b += 2
		d = an*d + b
		if math.Abs(d) < 1e-300 {
			d = 1e-300
		}
		c = b + an/c
		if math.Abs(c) < 1e-300 {
			c = 1e-300
		}
		d = 1 / d
		del := d * c
		h *= del
		if math.Abs(del-1) < 1e-14 {
			break
		}
	}
	return 1 - math.Exp(-x+a*math.Log(x)-lg)*h
}

// ChiSqSF is the chance a chi-square with k degrees of freedom exceeds x.
func ChiSqSF(x float64, k int) float64 {
	if k <= 0 {
		return 1
	}
	return Clamp(1-GammaP(float64(k)/2, x/2), 0, 1)
}

// LjungBox tests residuals for autocorrelation up to lag h; fitted is the number of model parameters.
func LjungBox(e []float64, h, fitted int) (q, p float64) {
	n := float64(len(e))
	m := Mean(e)
	var den float64
	for _, v := range e {
		den += (v - m) * (v - m)
	}
	if den == 0 {
		return 0, 1
	}
	for k := 1; k <= h && k < len(e); k++ {
		var num float64
		for t := k; t < len(e); t++ {
			num += (e[t] - m) * (e[t-k] - m)
		}
		r := num / den
		q += r * r / (n - float64(k))
	}
	q *= n * (n + 2)
	return q, ChiSqSF(q, max(1, h-fitted))
}

// ADF is the augmented Dickey–Fuller t statistic for a unit root in y, with lags of the difference and, when
// constant is true, an intercept. Below −2.86 (with a constant) the unit root is rejected at 5%.
func ADF(y []float64, lags int, constant bool) (float64, bool) {
	n := len(y)
	if n < lags+10 {
		return 0, false
	}
	dy := make([]float64, n-1)
	for i := 1; i < n; i++ {
		dy[i-1] = y[i] - y[i-1]
	}
	var x [][]float64
	var target []float64
	for t := lags; t < len(dy); t++ {
		row := []float64{y[t]}
		if constant {
			row = append(row, 1)
		}
		for i := 1; i <= lags; i++ {
			row = append(row, dy[t-i])
		}
		x = append(x, row)
		target = append(target, dy[t])
	}
	beta, resid, inv, ok := OLS(x, target)
	if !ok {
		return 0, false
	}
	var ss float64
	for _, e := range resid {
		ss += e * e
	}
	s2 := ss / float64(len(resid)-len(beta))
	se := math.Sqrt(s2 * inv[0][0])
	if se == 0 {
		return 0, false
	}
	return beta[0] / se, true
}

// ---------- ARIMA and seasonal ARIMA ----------

// ArimaFit is the SARIMA(p,d,q)(P,0,Q)s chosen by AIC, fitted by conditional sum of squares.
type ArimaFit struct {
	Order    string    `json:"order"`
	P, D, Q  int       `json:"-"`
	SP, SQ   int       `json:"-"`
	S        int       `json:"s"`
	Coef     []float64 `json:"coef"` // φ…, θ…, Φ, Θ
	Sigma    float64   `json:"sigma"`
	AIC      float64   `json:"aic"`
	ADF      float64   `json:"adf"`    // the Dickey–Fuller statistic that chose d
	LjungP   float64   `json:"ljungP"` // residual autocorrelation test (above 0.05: the model left none)
	Forecast []float64 `json:"forecast"`
	Sum      float64   `json:"sum"`
	SumLow   float64   `json:"sumLow"` // 80% interval
	SumHigh  float64   `json:"sumHigh"`
	Tried    int       `json:"tried"`
	mu       float64
}

type arimaSpec struct{ p, q, sp, sq, s int }

// polys expands the multiplicative polynomials into lag coefficients: ar[i] is the weight of w_t−i, ma[j] of e_t−j.
func (sp arimaSpec) polys(c []float64) (ar, ma []float64) {
	phi, theta := c[:sp.p], c[sp.p:sp.p+sp.q]
	var sPhi, sTheta float64
	if sp.sp > 0 {
		sPhi = c[sp.p+sp.q]
	}
	if sp.sq > 0 {
		sTheta = c[sp.p+sp.q+sp.sp]
	}
	ar = make([]float64, sp.p+sp.s*sp.sp+1)
	for i, v := range phi {
		ar[i+1] += v
	}
	if sp.sp > 0 {
		ar[sp.s] += sPhi
		for i, v := range phi {
			ar[sp.s+i+1] -= v * sPhi
		}
	}
	ma = make([]float64, sp.q+sp.s*sp.sq+1)
	for i, v := range theta {
		ma[i+1] += v
	}
	if sp.sq > 0 {
		ma[sp.s] += sTheta
		for i, v := range theta {
			ma[sp.s+i+1] += v * sTheta
		}
	}
	return ar, ma
}

// admissible keeps AR parts stationary and MA parts invertible (the triangle for order 2, |x| < 1 for order 1).
func admissible(c []float64, sp arimaSpec) bool {
	tri := func(a1, a2 float64) bool { return math.Abs(a2) < 0.99 && a1+a2 < 0.99 && a2-a1 < 0.99 }
	phi, theta := c[:sp.p], c[sp.p:sp.p+sp.q]
	switch sp.p {
	case 1:
		if math.Abs(phi[0]) >= 0.99 {
			return false
		}
	case 2:
		if !tri(phi[0], phi[1]) {
			return false
		}
	}
	switch sp.q {
	case 1:
		if math.Abs(theta[0]) >= 0.99 {
			return false
		}
	case 2:
		if !tri(-theta[0], -theta[1]) {
			return false
		}
	}
	for _, v := range c[sp.p+sp.q:] {
		if math.Abs(v) >= 0.99 {
			return false
		}
	}
	return true
}

func (sp arimaSpec) residuals(w, c []float64, start int) []float64 {
	ar, ma := sp.polys(c)
	e := make([]float64, len(w))
	for t := start; t < len(w); t++ {
		v := w[t]
		for i := 1; i < len(ar); i++ {
			v -= ar[i] * w[t-i]
		}
		for j := 1; j < len(ma) && t-j >= 0; j++ {
			v -= ma[j] * e[t-j]
		}
		e[t] = v
	}
	return e[start:]
}

// Arima picks d by the Dickey–Fuller test, then (p,q) ≤ 2 and seasonal (P,Q) ≤ 1 at period s by AIC, and
// forecasts h days with an 80% interval for their sum.
func Arima(y []float64, s, h int) (ArimaFit, error) {
	if len(y) < 3*s+10 {
		return ArimaFit{}, fmt.Errorf("needs %d days", 3*s+10)
	}
	adf, _ := ADF(y, min(7, int(math.Cbrt(float64(len(y))))), true)
	d := 0
	if adf > -2.86 {
		d = 1
	}
	return arimaWith(y, s, h, d, adf, nil)
}

func arimaWith(y []float64, s, h, d int, adf float64, only *arimaSpec) (ArimaFit, error) {
	w := y
	if d == 1 {
		w = make([]float64, len(y)-1)
		for i := 1; i < len(y); i++ {
			w[i-1] = y[i] - y[i-1]
		}
	}
	mu := 0.0
	if d == 0 {
		mu = Mean(w)
		c := make([]float64, len(w))
		for i, v := range w {
			c[i] = v - mu
		}
		w = c
	}
	start := 2 + s // the same first residual for every candidate, so their AICs compare
	if s == 0 {
		start = 2
	}
	best := ArimaFit{AIC: math.Inf(1)}
	var bestSpec arimaSpec
	var bestCoef []float64
	specs := []arimaSpec{}
	if only != nil {
		specs = append(specs, *only)
	} else {
		for p := 0; p <= 2; p++ {
			for q := 0; q <= 2; q++ {
				for sp := 0; sp <= 1; sp++ {
					for sq := 0; sq <= 1; sq++ {
						if s == 0 && (sp > 0 || sq > 0) {
							continue
						}
						specs = append(specs, arimaSpec{p, q, sp, sq, s})
					}
				}
			}
		}
	}
	tried := 0
	for _, sp := range specs {
		k := sp.p + sp.q + sp.sp + sp.sq
		css := func(c []float64) float64 {
			if !admissible(c, sp) {
				return math.Inf(1)
			}
			var ss float64
			for _, e := range sp.residuals(w, c, start) {
				ss += e * e
			}
			return ss
		}
		coef := make([]float64, k)
		ss := css(coef)
		if k > 0 {
			for i := range coef {
				coef[i] = 0.1
			}
			coef, ss = Minimize(css, coef, 0.2, 300*k)
		}
		if math.IsInf(ss, 1) {
			continue
		}
		tried++
		n := float64(len(w) - start)
		sigma2 := ss / n
		params := k + 1
		if d == 0 {
			params++
		}
		aic := n*math.Log(sigma2) + 2*float64(params)
		if aic < best.AIC {
			best = ArimaFit{AIC: aic, Sigma: math.Sqrt(sigma2)}
			bestSpec, bestCoef = sp, coef
		}
	}
	if math.IsInf(best.AIC, 1) {
		return best, fmt.Errorf("no model fitted")
	}
	sp := bestSpec
	best.P, best.D, best.Q, best.SP, best.SQ, best.S, best.ADF, best.Tried, best.mu = sp.p, d, sp.q, sp.sp, sp.sq, s, Round(adf, 3), tried, mu
	best.Order = fmt.Sprintf("SARIMA(%d,%d,%d)(%d,0,%d)%d", sp.p, d, sp.q, sp.sp, sp.sq, s)
	if sp.sp == 0 && sp.sq == 0 {
		best.Order = fmt.Sprintf("ARIMA(%d,%d,%d)", sp.p, d, sp.q)
	}
	for _, c := range bestCoef {
		best.Coef = append(best.Coef, Round(c, 4))
	}
	resid := sp.residuals(w, bestCoef, start)
	_, best.LjungP = LjungBox(resid, 14, len(bestCoef))
	best.LjungP = Round(best.LjungP, 4)
	// Forecast the (differenced, centred) series with future shocks at 0, then undo the centring or differencing.
	ar, ma := sp.polys(bestCoef)
	full := make([]float64, len(w)+h)
	copy(full, w)
	e := make([]float64, len(w)+h)
	copy(e[start:], resid)
	for t := len(w); t < len(w)+h; t++ {
		v := 0.0
		for i := 1; i < len(ar); i++ {
			v += ar[i] * full[t-i]
		}
		for j := 1; j < len(ma); j++ {
			v += ma[j] * e[t-j]
		}
		full[t] = v
	}
	last := y[len(y)-1]
	for t := len(w); t < len(w)+h; t++ {
		v := full[t] + mu
		if d == 1 {
			last += full[t]
			v = last
		}
		best.Forecast = append(best.Forecast, v)
	}
	// ψ weights of the whole model, differencing included; the sum's variance is σ² Σ (ψ₀+…+ψⱼ)².
	arFull := make([]float64, len(ar))
	copy(arFull, ar)
	if d == 1 { // (1 − Σ a_i Bⁱ)(1 − B) = 1 − Σ b_i Bⁱ with b_i = a_i − a_(i−1), and a_0 = −1
		b := make([]float64, len(ar)+1)
		for i := 1; i <= len(ar); i++ {
			ai := 0.0
			if i < len(ar) {
				ai = ar[i]
			}
			prev := -1.0
			if i-1 > 0 {
				prev = ar[i-1]
			}
			b[i] = ai - prev
		}
		arFull = b
	}
	psi := make([]float64, h)
	psi[0] = 1
	for j := 1; j < h; j++ {
		v := 0.0
		if j < len(ma) {
			v = ma[j]
		}
		for i := 1; i < len(arFull) && i <= j; i++ {
			v += arFull[i] * psi[j-i]
		}
		psi[j] = v
	}
	var varSum, cum float64
	for j := range h {
		cum += psi[j]
		varSum += cum * cum
	}
	best.Sum = Sum(best.Forecast)
	sd := best.Sigma * math.Sqrt(varSum)
	best.SumLow, best.SumHigh = best.Sum-1.2816*sd, best.Sum+1.2816*sd
	for i := range best.Forecast {
		best.Forecast[i] = Round(best.Forecast[i], 2)
	}
	best.Sum, best.SumLow, best.SumHigh, best.Sigma, best.AIC = Round(best.Sum, 2), Round(best.SumLow, 2), Round(best.SumHigh, 2), Round(best.Sigma, 4), Round(best.AIC, 3)
	return best, nil
}

// Refit refits the same order on the first part of a series, for a backtest.
func (f ArimaFit) Refit(y []float64, h int) ([]float64, error) {
	sp := arimaSpec{f.P, f.Q, f.SP, f.SQ, f.S}
	g, err := arimaWith(y, f.S, h, f.D, f.ADF, &sp)
	return g.Forecast, err
}

// SeasonalNaive repeats the last season: the benchmark every forecast must beat.
func SeasonalNaive(y []float64, s, h int) []float64 {
	out := make([]float64, h)
	for i := range h {
		k := len(y) - s + i%s
		if k < 0 || k >= len(y) {
			out[i] = Mean(y)
			continue
		}
		out[i] = y[k]
	}
	return out
}

// Skill is 1 − MAE(forecast)/MAE(naive) on the held-out days: above 0 the model beats repeating the last week.
func Skill(actual, forecast, naive []float64) (skill, mae, maeNaive float64) {
	for i := range actual {
		mae += math.Abs(actual[i] - forecast[i])
		maeNaive += math.Abs(actual[i] - naive[i])
	}
	n := float64(len(actual))
	mae, maeNaive = mae/n, maeNaive/n
	if maeNaive == 0 {
		return 0, mae, maeNaive
	}
	return Round(1-mae/maeNaive, 3), Round(mae, 2), Round(maeNaive, 2)
}
