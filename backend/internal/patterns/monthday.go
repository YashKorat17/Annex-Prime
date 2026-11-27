package patterns

import "fmt"

// The weeks of the month: salary days at the start, the middle, and the month's end.
var monthdayLabels = []string{"1st–5th", "6th–15th", "16th–25th", "26th–end"}

// monthdayWeights is the share of an average month's days in each part.
var monthdayWeights = []float64{5 / 30.44, 10 / 30.44, 10 / 30.44, 5.44 / 30.44}

func monthdaySlot(day int) int {
	switch d := dateOf(day).Day(); {
	case d <= 5:
		return 0
	case d <= 15:
		return 1
	case d <= 25:
		return 2
	}
	return 3
}

// monthdayFactors: each part's average day (weekday rhythm taken out when it is known) against the series' average
// day, scaled so the parts average 1 over a month.
func monthdayFactors(s *series, upto int, base func(int) float64) []float64 {
	var sum, cnt [4]float64
	for i := 0; i < upto; i++ {
		v := s.y[i]
		if base != nil {
			if b := base(s.start + i); b > 1e-6 {
				v /= b
			}
		}
		k := monthdaySlot(s.start + i)
		sum[k] += v
		cnt[k]++
	}
	out := make([]float64, 4)
	avg := 0.0
	for k := range out {
		if cnt[k] > 0 {
			out[k] = sum[k] / cnt[k]
		}
		avg += out[k] * monthdayWeights[k]
	}
	for k := range out {
		if avg <= 0 {
			out[k] = 1
			continue
		}
		out[k] = clamp(out[k]/avg, 0.2, 5)
	}
	return out
}

// monthday: the weeks of the month (salary days, the month's end), checked on the last three months at most.
func monthday(s *series, base func(int) float64) Pattern {
	p := Pattern{ID: "monthday", Kind: "monthday", Title: "Weeks of the month", Labels: monthdayLabels, Uses: []string{"forecast", "demand"}, slot: monthdaySlot}
	n := len(s.y)
	test := min(90, n/4)
	train := n - test
	if train < 90 || test < 28 {
		p.Status = Learning
		p.Problem = fmt.Sprintf("Needs %d more days of sales (four months) before it can be checked.", max(1, 120-n))
		if n >= 60 {
			p.Factors, p.Support = monthdayFactors(s, n, base), n
		}
		return p
	}
	p.Factors = monthdayFactors(s, train, base)
	judge(&p, s.check(train, n, base, p.Factor), 20)
	p.Factors, p.Support = monthdayFactors(s, n, base), n
	best, slow := 0, 0
	for k, f := range p.Factors {
		if f > p.Factors[best] {
			best = k
		}
		if f < p.Factors[slow] {
			slow = k
		}
	}
	p.Detail = fmt.Sprintf("The %s sell most (%+.0f%% on an average day), the %s least (%+.0f%%).", monthdayLabels[best], (p.Factors[best]-1)*100, monthdayLabels[slow], (p.Factors[slow]-1)*100)
	return p
}
