package patterns

import "fmt"

var monthLabels = []string{"January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"}

// yearlyFactors: each calendar month's sales against a straight-line trend through the days, so a business that
// grew over the year does not read its latest months as its season (sales against the plain average did that).
// A month seen on few days leans back towards 1. ok is false while a month has under 20 days of history.
func yearlyFactors(s *series, upto int, base func(int) float64) (out []float64, ok bool) {
	y := make([]float64, upto)
	for i := range y {
		y[i] = s.y[i]
		if base != nil {
			if b := base(s.start + i); b > 1e-6 {
				y[i] /= b
			}
		}
	}
	// Least squares line through (i, y[i]).
	n := float64(upto)
	mx, my := (n-1)/2, mean(y)
	var num, den float64
	for i, v := range y {
		num += (float64(i) - mx) * (v - my)
		den += (float64(i) - mx) * (float64(i) - mx)
	}
	slope := 0.0
	if den > 0 {
		slope = num / den
	}
	trend := func(i int) float64 {
		t := my + slope*(float64(i)-mx)
		if t < 0.05*my {
			return my // a line that falls to nothing says more of the fit than of the business
		}
		return t
	}
	var sum, ref, cnt [12]float64
	for i, v := range y {
		m := monthOf(s.start + i)
		sum[m] += v
		ref[m] += trend(i)
		cnt[m]++
	}
	out = make([]float64, 12)
	ok = my > 0
	for m := range out {
		out[m] = 1
		if cnt[m] < 20 {
			ok = false
			continue
		}
		if ref[m] > 0 {
			raw := clamp(sum[m]/ref[m], 0.2, 5)
			out[m] = 1 + (raw-1)*min(1, cnt[m]/60)
		}
	}
	// Scaled so the months average 1 over a year of days.
	avg := 0.0
	for m, f := range out {
		avg += f * float64(daysIn[m]) / 365
	}
	if avg > 0 {
		for m := range out {
			out[m] /= avg
		}
	}
	return out, ok
}

var daysIn = []int{31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31}

// yearly: the months of the year (festival and wedding seasons), learnt from 13 months and checked on the two after.
func yearly(s *series, base func(int) float64) Pattern {
	p := Pattern{ID: "yearly", Kind: "yearly", Title: "Months of the year", Labels: monthLabels, Uses: []string{"forecast", "demand"}, slot: monthOf}
	n := len(s.y)
	const test = 60
	train := n - test
	f, ok := []float64(nil), false
	if train >= 380 {
		f, ok = yearlyFactors(s, train, base)
	}
	if !ok {
		p.Status = Learning
		p.Problem = fmt.Sprintf("Needs %d more days of sales (13 months to learn it, 2 more to check it).", max(1, 440-n))
		if all, full := yearlyFactors(s, n, base); full {
			p.Factors, p.Support = all, n
		}
		return p
	}
	p.Factors = f
	judge(&p, s.check(train, n, base, p.Factor), 10)
	if all, full := yearlyFactors(s, n, base); full {
		p.Factors = all
	}
	p.Support = n
	best, slow := 0, 0
	for m, v := range p.Factors {
		if v > p.Factors[best] {
			best = m
		}
		if v < p.Factors[slow] {
			slow = m
		}
	}
	p.Detail = fmt.Sprintf("%s sells most (%.1f× an ordinary month's day, growth taken out), %s least (%.1f×).", monthLabels[best], p.Factors[best], monthLabels[slow], p.Factors[slow])
	return p
}
