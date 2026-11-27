package patterns

import (
	"fmt"
	"math"
	"strings"
)

// festival is a day jewellery buyers come for, and the days around it that move with it.
type festival struct {
	id, name string
	from, to int      // the days it moves, from its day (negative: before)
	dates    []string // its day each year
	days     []int
}

// calendar: the festivals' days by the Hindu calendar, which move every year. Add the next year's days here; a day
// off by one still falls in the window around it, and a festival whose days are wrong fails its check and is not
// used.
var calendar = []*festival{
	{id: "diwali", name: "Dhanteras and Diwali", from: -3, to: 1, dates: []string{"2021-11-04", "2022-10-24", "2023-11-12", "2024-10-31", "2025-10-20", "2026-11-08", "2027-10-29"}},
	{id: "akshaya-tritiya", name: "Akshaya Tritiya", from: -2, to: 1, dates: []string{"2021-05-14", "2022-05-03", "2023-04-22", "2024-05-10", "2025-04-30", "2026-04-19", "2027-05-09"}},
	{id: "navratri", name: "Navratri and Dussehra", from: 0, to: 9, dates: []string{"2021-10-07", "2022-09-26", "2023-10-15", "2024-10-03", "2025-09-22", "2026-10-11", "2027-09-30"}},
	{id: "karva-chauth", name: "Karva Chauth", from: -3, to: 0, dates: []string{"2021-10-24", "2022-10-13", "2023-11-01", "2024-10-20", "2025-10-10", "2026-10-29", "2027-10-18"}},
	{id: "raksha-bandhan", name: "Raksha Bandhan", from: -3, to: 0, dates: []string{"2021-08-22", "2022-08-11", "2023-08-30", "2024-08-19", "2025-08-09", "2026-08-28", "2027-08-17"}},
	{id: "gudi-padwa", name: "Gudi Padwa and Ugadi", from: -1, to: 0, dates: []string{"2021-04-13", "2022-04-02", "2023-03-22", "2024-04-09", "2025-03-30", "2026-03-19", "2027-04-07"}},
}

func init() {
	for _, f := range calendar {
		for _, s := range f.dates {
			if d, ok := dayNumber(s); ok {
				f.days = append(f.days, d)
			}
		}
	}
}

// offset is how far day is from the festival's nearest day inside its window, and whether it is in one.
func (f *festival) offset(day int) (int, bool) {
	for _, d := range f.days {
		if o := day - d; o >= f.from && o <= f.to {
			return o, true
		}
	}
	return 0, false
}

// festivalOn says whether a day is one of any festival's days.
func festivalOn(day int) bool {
	for _, f := range calendar {
		if _, ok := f.offset(day); ok {
			return true
		}
	}
	return false
}

func offsetLabel(o int) string {
	switch {
	case o == 0:
		return "The day"
	case o == -1:
		return "Day before"
	case o == 1:
		return "Day after"
	case o < 0:
		return fmt.Sprintf("%d days before", -o)
	}
	return fmt.Sprintf("Day %d", o+1)
}

// festivals: each festival seen in the sales, its factor for each of its days against the level of the four weeks
// before it (weekday rhythm taken out when it is known), learnt from the earlier years and checked on the latest.
func festivals(s *series, base func(int) float64) []Pattern {
	out := []Pattern{}
	end := s.start + len(s.y) // today: the first day after the series
	for _, f := range calendar {
		var seen []int // the festival's day, as an index of the series
		var years []string
		next := ""
		for k, d := range f.days {
			if d+f.to >= end {
				if next == "" {
					next = f.dates[k]
				}
				continue
			}
			i := d - s.start
			if i+f.from < levelDays || s.level(i+f.from) <= 0 {
				continue
			}
			seen = append(seen, i)
			years = append(years, f.dates[k][:4])
		}
		if len(seen) == 0 {
			continue
		}
		fest := f
		width := f.to - f.from + 1
		labels := make([]string, width)
		for o := f.from; o <= f.to; o++ {
			labels[o-f.from] = offsetLabel(o)
		}
		p := Pattern{
			ID: "festival:" + f.id, Kind: "festival", Title: f.name, Labels: labels, Uses: []string{"forecast", "demand"}, Next: next,
			slot: func(day int) int {
				if o, ok := fest.offset(day); ok {
					return o - fest.from
				}
				return -1
			},
		}
		ratio := func(i, o int) float64 {
			l := s.level(i+f.from) * s.rel(base, i+o)
			if l <= 0 {
				return 1
			}
			return s.y[i+o] / l
		}
		factors := func(list []int) []float64 {
			fs := make([]float64, width)
			for o := f.from; o <= f.to; o++ {
				r := 0.0
				for _, i := range list {
					r += ratio(i, o)
				}
				fs[o-f.from] = clamp(r/float64(len(list)), 0.2, 10)
			}
			return fs
		}
		if len(seen) < 2 {
			p.Factors, p.Support = factors(seen), 1
			p.Status = Learning
			p.Problem = fmt.Sprintf("Seen once in your sales (%s): it is checked after the next one.", years[0])
		} else {
			p.Factors = factors(seen[:len(seen)-1])
			last := seen[len(seen)-1]
			var e0, e1 float64
			l := s.level(last + f.from)
			for o := f.from; o <= f.to; o++ {
				b := l * s.rel(base, last+o)
				e0 += math.Abs(s.y[last+o] - b)
				e1 += math.Abs(s.y[last+o] - b*p.Factors[o-f.from])
			}
			c := Check{From: DayString(s.start + last + f.from), To: DayString(s.start + last + f.to), Days: width, BaseError: e0 / float64(width), WithError: e1 / float64(width)}
			if c.BaseError > 1e-9 {
				c.Gain = 1 - c.WithError/c.BaseError
			}
			judge(&p, c, 1)
			p.Factors, p.Support = factors(seen), len(seen)
		}
		peak := 0
		for k, v := range p.Factors {
			if v > p.Factors[peak] {
				peak = k
			}
		}
		p.Detail = fmt.Sprintf("Sales were %.1f× an ordinary day at the most (%s), seen %d time%s: %s.", p.Factors[peak], strings.ToLower(labels[peak]), len(seen), map[bool]string{true: "", false: "s"}[len(seen) == 1], strings.Join(years, ", "))
		out = append(out, p)
	}
	return out
}
