package quant

import (
	"math"
	"slices"
)

// ---------- Gradient-boosted decision trees ----------

// The booster is the algorithm XGBoost, LightGBM and CatBoost share: trees fitted one after another to the
// gradient of the log loss, each leaf set by a Newton step (Σg / (Σh + λ)), with shrinkage. It is written here, not
// linked, as the books are small enough for exact split search.

type treeNode struct {
	feat        int
	thr         float64
	left, right int // child indexes; -1 on a leaf
	value       float64
}

type GBDT struct {
	base   float64
	rate   float64
	trees  [][]treeNode
	Gain   []float64 // each feature's total split gain
	Rounds int
}

func (m *GBDT) raw(x []float64) float64 {
	f := m.base
	for _, t := range m.trees {
		i := 0
		for t[i].left >= 0 {
			if x[t[i].feat] <= t[i].thr {
				i = t[i].left
			} else {
				i = t[i].right
			}
		}
		f += m.rate * t[i].value
	}
	return f
}

// Prob is the predicted chance of the positive class.
func (m *GBDT) Prob(x []float64) float64 { return sigmoid(m.raw(x)) }

// FitGBDT fits rounds trees of the given depth to labels y (0/1).
func FitGBDT(x [][]float64, y []float64, rounds, depth int, rate float64) *GBDT {
	n, d := len(x), len(x[0])
	p := Clamp(Mean(y), 1e-3, 1-1e-3)
	m := &GBDT{base: math.Log(p / (1 - p)), rate: rate, Gain: make([]float64, d), Rounds: rounds}
	f := make([]float64, n)
	for i := range f {
		f[i] = m.base
	}
	g, h := make([]float64, n), make([]float64, n)
	const lambda, minChild = 1.0, 1.0 // XGBoost's defaults: L2 on leaves, the least hessian in a child
	// Each feature's rows sorted once.
	sorted := make([][]int, d)
	for j := range d {
		idx := make([]int, n)
		for i := range idx {
			idx[i] = i
		}
		slices.SortFunc(idx, func(a, b int) int {
			switch {
			case x[a][j] < x[b][j]:
				return -1
			case x[a][j] > x[b][j]:
				return 1
			}
			return 0
		})
		sorted[j] = idx
	}
	node := make([]int, n) // which open node each row sits in
	for range rounds {
		for i := range n {
			pi := sigmoid(f[i])
			g[i], h[i] = pi-y[i], math.Max(pi*(1-pi), 1e-6)
			node[i] = 0
		}
		tree := []treeNode{{left: -1, right: -1}}
		open := []int{0}
		size := 1 << (depth + 1) // the most nodes a tree of this depth can have
		G, H := make([]float64, size), make([]float64, size)
		gl, hl, last := make([]float64, size), make([]float64, size), make([]float64, size)
		seen, isOpen := make([]bool, size), make([]bool, size)
		type best struct {
			gain, thr float64
			feat      int
		}
		bests := make([]best, size)
		for level := 0; level < depth && len(open) > 0; level++ {
			clear(G)
			clear(H)
			clear(isOpen)
			for i := range n {
				G[node[i]] += g[i]
				H[node[i]] += h[i]
			}
			for _, nd := range open {
				isOpen[nd] = true
				bests[nd] = best{feat: -1}
			}
			for j := range d {
				clear(gl)
				clear(hl)
				clear(seen)
				for _, i := range sorted[j] {
					nd := node[i]
					if !isOpen[nd] {
						continue
					}
					v := x[i][j]
					if seen[nd] && v != last[nd] && hl[nd] >= minChild && H[nd]-hl[nd] >= minChild {
						gr, hr := G[nd]-gl[nd], H[nd]-hl[nd]
						gain := gl[nd]*gl[nd]/(hl[nd]+lambda) + gr*gr/(hr+lambda) - G[nd]*G[nd]/(H[nd]+lambda)
						if b := &bests[nd]; gain > b.gain {
							b.gain, b.feat, b.thr = gain, j, (last[nd]+v)/2
						}
					}
					gl[nd] += g[i]
					hl[nd] += h[i]
					last[nd], seen[nd] = v, true
				}
			}
			var next []int
			for _, nd := range open {
				b := bests[nd]
				if b.feat < 0 || b.gain <= 1e-9 {
					continue
				}
				m.Gain[b.feat] += b.gain
				l, r := len(tree), len(tree)+1
				tree = append(tree, treeNode{left: -1, right: -1}, treeNode{left: -1, right: -1})
				tree[nd].feat, tree[nd].thr, tree[nd].left, tree[nd].right = b.feat, b.thr, l, r
				next = append(next, l, r)
			}
			for i := range n {
				t := tree[node[i]]
				if t.left >= 0 {
					if x[i][t.feat] <= t.thr {
						node[i] = t.left
					} else {
						node[i] = t.right
					}
				}
			}
			open = next
		}
		clear(G)
		clear(H)
		for i := range n {
			G[node[i]] += g[i]
			H[node[i]] += h[i]
		}
		for k := range tree {
			if tree[k].left < 0 {
				tree[k].value = -G[k] / (H[k] + lambda)
			}
		}
		m.trees = append(m.trees, tree)
		for i := range n {
			f[i] += rate * tree[node[i]].value
		}
	}
	return m
}

// AUC is the chance a random positive scores above a random negative (ties count half).
func AUC(score, y []float64) float64 {
	idx := make([]int, len(score))
	for i := range idx {
		idx[i] = i
	}
	slices.SortFunc(idx, func(a, b int) int {
		switch {
		case score[a] < score[b]:
			return -1
		case score[a] > score[b]:
			return 1
		}
		return 0
	})
	var pos, neg, rankSum float64
	for i := 0; i < len(idx); {
		j := i
		for j < len(idx) && score[idx[j]] == score[idx[i]] {
			j++
		}
		avg := float64(i+j+1) / 2
		for k := i; k < j; k++ {
			if y[idx[k]] > 0.5 {
				rankSum += avg
				pos++
			} else {
				neg++
			}
		}
		i = j
	}
	if pos == 0 || neg == 0 {
		return 0.5
	}
	return (rankSum - pos*(pos+1)/2) / (pos * neg)
}

// ---------- Reinforcement learning: a stock policy learned by Q-learning ----------

// StockPolicy is a weekly reorder policy for one product learned by Q-learning in a simulator built from its own
// weekly sales: the state is the stock on hand (in units of a usual sale), the action how many units to order (they
// arrive before the next week), the reward minus holding, lost-sale and ordering costs. DQN is this same Q-learning
// update with a neural network in place of the table, and PPO a policy-gradient method for large state spaces; with
// one small stock dimension the exact table is the better tool, so that is what runs.
type StockPolicy struct {
	Unit      float64 `json:"unit"`      // grams per unit: the median week's sales
	OrderUpTo float64 `json:"orderUpTo"` // grams: the stock the learned policy refills to from empty
	ReorderAt float64 `json:"reorderAt"` // grams: the highest stock at which it still orders
	Cost      float64 `json:"cost"`      // its average weekly cost in the simulator (cost units)
	BaseCost  float64 `json:"baseCost"`  // the newsvendor base-stock policy's, for comparison
	BaseLevel float64 `json:"baseLevel"` // grams: the base-stock level (the demand quantile at the critical ratio)
	FillRate  float64 `json:"fillRate"`  // the share of demand the learned policy serves
	Episodes  int     `json:"episodes"`
	Better    bool    `json:"better"` // the learned policy costs less than base stock
	Actions   []int   `json:"actions"`
}

// LearnStock learns the policy from weekly demand (grams). Costs are in units of the holding cost a unit-week:
// a lost sale costs lost, an order costs fixed.
func LearnStock(weekly []float64, lost, fixed float64, seed uint64) StockPolicy {
	var sold []float64
	for _, w := range weekly {
		if w > 0 {
			sold = append(sold, w)
		}
	}
	unit := Quantile(sold, 0.5)
	if unit <= 0 {
		return StockPolicy{}
	}
	demand := make([]int, len(weekly))
	maxD := 0
	for i, w := range weekly {
		demand[i] = int(math.Round(w / unit))
		maxD = max(maxD, demand[i])
	}
	S := max(4, 2*maxD+2) // stock states 0..S
	A := S                // order 0..A units
	q := Zeros(S+1, A+1)
	rng := Rng(seed)
	step := func(s, a int, dm int) (int, float64) {
		stock := min(S, s+a)
		cost := 0.0
		if a > 0 {
			cost += fixed
		}
		sold := min(stock, dm)
		cost += lost * float64(dm-sold)
		left := stock - sold
		cost += float64(left)
		return left, -cost
	}
	const episodes, horizon = 4000, 52
	gamma := 0.95
	for ep := range episodes {
		eps := math.Max(0.05, 1-float64(ep)/float64(episodes/2))
		alpha := math.Max(0.02, 0.5/(1+float64(ep)/200))
		s := rng.IntN(S + 1)
		for range horizon {
			a := 0
			if rng.Float64() < eps {
				a = rng.IntN(A + 1)
			} else {
				for b := range A + 1 {
					if q[s][b] > q[s][a] {
						a = b
					}
				}
			}
			s2, r := step(s, a, demand[rng.IntN(len(demand))])
			best := q[s2][0]
			for b := 1; b <= A; b++ {
				best = math.Max(best, q[s2][b])
			}
			q[s][a] += alpha * (r + gamma*best - q[s][a])
			s = s2
		}
	}
	policy := make([]int, S+1)
	for s := range S + 1 {
		for b := range A + 1 {
			if q[s][b] > q[s][policy[s]] {
				policy[s] = b
			}
		}
	}
	// The base-stock benchmark: order up to the critical-ratio quantile of weekly demand.
	cr := lost / (lost + 1)
	base := int(math.Ceil(Quantile(func() []float64 {
		f := make([]float64, len(demand))
		for i, v := range demand {
			f[i] = float64(v)
		}
		return f
	}(), cr)))
	evaluate := func(act func(int) int) (cost, fill float64) {
		r := Rng(seed + 1)
		s := 0
		var served, wanted float64
		const weeks = 20000
		for range weeks {
			a := act(s)
			dm := demand[r.IntN(len(demand))]
			stock := min(S, s+a)
			served += float64(min(stock, dm))
			wanted += float64(dm)
			var c float64
			s, c = step(s, a, dm)
			cost -= c
		}
		if wanted > 0 {
			fill = served / wanted
		}
		return cost / weeks, fill
	}
	p := StockPolicy{Unit: Round(unit, 2), Episodes: episodes, Actions: policy}
	p.Cost, p.FillRate = evaluate(func(s int) int { return policy[s] })
	p.BaseCost, _ = evaluate(func(s int) int { return max(0, base-s) })
	p.OrderUpTo = Round(float64(min(S, policy[0]))*unit, 2)
	for s := S; s >= 0; s-- {
		if policy[s] > 0 {
			p.ReorderAt = Round(float64(s)*unit, 2)
			break
		}
	}
	p.BaseLevel = Round(float64(base)*unit, 2)
	p.Better = p.Cost <= p.BaseCost*1.001
	p.Cost, p.BaseCost, p.FillRate = Round(p.Cost, 3), Round(p.BaseCost, 3), Round(p.FillRate, 3)
	return p
}
