package quant

import (
	"math"
	"time"
)

// ---------- Reverse-mode automatic differentiation on scalars ----------

// tape records every scalar operation of one forward pass; backward walks it in reverse to get exact gradients.
// Each node has at most two parents and their local derivatives. The LSTM and the Transformer below are written
// on it, so their gradients are exact (checked against finite differences in the tests).
type tape struct {
	val, grad []float64
	p1, p2    []int32
	d1, d2    []float64
}

func (t *tape) reset() {
	t.val, t.grad, t.p1, t.p2, t.d1, t.d2 = t.val[:0], t.grad[:0], t.p1[:0], t.p2[:0], t.d1[:0], t.d2[:0]
}

func (t *tape) node(v float64, p1, p2 int32, d1, d2 float64) int {
	t.val = append(t.val, v)
	t.grad = append(t.grad, 0)
	t.p1, t.p2, t.d1, t.d2 = append(t.p1, p1), append(t.p2, p2), append(t.d1, d1), append(t.d2, d2)
	return len(t.val) - 1
}

func (t *tape) leaf(v float64) int { return t.node(v, -1, -1, 0, 0) }
func (t *tape) add(a, b int) int   { return t.node(t.val[a]+t.val[b], int32(a), int32(b), 1, 1) }
func (t *tape) sub(a, b int) int   { return t.node(t.val[a]-t.val[b], int32(a), int32(b), 1, -1) }
func (t *tape) mul(a, b int) int {
	return t.node(t.val[a]*t.val[b], int32(a), int32(b), t.val[b], t.val[a])
}
func (t *tape) scale(a int, c float64) int { return t.node(t.val[a]*c, int32(a), -1, c, 0) }
func (t *tape) shift(a int, c float64) int { return t.node(t.val[a]+c, int32(a), -1, 1, 0) }
func (t *tape) div(a, b int) int {
	vb := t.val[b]
	return t.node(t.val[a]/vb, int32(a), int32(b), 1/vb, -t.val[a]/(vb*vb))
}
func (t *tape) tanh(a int) int {
	v := math.Tanh(t.val[a])
	return t.node(v, int32(a), -1, 1-v*v, 0)
}
func (t *tape) sigm(a int) int {
	v := sigmoid(t.val[a])
	return t.node(v, int32(a), -1, v*(1-v), 0)
}
func (t *tape) exp(a int) int {
	v := math.Exp(t.val[a])
	return t.node(v, int32(a), -1, v, 0)
}

// dot is Σ w_i·x_i plus bias b (b < 0 for none).
func (t *tape) dot(w, x []int, b int) int {
	s := b
	for i := range w {
		m := t.mul(w[i], x[i])
		if s < 0 {
			s = m
		} else {
			s = t.add(s, m)
		}
	}
	return s
}

func (t *tape) backward(out int) {
	t.grad[out] = 1
	for i := out; i >= 0; i-- {
		g := t.grad[i]
		if g == 0 {
			continue
		}
		if p := t.p1[i]; p >= 0 {
			t.grad[p] += t.d1[i] * g
		}
		if p := t.p2[i]; p >= 0 {
			t.grad[p] += t.d2[i] * g
		}
	}
}

// seqModel is a one-step-ahead forecaster over a window of days; forward puts its parameters on the tape as the
// first len(params) nodes and returns the prediction's node.
type seqModel interface {
	params() []float64
	forward(t *tape, window []float64, weekdays []int) int
}

// dayFeatures are what a model sees of one day: the scaled value and its weekday on the unit circle.
func dayFeatures(t *tape, v float64, wd int) []int {
	a := 2 * math.Pi * float64(wd) / 7
	return []int{t.leaf(v), t.leaf(math.Sin(a)), t.leaf(math.Cos(a))}
}

// lstm is one LSTM layer of h units over 3 inputs a day, read out linearly from the last hidden state.
type lstm struct {
	h int
	w []float64
}

func newLSTM(h int, seed uint64) *lstm {
	m := &lstm{h: h}
	n := 4*h*(3+h+1) + h + 1
	m.w = make([]float64, n)
	rng := Rng(seed)
	sc := 1 / math.Sqrt(float64(3+h))
	for i := range m.w {
		m.w[i] = sc * (2*rng.Float64() - 1)
	}
	// Forget-gate biases start at 1, the usual remedy for vanishing memory.
	for u := range h {
		m.w[m.bias(1, u)] = 1
	}
	return m
}

// layout: for gate g (input, forget, output, cell) and unit u: 3 input weights, h recurrent weights, 1 bias.
func (m *lstm) base(g, u int) int { return (g*m.h + u) * (3 + m.h + 1) }
func (m *lstm) bias(g, u int) int { return m.base(g, u) + 3 + m.h }
func (m *lstm) params() []float64 { return m.w }

func (m *lstm) forward(t *tape, window []float64, weekdays []int) int {
	p := make([]int, len(m.w))
	for i, v := range m.w {
		p[i] = t.leaf(v)
	}
	h := make([]int, m.h)
	c := make([]int, m.h)
	zero := t.leaf(0)
	for u := range m.h {
		h[u], c[u] = zero, zero
	}
	for s, v := range window {
		x := dayFeatures(t, v, weekdays[s])
		in := append(x, h...)
		nh, nc := make([]int, m.h), make([]int, m.h)
		for u := range m.h {
			gate := func(g int) int {
				b := m.base(g, u)
				return t.dot(p[b:b+3+m.h], in, p[b+3+m.h])
			}
			i, f, o, g := t.sigm(gate(0)), t.sigm(gate(1)), t.sigm(gate(2)), t.tanh(gate(3))
			nc[u] = t.add(t.mul(f, c[u]), t.mul(i, g))
			nh[u] = t.mul(o, t.tanh(nc[u]))
		}
		h, c = nh, nc
	}
	out := len(m.w) - m.h - 1
	return t.dot(p[out:out+m.h], h, p[len(m.w)-1])
}

// attention is a one-block Transformer encoder read at the last day: inputs embedded to d dimensions with learned
// positions, one head of scaled dot-product self-attention from the last day's query over the window, a residual
// connection, then a tanh feed-forward layer and a linear readout.
type attention struct {
	d, w int
	p    []float64
}

func newAttention(d, window int, seed uint64) *attention {
	m := &attention{d: d, w: window}
	n := d*3 + d + window*d + 3*d*d + d*d + d + d + 1
	m.p = make([]float64, n)
	rng := Rng(seed)
	for i := range m.p {
		m.p[i] = (2*rng.Float64() - 1) / math.Sqrt(float64(d))
	}
	return m
}

func (m *attention) params() []float64 { return m.p }

func (m *attention) forward(t *tape, window []float64, weekdays []int) int {
	d := m.d
	p := make([]int, len(m.p))
	for i, v := range m.p {
		p[i] = t.leaf(v)
	}
	at := 0
	take := func(n int) []int { s := p[at : at+n]; at += n; return s }
	E, be, P := take(3*d), take(d), take(m.w*d)
	Wq, Wk, Wv := take(d*d), take(d*d), take(d*d)
	W1, b1, wo, bo := take(d*d), take(d), take(d), take(1)
	emb := make([][]int, len(window))
	for s, v := range window {
		x := dayFeatures(t, v, weekdays[s])
		e := make([]int, d)
		for k := range d {
			e[k] = t.add(t.dot(E[k*3:k*3+3], x, be[k]), P[s*d+k])
		}
		emb[s] = e
	}
	proj := func(W []int, e []int) []int {
		out := make([]int, d)
		for k := range d {
			out[k] = t.dot(W[k*d:k*d+d], e, -1)
		}
		return out
	}
	last := emb[len(emb)-1]
	q := proj(Wq, last)
	scores := make([]int, len(emb))
	mx := math.Inf(-1)
	for s, e := range emb {
		scores[s] = t.scale(t.dot(q, proj(Wk, e), -1), 1/math.Sqrt(float64(d)))
		mx = math.Max(mx, t.val[scores[s]])
	}
	var sum int = -1
	exps := make([]int, len(emb))
	for s := range emb {
		exps[s] = t.exp(t.shift(scores[s], -mx))
		if sum < 0 {
			sum = exps[s]
		} else {
			sum = t.add(sum, exps[s])
		}
	}
	ctx := make([]int, d)
	for s, e := range emb {
		a := t.div(exps[s], sum)
		v := proj(Wv, e)
		for k := range d {
			term := t.mul(a, v[k])
			if s == 0 {
				ctx[k] = term
			} else {
				ctx[k] = t.add(ctx[k], term)
			}
		}
	}
	z := make([]int, d)
	for k := range d {
		z[k] = t.add(last[k], ctx[k])
	}
	hid := make([]int, d)
	for k := range d {
		hid[k] = t.tanh(t.dot(W1[k*d:k*d+d], z, b1[k]))
	}
	return t.dot(wo, hid, bo[0])
}

// NeuralFit is a sequence model's result: trained on all but the last Holdout days, scored on them against the
// seasonal naive forecast, then run forward from the latest days.
type NeuralFit struct {
	Model     string    `json:"model"`
	Params    int       `json:"params"`
	Window    int       `json:"window"`
	Epochs    int       `json:"epochs"`
	TrainLoss float64   `json:"trainLoss"`
	ValLoss   float64   `json:"valLoss"`
	Holdout   int       `json:"holdout"`
	Skill     float64   `json:"skill"` // 1 − MAE/MAE(seasonal naive) on the held-out days
	MAE       float64   `json:"mae"`
	MAENaive  float64   `json:"maeNaive"`
	Forecast  []float64 `json:"forecast"`
	Sum       float64   `json:"sum"`
	Stopped   string    `json:"stopped"` // why training ended: converged, patience or time
}

// TrainSeq trains model on y (one value a day, wd0 the first day's weekday) with Adam, mini-batches and early
// stopping on the last 15% of windows, inside the time budget. The series is standardised, and the network learns
// the correction to the same weekday a week before: with nothing learned it is the seasonal naive forecast, so any
// skill it shows is its own.
func TrainSeq(name string, y []float64, wd0, window, holdout, h int, seed uint64, budget time.Duration) NeuralFit {
	deadline := time.Now().Add(budget)
	train := y[:len(y)-holdout]
	centre, scale := Mean(train), math.Max(Std(train), 1e-9)
	z := make([]float64, len(y))
	wds := make([]int, len(y))
	for i, v := range y {
		z[i] = (v - centre) / scale
		wds[i] = (wd0 + i) % 7
	}
	floor := -centre / scale // a day's sales never go below 0
	var m seqModel
	switch name {
	case "LSTM":
		m = newLSTM(8, seed)
	default:
		m = newAttention(8, window, seed)
	}
	w := m.params()
	nTrain := len(train) - window
	var idx []int
	for i := range nTrain {
		idx = append(idx, i)
	}
	cut := int(float64(len(idx)) * 0.85)
	fitIdx, valIdx := idx[:cut], idx[cut:]
	t := &tape{}
	loss := func(i int, grad []float64) float64 {
		t.reset()
		out := m.forward(t, z[i:i+window], wds[i:i+window])
		target := t.leaf(z[i+window] - z[i+window-7])
		diff := t.sub(out, target)
		l := t.mul(diff, diff)
		if grad != nil {
			t.backward(l)
			for k := range grad {
				grad[k] += t.grad[k]
			}
		}
		return t.val[l]
	}
	mAdam, vAdam := make([]float64, len(w)), make([]float64, len(w))
	grad := make([]float64, len(w))
	best := make([]float64, len(w))
	copy(best, w)
	bestVal, patience := math.Inf(1), 0
	rng := Rng(seed + 3)
	fit := NeuralFit{Model: name, Params: len(w), Window: window, Holdout: holdout, Stopped: "converged"}
	const lr, b1, b2, batch = 0.01, 0.9, 0.999, 16
	step := 0
	for epoch := 0; epoch < 150; epoch++ {
		rng.Shuffle(len(fitIdx), func(a, b int) { fitIdx[a], fitIdx[b] = fitIdx[b], fitIdx[a] })
		var tl float64
		for s := 0; s < len(fitIdx); s += batch {
			end := min(len(fitIdx), s+batch)
			for k := range grad {
				grad[k] = 0
			}
			for _, i := range fitIdx[s:end] {
				tl += loss(i, grad)
			}
			step++
			bs := float64(end - s)
			for k := range w {
				g := grad[k] / bs
				g = Clamp(g, -5, 5)
				mAdam[k] = b1*mAdam[k] + (1-b1)*g
				vAdam[k] = b2*vAdam[k] + (1-b2)*g*g
				mh := mAdam[k] / (1 - math.Pow(b1, float64(step)))
				vh := vAdam[k] / (1 - math.Pow(b2, float64(step)))
				w[k] -= lr * mh / (math.Sqrt(vh) + 1e-8)
			}
		}
		var vl float64
		for _, i := range valIdx {
			vl += loss(i, nil)
		}
		vl /= float64(max(1, len(valIdx)))
		fit.Epochs = epoch + 1
		fit.TrainLoss = Round(tl/float64(max(1, len(fitIdx))), 5)
		if vl < bestVal-1e-6 {
			bestVal, patience = vl, 0
			copy(best, w)
		} else if patience++; patience >= 15 {
			fit.Stopped = "patience"
			break
		}
		if time.Now().After(deadline) {
			fit.Stopped = "time"
			break
		}
	}
	copy(w, best)
	fit.ValLoss = Round(bestVal, 5)
	// Forecast recursively: each prediction joins the window for the next.
	run := func(hist []float64, hwd []int, n int) []float64 {
		buf := append([]float64{}, hist[len(hist)-window:]...)
		bwd := append([]int{}, hwd[len(hwd)-window:]...)
		out := make([]float64, n)
		for k := range n {
			t.reset()
			v := math.Max(floor, buf[len(buf)-7]+t.val[m.forward(t, buf[len(buf)-window:], bwd[len(bwd)-window:])])
			out[k] = v*scale + centre
			buf = append(buf, v)
			bwd = append(bwd, (bwd[len(bwd)-1]+1)%7)
		}
		return out
	}
	back := run(z[:len(train)], wds[:len(train)], holdout)
	fit.Skill, fit.MAE, fit.MAENaive = Skill(y[len(train):], back, SeasonalNaive(train, 7, holdout))
	fit.Forecast = run(z, wds, h)
	for i := range fit.Forecast {
		fit.Forecast[i] = Round(fit.Forecast[i], 2)
	}
	fit.Sum = Round(Sum(fit.Forecast), 2)
	return fit
}
