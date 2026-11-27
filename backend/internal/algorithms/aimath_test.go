package algorithms

import (
	"math"
	"testing"
)

func TestForecastEnsembleWAPEAccuracyAndShortSeriesSigma(t *testing.T) {
	// 1) Alternating errors around a flat series should NOT report 100% accuracy even when the 28-day sum matches.
	n := 98
	y := make([]float64, n)
	for i := range y {
		if i >= n-28 {
			// Holdout oscillates wildly while keeping the 28-day mean at 1000.
			if i%2 == 0 {
				y[i] = 1500
			} else {
				y[i] = 500
			}
		} else {
			y[i] = 1000
		}
	}
	ens := ForecastEnsemble(y, 0, 0, 14, func(int) float64 { return 1 })
	if ens.Accuracy == nil {
		t.Fatalf("expected non-nil Accuracy for %d-day series", n)
	}
	if *ens.Accuracy > 0.75 {
		t.Fatalf("expected daily WAPE accuracy <= 0.75 on oscillating holdout, got %v", *ens.Accuracy)
	}

	// 2) Short noisy series (21 <= n < 84) should produce positive Sigma across models.
	short := make([]float64, 30)
	for i := range short {
		short[i] = 1000 + float64((i%7)*50) + float64(((i*13)%17)-8)*10
	}
	shortEns := ForecastEnsemble(short, 0, 0, 7, func(int) float64 { return 1 })
	if math.IsNaN(shortEns.Sigma) || shortEns.Sigma <= 0 {
		t.Fatalf("expected positive Sigma for 30-day series, got %v", shortEns.Sigma)
	}
}

func TestBGNBDExpectedFiniteAtBoundary(t *testing.T) {
	// Near-boundary a ~ 1.0005 and high r should remain finite and non-negative.
	m := BGNBD{r: 50, alpha: 0.01, a: 1.0005, b: 0.01}
	v := m.Expected(10, 40, 52, 52)
	if math.IsNaN(v) || math.IsInf(v, 0) || v < 0 {
		t.Fatalf("expected finite non-negative Expected, got %v", v)
	}
}
