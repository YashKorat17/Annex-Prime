package patterns

import (
	"math"
	"testing"
)

// noise is a repeatable ±10% wobble.
func noise(seed *uint32) float64 {
	*seed = *seed*1664525 + 1013904223
	return 0.9 + 0.2*float64(*seed>>8)/float64(1<<24)
}

func find(list []Pattern, id string) *Pattern {
	for i := range list {
		if list[i].ID == id {
			return &list[i]
		}
	}
	return nil
}

func TestWeekdayFoundAndChecked(t *testing.T) {
	start, _ := dayNumber("2025-01-01")
	seed := uint32(7)
	y := make([]float64, 300)
	for i := range y {
		f := 1.0
		switch weekdayOf(start + i) {
		case 5:
			f = 1.6
		case 1:
			f = 0.5
		}
		y[i] = 100 * f * noise(&seed)
	}
	p := find(Find(y, start), "weekday")
	if p == nil || p.Status != Active {
		t.Fatalf("weekday should be active, got %+v", p)
	}
	if math.Abs(p.Factors[5]-1.6/1.0157) > 0.15 { // Saturday against the seven days' average
		t.Fatalf("Saturday factor %.2f, want about 1.6", p.Factors[5])
	}
	if p.Used() {
		t.Fatal("the weekday rhythm is the models' own: it must not go into the multiplier")
	}
}

func TestNoiseIsNotAPattern(t *testing.T) {
	start, _ := dayNumber("2024-01-01")
	seed := uint32(99)
	y := make([]float64, 500)
	for i := range y {
		y[i] = 100 * noise(&seed)
	}
	for _, p := range Find(y, start) {
		if p.Kind == "festival" {
			continue
		}
		if p.Status == Active {
			t.Fatalf("%s found in plain noise: %+v", p.ID, p.Check)
		}
	}
}

func TestFestivalLearntCheckedAndUsed(t *testing.T) {
	start, _ := dayNumber("2023-01-01")
	end, _ := dayNumber("2025-12-31")
	seed := uint32(3)
	y := make([]float64, end-start)
	diwali := calendar[0]
	for i := range y {
		y[i] = 100 * noise(&seed)
		if o, ok := diwali.offset(start + i); ok && o >= -2 {
			y[i] *= 4
		}
	}
	list := Find(y, start)
	p := find(list, "festival:diwali")
	if p == nil || p.Status != Active || p.Support != 3 {
		t.Fatalf("Diwali should be active from 3 years, got %+v", p)
	}
	mult := Multiplier(list)
	if mult == nil {
		t.Fatal("an active festival must give a multiplier")
	}
	day, _ := dayNumber("2026-11-08")
	ordinary, _ := dayNumber("2026-12-15")
	if mult(day) < 2.5 || math.Abs(mult(ordinary)-1) > 0.25 {
		t.Fatalf("multiplier on Diwali %.2f (want about 4), on an ordinary day %.2f (want about 1)", mult(day), mult(ordinary))
	}
	if a := Ahead(mult, day-10, 30, 56); a <= 1 {
		t.Fatalf("the 30 days over Diwali should be busier than the weeks before, got %.2f", a)
	}
}

func TestShortHistoryIsLearning(t *testing.T) {
	start, _ := dayNumber("2026-10-01")
	y := make([]float64, 40)
	for i := range y {
		y[i] = 50
	}
	for _, p := range Find(y, start) {
		if p.Status != Learning {
			t.Fatalf("%s from 40 days should be learning, got %s", p.ID, p.Status)
		}
	}
}
