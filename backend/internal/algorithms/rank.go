package algorithms

import (
	"cmp"
	"math"
	"slices"
	"time"
)

// Ranking reels for one viewer: what the feed shows first. Every part is plain arithmetic over counts the app keeps,
// so the same counts always rank the same way:
//
//	trend     Heat: views, watch time and shares lately, each counting half as much every RankHalfLife (the decayed
//	          sum kept with one $inc, the trick the AnnexOne Shop ranked by)
//	quality   Bayes: the share of views watched to the end, pulled toward a prior until a reel has many views, so one
//	          view watched whole does not beat forty mostly watched
//	interest  the viewer's own taste ("love zone"): heat it gave each hashtag and business it watched, read at today's
//	          weight, through log1p so one obsession does not drown the rest
//	relation  following, followed back, customer or supplier
//	place     the same state as the viewer, more for the same city
//	fresh     age, halving every FreshHalfLife
//	explore   Thompson sampling: a draw from Beta(watched whole + 1, not whole + 1), so new reels get a fair try
//
// Seen reels sink; then Diversify keeps one business from filling the screen.

// RankHalfLife: a view counts half as much toward a reel's trend after three days.
const RankHalfLife = 72 * time.Hour

// FreshHalfLife: a reel's freshness halves every two days.
const FreshHalfLife = 48 * time.Hour

// RankEpoch is where heat starts; see Heat.
var RankEpoch = time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC)

// Heat is what something of weight w done at t adds to a decayed score. Every score decays at the same rate, so
// instead of decaying each one, later events weigh more: Σ w·2^((t−epoch)/halfLife) sorts exactly as the decayed sums
// do, and one $inc keeps it current. HeatNow turns a sum back into today's decayed value.
// ponytail: float64 holds up to 2^1023, which this reaches about 8 years after RankEpoch; before then rebase every
// stored heat by 2^-k and move RankEpoch k half-lives on.
func Heat(w float64, t time.Time) float64 {
	return w * math.Exp2(float64(t.Sub(RankEpoch))/float64(RankHalfLife))
}

// HeatNow is a heat sum as it stands at now: the decayed total of what went into it.
func HeatNow(sum float64, now time.Time) float64 {
	if sum <= 0 {
		return 0
	}
	return sum / math.Exp2(float64(now.Sub(RankEpoch))/float64(RankHalfLife))
}

// What each thing a viewer does with a reel weighs, before time does.
const (
	WeightView   = 1.0 // opened it
	WeightWhole  = 2.0 // watched it to the end
	WeightShare  = 4.0 // sent it to another business
	WeightFollow = 6.0 // followed the business from it
)

// WatchWeight is how much a watch counts: a view, plus up to WeightWhole by the share of the reel watched (a loop
// counts once). A reel without a known length counts as a view.
func WatchWeight(seconds, length float64) float64 {
	if length <= 0 || seconds <= 0 {
		return WeightView
	}
	return WeightView + WeightWhole*clampFloat(seconds/length, 0, 1)
}

// The share watched whole every reel starts from, and how many views that prior counts as.
const (
	priorWhole = 0.35
	priorViews = 8.0
)

// Bayes is a reel's share of views watched to the end, pulled toward priorWhole until it has many views.
func Bayes(whole, views float64) float64 {
	return (whole + priorWhole*priorViews) / (views + priorViews)
}

// ReelSignals is what the app knows of one reel and the viewer.
type ReelSignals struct {
	ID        string
	Owner     string
	At        time.Time
	Hot       float64  // the reel's heat sum (Heat)
	Views     float64  // views by other businesses' people
	Whole     float64  // of them, watched to the end
	Tags      []string // its hashtags
	Mine      bool     // the viewer's own business posted it
	Follows   bool     // the viewer follows the business
	FollowsMe bool     // the business follows the viewer
	Network   bool     // a customer or supplier on AnnexOne
	State     bool     // the business is in the viewer's state
	City      bool     // and its city
	Seen      bool     // the viewer's people watched it already
}

// Taste is the viewer's love zone: heat sums by hashtag and by business, from what its people watched.
type Taste struct {
	Tags   map[string]float64
	Owners map[string]float64
}

// How much each part of the score counts. Scores are logs of odds, roughly: a part worth 1 doubles-and-a-half a reel's
// chance against an equal one.
const (
	wTrend   = 0.9
	wQuality = 2.2
	wTag     = 0.8
	wOwner   = 0.6
	wFollow  = 1.6
	wMutual  = 0.4
	wNetwork = 1.0
	wState   = 0.7
	wCity    = 0.5
	wMine    = -0.6 // one's own reels show, but below others'
	wSeen    = -3.0
	wExplore = 0.9
)

// Score is one reel's rank for the viewer at now; higher shows first. rnd is a uniform draw source for exploration.
func Score(r ReelSignals, taste Taste, now time.Time, rnd func() float64) float64 {
	s := wTrend * math.Log1p(HeatNow(r.Hot, now))
	s += wQuality * (Bayes(r.Whole, r.Views) - priorWhole)
	tag := 0.0
	for _, t := range r.Tags {
		tag += HeatNow(taste.Tags[t], now)
	}
	s += wTag * math.Log1p(tag)
	s += wOwner * math.Log1p(HeatNow(taste.Owners[r.Owner], now))
	if r.Follows {
		s += wFollow
		if r.FollowsMe {
			s += wMutual
		}
	}
	if r.Network {
		s += wNetwork
	}
	if r.State {
		s += wState
		if r.City {
			s += wCity
		}
	}
	if r.Mine {
		s += wMine
	}
	// Freshness: minus ln 2 for each half-life of age, the log of halving.
	age := max(0, now.Sub(r.At).Hours())
	s -= math.Ln2 * age / FreshHalfLife.Hours()
	if r.Seen {
		s += wSeen
	}
	if rnd != nil {
		s += wExplore * (BetaDraw(r.Whole+1, max(0, r.Views-r.Whole)+1, rnd) - priorWhole)
	}
	return s
}

// BetaDraw draws from Beta(a, b) as X/(X+Y) of two Gamma draws (Marsaglia–Tsang), from a uniform source.
func BetaDraw(a, b float64, rnd func() float64) float64 {
	x, y := gammaDraw(a, rnd), gammaDraw(b, rnd)
	if x+y == 0 {
		return 0.5
	}
	return x / (x + y)
}

func gammaDraw(k float64, rnd func() float64) float64 {
	if k < 1 {
		// Gamma(k) = Gamma(k+1)·U^(1/k)
		return gammaDraw(k+1, rnd) * math.Pow(max(rnd(), 1e-12), 1/k)
	}
	d := k - 1.0/3
	c := 1 / math.Sqrt(9*d)
	for range 64 {
		z := normalDraw(rnd)
		v := 1 + c*z
		if v <= 0 {
			continue
		}
		v = v * v * v
		u := max(rnd(), 1e-12)
		if math.Log(u) < 0.5*z*z+d-d*v+d*math.Log(v) {
			return d * v
		}
	}
	return k // the mean, should the loop run out
}

// normalDraw: Box–Muller.
func normalDraw(rnd func() float64) float64 {
	u1, u2 := max(rnd(), 1e-12), rnd()
	return math.Sqrt(-2*math.Log(u1)) * math.Cos(2*math.Pi*u2)
}

// Ranked is a reel and its score.
type Ranked struct {
	ID    string
	Owner string
	Score float64
}

// Diversify orders by score, best first, but never lets one business hold more than run reels in a row while another
// is waiting: the next best of another business goes first (a greedy re-rank, as maximal marginal relevance does).
func Diversify(in []Ranked, run int) []Ranked {
	rest := slices.Clone(in)
	slices.SortStableFunc(rest, func(x, y Ranked) int { return cmpFloat(y.Score, x.Score) })
	out := make([]Ranked, 0, len(rest))
	streak, last := 0, ""
	for len(rest) > 0 {
		pick := 0
		if streak >= run {
			for i, r := range rest {
				if r.Owner != last {
					pick = i
					break
				}
			}
		}
		r := rest[pick]
		rest = slices.Delete(rest, pick, pick+1)
		if r.Owner == last {
			streak++
		} else {
			last, streak = r.Owner, 1
		}
		out = append(out, r)
	}
	return out
}

// StoryParts splits a video of length seconds into parts of at most part seconds, as Instagram splits a long video
// into stories: [from, to) of each, the last one shorter. most caps how many; nothing for a length unknown.
func StoryParts(length, part float64, most int) [][2]float64 {
	if length <= 0 || part <= 0 || most < 1 {
		return nil
	}
	out := [][2]float64{}
	for from := 0.0; from < length-0.5 && len(out) < most; from += part {
		out = append(out, [2]float64{from, math.Min(from+part, length)})
	}
	return out
}

func clampFloat(v, lo, hi float64) float64 {
	if math.IsNaN(v) || math.IsInf(v, 0) {
		return (lo + hi) / 2
	}
	return min(max(v, lo), hi)
}

func cmpFloat(a, b float64) int {
	if math.IsNaN(a) {
		if math.IsNaN(b) {
			return 0
		}
		return 1
	}
	if math.IsNaN(b) {
		return -1
	}
	return cmp.Compare(a, b)
}
