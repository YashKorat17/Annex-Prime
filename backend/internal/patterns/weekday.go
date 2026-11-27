package patterns

import "fmt"

var weekdayLabels = []string{"Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"}

// weekdayFactors is each weekday's average day against the average of the seven, over the whole weeks of y.
func weekdayFactors(y []float64, start int) []float64 {
	skip := len(y) % 7
	var sum [7]float64
	var cnt [7]float64
	for i := skip; i < len(y); i++ {
		w := weekdayOf(start + i)
		sum[w] += y[i]
		cnt[w]++
	}
	out := make([]float64, 7)
	avg := 0.0
	for w := range out {
		if cnt[w] > 0 {
			out[w] = sum[w] / cnt[w]
		}
		avg += out[w] / 7
	}
	for w := range out {
		if avg <= 0 {
			out[w] = 1
			continue
		}
		out[w] = clamp(out[w]/avg, 0.05, 5)
	}
	return out
}

// weekday: the days of the week. The forecast models follow the weekday rhythm themselves, so an active one is
// shown and steadies the other checks, and goes into nothing else.
func weekday(s *series) Pattern {
	p := Pattern{ID: "weekday", Kind: "weekday", Title: "Days of the week", Labels: weekdayLabels, Uses: []string{}, slot: weekdayOf}
	n := len(s.y)
	test := min(56, n/4)
	train := n - test
	if train < 56 || test < 21 {
		p.Status = Learning
		p.Problem = fmt.Sprintf("Needs %d more days of sales before it can be checked.", max(1, 77-n))
		if n >= 14 {
			p.Factors, p.Support = weekdayFactors(s.y, s.start), n
		}
		return p
	}
	p.Factors = weekdayFactors(s.y[:train], s.start)
	judge(&p, s.check(train, n, nil, p.Factor), 14)
	p.Factors, p.Support = weekdayFactors(s.y, s.start), n
	best, slow := 0, 0
	for w, f := range p.Factors {
		if f > p.Factors[best] {
			best = w
		}
		if f < p.Factors[slow] {
			slow = w
		}
	}
	p.Detail = fmt.Sprintf("%s sells most (%+.0f%% on an average day), %s least (%+.0f%%). The forecast models follow this rhythm themselves.", weekdayLabels[best], (p.Factors[best]-1)*100, weekdayLabels[slow], (p.Factors[slow]-1)*100)
	return p
}
