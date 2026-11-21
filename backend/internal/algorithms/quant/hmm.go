package quant

import (
	"math"
	"slices"
)

// ---------- Hidden Markov model: Baum–Welch and Viterbi ----------

// HMMFit is a Gaussian hidden Markov model of a daily series: K regimes (states), each with its own mean and
// spread, switching by a Markov chain. Baum–Welch (expectation–maximisation over the scaled forward–backward
// pass) fits it; Viterbi gives the most likely regime of every day. K is 2 or 3, picked by BIC.
type HMMFit struct {
	K        int         `json:"k"`
	Means    []float64   `json:"means"` // in the series' own units, states sorted from the lowest mean
	SDs      []float64   `json:"sds"`
	Trans    [][]float64 `json:"trans"`    // Trans[i][j]: the chance of moving from state i to j the next day
	Duration []float64   `json:"duration"` // the expected days a regime lasts, 1/(1 − a_ii)
	Share    []float64   `json:"share"`    // the share of days spent in each state (Viterbi)
	Now      int         `json:"now"`      // today's state (Viterbi)
	NowP     []float64   `json:"nowP"`     // the filtered chance of each state today
	Next     []float64   `json:"next"`     // the chance of each state tomorrow
	RunDays  int         `json:"runDays"`  // how many days the current regime has lasted
	LogLik   float64     `json:"logLik"`
	BIC      float64     `json:"bic"`
	Iter     int         `json:"iter"`
	Path     []int       `json:"path"` // the Viterbi path, the last 60 days
}

func gauss(x, m, v float64) float64 { return math.Exp(-(x-m)*(x-m)/(2*v)) / math.Sqrt(2*math.Pi*v) }

type hmm struct {
	k     int
	pi    []float64
	a     [][]float64
	mu    []float64
	v     []float64
	ll    float64
	iters int
}

// baumWelch fits a K-state Gaussian HMM from quantile starting means.
func baumWelch(x []float64, k int) hmm {
	n := len(x)
	m := hmm{k: k, pi: make([]float64, k), a: Zeros(k, k), mu: make([]float64, k), v: make([]float64, k)}
	vx := math.Max(Var(x), 1e-6)
	floor := vx * 1e-3
	for i := range k {
		m.pi[i] = 1 / float64(k)
		m.mu[i] = Quantile(x, (float64(i)+0.5)/float64(k))
		m.v[i] = vx / float64(k)
		for j := range k {
			m.a[i][j] = 0.1 / float64(k-1)
			if i == j {
				m.a[i][j] = 0.9
			}
		}
	}
	alpha, beta, b := Zeros(n, k), Zeros(n, k), Zeros(n, k)
	c := make([]float64, n)
	prev := math.Inf(-1)
	for it := 0; it < 300; it++ {
		m.iters = it + 1
		for t := range n {
			for i := range k {
				b[t][i] = math.Max(gauss(x[t], m.mu[i], m.v[i]), 1e-300)
			}
		}
		// Forward, scaled so each step sums to 1.
		for t := range n {
			c[t] = 0
			for j := range k {
				var s float64
				if t == 0 {
					s = m.pi[j]
				} else {
					for i := range k {
						s += alpha[t-1][i] * m.a[i][j]
					}
				}
				alpha[t][j] = s * b[t][j]
				c[t] += alpha[t][j]
			}
			for j := range k {
				alpha[t][j] /= c[t]
			}
		}
		for j := range k {
			beta[n-1][j] = 1
		}
		for t := n - 2; t >= 0; t-- {
			for i := range k {
				var s float64
				for j := range k {
					s += m.a[i][j] * b[t+1][j] * beta[t+1][j]
				}
				beta[t][i] = s / c[t+1]
			}
		}
		ll := 0.0
		for t := range n {
			ll += math.Log(c[t])
		}
		m.ll = ll
		if ll-prev < 1e-7*math.Abs(ll) {
			break
		}
		prev = ll
		// Re-estimate.
		gammaSum := make([]float64, k)
		xiSum := Zeros(k, k)
		muNum, vNum := make([]float64, k), make([]float64, k)
		for t := range n {
			for i := range k {
				g := alpha[t][i] * beta[t][i]
				if t == 0 {
					m.pi[i] = g
				}
				gammaSum[i] += g
				muNum[i] += g * x[t]
				if t < n-1 {
					for j := range k {
						xiSum[i][j] += alpha[t][i] * m.a[i][j] * b[t+1][j] * beta[t+1][j] / c[t+1]
					}
				}
			}
		}
		for i := range k {
			m.mu[i] = muNum[i] / math.Max(gammaSum[i], 1e-12)
		}
		for t := range n {
			for i := range k {
				g := alpha[t][i] * beta[t][i]
				vNum[i] += g * (x[t] - m.mu[i]) * (x[t] - m.mu[i])
			}
		}
		for i := range k {
			m.v[i] = math.Max(vNum[i]/math.Max(gammaSum[i], 1e-12), floor)
			var row float64
			for j := range k {
				row += xiSum[i][j]
			}
			for j := range k {
				if row > 0 {
					m.a[i][j] = math.Max(xiSum[i][j]/row, 1e-6)
				}
			}
			var s float64
			for j := range k {
				s += m.a[i][j]
			}
			for j := range k {
				m.a[i][j] /= s
			}
		}
	}
	return m
}

// viterbi is the most likely state path, in logs.
func (m hmm) viterbi(x []float64) []int {
	n, k := len(x), m.k
	d := Zeros(n, k)
	from := make([][]int, n)
	for t := range n {
		from[t] = make([]int, k)
		for j := range k {
			e := math.Log(math.Max(gauss(x[t], m.mu[j], m.v[j]), 1e-300))
			if t == 0 {
				d[t][j] = math.Log(m.pi[j]+1e-300) + e
				continue
			}
			best, arg := math.Inf(-1), 0
			for i := range k {
				if s := d[t-1][i] + math.Log(m.a[i][j]); s > best {
					best, arg = s, i
				}
			}
			d[t][j], from[t][j] = best+e, arg
		}
	}
	path := make([]int, n)
	for j := range k {
		if d[n-1][j] > d[n-1][path[n-1]] {
			path[n-1] = j
		}
	}
	for t := n - 1; t > 0; t-- {
		path[t-1] = from[t][path[t]]
	}
	return path
}

// filtered is the chance of each state on the last day given every day so far.
func (m hmm) filtered(x []float64) []float64 {
	p := slices.Clone(m.pi)
	for t, xt := range x {
		next := make([]float64, m.k)
		var s float64
		for j := range m.k {
			var pr float64
			if t == 0 {
				pr = p[j]
			} else {
				for i := range m.k {
					pr += p[i] * m.a[i][j]
				}
			}
			next[j] = pr * math.Max(gauss(xt, m.mu[j], m.v[j]), 1e-300)
			s += next[j]
		}
		for j := range next {
			next[j] /= s
		}
		p = next
	}
	return p
}

// HMM fits 2 and 3 regimes and keeps the lower BIC; back maps a fitted mean to the series' own units (for a
// series modelled in logs).
func HMM(x []float64, back func(float64) float64) HMMFit {
	var best hmm
	bestBIC := math.Inf(1)
	for k := 2; k <= 3; k++ {
		if len(x) < 30*k {
			continue
		}
		m := baumWelch(x, k)
		params := float64(k*k - 1 + 2*k) // transitions (k(k−1)), initial (k−1), means and variances (2k)
		bic := -2*m.ll + params*math.Log(float64(len(x)))
		if bic < bestBIC {
			best, bestBIC = m, bic
		}
	}
	if best.k == 0 {
		return HMMFit{}
	}
	m := best
	order := make([]int, m.k)
	for i := range order {
		order[i] = i
	}
	slices.SortFunc(order, func(a, b int) int {
		switch {
		case m.mu[a] < m.mu[b]:
			return -1
		case m.mu[a] > m.mu[b]:
			return 1
		}
		return 0
	})
	rank := make([]int, m.k)
	for r, o := range order {
		rank[o] = r
	}
	fit := HMMFit{K: m.k, LogLik: Round(m.ll, 3), BIC: Round(bestBIC, 3), Iter: m.iters, Trans: Zeros(m.k, m.k)}
	for _, o := range order {
		fit.Means = append(fit.Means, Round(back(m.mu[o]), 2))
		fit.SDs = append(fit.SDs, Round(math.Sqrt(m.v[o]), 4))
		fit.Duration = append(fit.Duration, Round(1/math.Max(1e-9, 1-m.a[o][o]), 2))
	}
	for i, oi := range order {
		for j, oj := range order {
			fit.Trans[i][j] = Round(m.a[oi][oj], 4)
		}
	}
	path := m.viterbi(x)
	share := make([]float64, m.k)
	for i := range path {
		path[i] = rank[path[i]]
		share[path[i]]++
	}
	for i := range share {
		share[i] = Round(share[i]/float64(len(path)), 3)
	}
	fit.Share = share
	fit.Now = path[len(path)-1]
	for t := len(path) - 1; t >= 0 && path[t] == fit.Now; t-- {
		fit.RunDays++
	}
	f := m.filtered(x)
	fit.NowP = make([]float64, m.k)
	fit.Next = make([]float64, m.k)
	for i, oi := range order {
		fit.NowP[i] = Round(f[oi], 4)
		var s float64
		for _, oj := range order {
			s += f[oj] * m.a[oj][oi]
		}
		fit.Next[i] = Round(s, 4)
	}
	fit.Path = path[max(0, len(path)-60):]
	return fit
}
