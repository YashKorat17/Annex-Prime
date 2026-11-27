// Package patterns finds the repeating shapes in a business's daily sales (the weekday rhythm, the weeks of the
// month, the months of the year, the festivals) and checks each one before anything uses it: a pattern is learnt
// from the older days and tried on newer days it never saw, against the same prediction without it. Only a pattern
// that made those predictions better is "active"; the AI forecast (internal/app/ai.go) and the product demand then
// use it, and the rest are kept with the reason (no clear effect, made predictions worse, too little history yet).
//
// Every detector has its own file: weekday.go, monthday.go, yearly.go, festival.go (and its calendar). Days are day
// numbers: days since 1970-01-01, as internal/app's dayNumber gives them.
package patterns

import (
	"math"
	"slices"
	"time"
)

// Status is what the check said of a pattern.
type Status string

const (
	Active   Status = "active"   // made the held-back days' predictions better: used
	Weak     Status = "weak"     // no clear effect on the held-back days: not used
	Failed   Status = "error"    // made the held-back days' predictions worse, or could not be measured: not used
	Learning Status = "learning" // too little history to check yet: not used
)

// The share of the error a pattern must remove to be used, and the share it may add before it counts as an error.
const (
	gainToUse   = 0.03
	lossToBlame = -0.03
	levelDays   = 28 // the trailing level every check predicts from
)

// Check is how a pattern did on days it did not learn from.
type Check struct {
	From      string  `json:"from" bson:"from"`
	To        string  `json:"to" bson:"to"`
	Days      int     `json:"days" bson:"days"`      // check days the pattern changed
	BaseError float64 `json:"baseError" bson:"base"` // mean absolute error a day without the pattern
	WithError float64 `json:"withError" bson:"with"` // and with it
	Gain      float64 `json:"gain" bson:"gain"`      // 1 − with/base: the share of the error it removed (negative: added)
}

// Pattern is one repeating shape: a factor for each of its slots (1 an ordinary day), how much history is behind it,
// and what its check said.
type Pattern struct {
	ID       string    `json:"id" bson:"id"`
	Kind     string    `json:"kind" bson:"kind"` // weekday | monthday | yearly | festival
	Title    string    `json:"title" bson:"title"`
	Detail   string    `json:"detail" bson:"detail"`
	Labels   []string  `json:"labels" bson:"labels"`
	Factors  []float64 `json:"factors" bson:"factors"`
	Support  int       `json:"support" bson:"support"`   // days behind it (festival: times seen)
	Strength float64   `json:"strength" bson:"strength"` // the largest |factor − 1|
	Status   Status    `json:"status" bson:"status"`
	Problem  string    `json:"problem,omitempty" bson:"problem,omitempty"` // why it is not used
	Check    *Check    `json:"check,omitempty" bson:"check,omitempty"`
	Uses     []string  `json:"uses" bson:"uses"`                         // where an active one goes in: forecast, demand
	Capped   int       `json:"capped,omitempty" bson:"capped,omitempty"` // unusual days held to a cap while measuring
	Next     string    `json:"next,omitempty" bson:"next,omitempty"`     // a festival's next day, from its calendar

	slot func(day int) int // the slot of a day, -1 when the pattern does not touch it
}

// Used says whether the forecast and demand take the pattern in.
func (p Pattern) Used() bool { return p.Status == Active && len(p.Uses) > 0 }

// Factor is the pattern's factor on a day: 1 when it does not touch the day.
func (p Pattern) Factor(day int) float64 {
	if p.slot == nil {
		return 1
	}
	k := p.slot(day)
	if k < 0 || k >= len(p.Factors) {
		return 1
	}
	return p.Factors[k]
}

// ---------- Days ----------

func dateOf(day int) time.Time { return time.Unix(int64(day)*86400, 0).UTC() }
func DayString(day int) string { return dateOf(day).Format("2006-01-02") }
func weekdayOf(day int) int    { return ((day+3)%7 + 7) % 7 } // Monday 0
func monthOf(day int) int      { return int(dateOf(day).Month()) - 1 }
func dayNumber(s string) (int, bool) {
	t, err := time.Parse("2006-01-02", s)
	if err != nil {
		return 0, false
	}
	return int(t.Unix() / 86400), true
}

// ---------- The series ----------

// series is a daily series from day start, with prefix sums for the trailing level.
type series struct {
	y      []float64
	start  int
	prefix []float64
}

func newSeries(y []float64, start int) *series {
	s := &series{y: y, start: start, prefix: make([]float64, len(y)+1)}
	for i, v := range y {
		s.prefix[i+1] = s.prefix[i] + v
	}
	return s
}

// level is the mean of the levelDays days before index i (0 when there are not that many).
func (s *series) level(i int) float64 {
	if i < levelDays || i > len(s.y) {
		return 0
	}
	return (s.prefix[i] - s.prefix[i-levelDays]) / levelDays
}

// rel is f on day index i against its mean over the level's days: the level already carries those days' factors.
func (s *series) rel(f func(day int) float64, i int) float64 {
	if f == nil || i < levelDays {
		return 1
	}
	m := 0.0
	for j := i - levelDays; j < i; j++ {
		m += f(s.start + j)
	}
	m /= levelDays
	if m <= 1e-9 {
		return 1
	}
	return f(s.start+i) / m
}

// check predicts each day index in [from, to) from the trailing level times base, then times the pattern's f as well,
// over the days the pattern changes; the gain is the share of the error the pattern removed.
func (s *series) check(from, to int, base, f func(day int) float64) Check {
	from = max(from, levelDays)
	to = min(to, len(s.y))
	var e0, e1 float64
	n := 0
	for i := from; i < to; i++ {
		l := s.level(i)
		if l <= 0 {
			continue
		}
		r := s.rel(f, i)
		if math.Abs(r-1) < 0.02 {
			continue
		}
		p0 := l * s.rel(base, i)
		p1 := p0 * r
		e0 += math.Abs(s.y[i] - p0)
		e1 += math.Abs(s.y[i] - p1)
		n++
	}
	c := Check{From: DayString(s.start + from), To: DayString(s.start + max(from, to-1)), Days: n}
	if n == 0 {
		return c
	}
	c.BaseError, c.WithError = e0/float64(n), e1/float64(n)
	if c.BaseError > 1e-9 {
		c.Gain = 1 - c.WithError/c.BaseError
	}
	return c
}

// judge sets a pattern's status from its check.
func judge(p *Pattern, c Check, minDays int) {
	p.Check = &c
	switch {
	case !finite(p.Factors) || math.IsNaN(c.Gain) || math.IsInf(c.Gain, 0):
		p.Status, p.Problem = Failed, "Its factors could not be measured from these days (a division by nothing)."
	case c.Days < minDays:
		p.Status, p.Problem = Learning, "Too few days to check it on yet."
	case c.Gain >= gainToUse:
		p.Status, p.Problem = Active, ""
	case c.Gain <= lossToBlame:
		p.Status, p.Problem = Failed, "On the days it was checked on it made predictions worse, so it is not used."
	default:
		p.Status, p.Problem = Weak, "No clear effect on the days it was checked on, so it is not used."
	}
}

// strength is the largest |factor − 1|.
func strength(fs []float64) float64 {
	s := 0.0
	for _, f := range fs {
		s = math.Max(s, math.Abs(f-1))
	}
	return s
}

func finite(xs []float64) bool {
	for _, x := range xs {
		if math.IsNaN(x) || math.IsInf(x, 0) {
			return false
		}
	}
	return len(xs) > 0
}

func clamp(v, lo, hi float64) float64 { return math.Max(lo, math.Min(hi, v)) }

func mean(xs []float64) float64 {
	if len(xs) == 0 {
		return 0
	}
	s := 0.0
	for _, x := range xs {
		s += x
	}
	return s / float64(len(xs))
}

// capped holds unusual days (above eight times the usual sale day, festivals excepted) to that cap, so one wedding
// order does not make its weekday or month look busy: the copy to measure on, and how many days were held.
func capped(y []float64, start int, keep func(day int) bool) ([]float64, int) {
	pos := make([]float64, 0, len(y))
	for _, v := range y {
		if v > 0 {
			pos = append(pos, v)
		}
	}
	if len(pos) < 20 {
		return y, 0
	}
	slices.Sort(pos)
	ceiling := 8 * pos[len(pos)/2]
	out := slices.Clone(y)
	n := 0
	for i, v := range out {
		if v > ceiling && !keep(start+i) {
			out[i] = ceiling
			n++
		}
	}
	return out, n
}

// ---------- Finding them ----------

// Find reads every pattern from the daily series y (its first day is day start; y ends yesterday), checks each one,
// and gives them in order: weekday, weeks of the month, months of the year, then the festivals.
func Find(y []float64, start int) []Pattern {
	out := []Pattern{}
	if len(y) == 0 {
		return out
	}
	inFestival := func(day int) bool { return festivalOn(day) }
	clean, held := capped(y, start, inFestival)
	s := newSeries(clean, start)
	wk := weekday(s)
	wk.Capped = held
	out = append(out, wk)
	var base func(int) float64
	if wk.Status == Active {
		base = wk.Factor
	}
	md := monthday(s, base)
	md.Capped = held
	out = append(out, md)
	yr := yearly(s, base)
	yr.Capped = held
	out = append(out, yr)
	// Festivals are measured on the series as it is: their days are the unusual ones.
	out = append(out, festivals(newSeries(y, start), base)...)
	for i := range out {
		out[i].Strength = strength(out[i].Factors)
	}
	return out
}

// Multiplier is the combined factor of the active patterns the forecast takes in, on a day: the months of the year ×
// the weeks of the month × the festivals. With the months of the year active, a festival only moves sales inside
// its month (its factors over the month average 1), so the month's total stays the one the yearly factor gives.
func Multiplier(list []Pattern) func(day int) float64 {
	var yr *Pattern
	var md *Pattern
	var fest []Pattern
	for i := range list {
		p := list[i]
		if !p.Used() || !slices.Contains(p.Uses, "forecast") {
			continue
		}
		switch p.Kind {
		case "yearly":
			yr = &list[i]
		case "monthday":
			md = &list[i]
		case "festival":
			fest = append(fest, p)
		}
	}
	if yr == nil && md == nil && len(fest) == 0 {
		return nil
	}
	festOn := func(day int) float64 {
		f := 1.0
		for _, p := range fest {
			f *= p.Factor(day)
		}
		return f
	}
	norm := map[[2]int]float64{}
	monthNorm := func(day int) float64 {
		t := dateOf(day)
		key := [2]int{t.Year(), int(t.Month())}
		if v, ok := norm[key]; ok {
			return v
		}
		first := int(time.Date(t.Year(), t.Month(), 1, 0, 0, 0, 0, time.UTC).Unix() / 86400)
		last := int(time.Date(t.Year(), t.Month()+1, 1, 0, 0, 0, 0, time.UTC).Unix()/86400) - 1
		s := 0.0
		for d := first; d <= last; d++ {
			s += festOn(d)
		}
		v := s / float64(last-first+1)
		norm[key] = v
		return v
	}
	return func(day int) float64 {
		f := 1.0
		if yr != nil {
			f *= yr.Factor(day)
		}
		if md != nil {
			f *= md.Factor(day)
		}
		if len(fest) > 0 {
			e := festOn(day)
			if yr != nil {
				e /= math.Max(1e-6, monthNorm(day))
			}
			f *= e
		}
		return clamp(f, 0.05, 20)
	}
}

// Ahead is how much busier the n days from day are than the m days before it, by the multiplier: what a rate
// measured on the recent days (product demand) should be scaled by for the days ahead. 1 with no multiplier.
func Ahead(mult func(int) float64, day, n, m int) float64 {
	if mult == nil || n <= 0 || m <= 0 {
		return 1
	}
	next, past := 0.0, 0.0
	for d := day; d < day+n; d++ {
		next += mult(d)
	}
	for d := day - m; d < day; d++ {
		past += mult(d)
	}
	if past <= 1e-9 {
		return 1
	}
	return clamp((next/float64(n))/(past/float64(m)), 0.2, 5)
}
