package app

import (
	"slices"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"go.mongodb.org/mongo-driver/v2/bson"
)

// The first visit asks a person two things before the app opens: do they buy, sell or both on the AnnexOne Shop,
// and which categories they need now. The answers stay on the person (User.Intro) and the shop opens on them;
// Settings asks again whenever they want to change them.

var introSides = []string{"buyer", "seller", "both"}

// saveIntro: POST /api/account/intro {side, categories}.
func (a *App) saveIntro(c *gin.Context) {
	var in struct {
		Side       string   `json:"side"`
		Categories []string `json:"categories"`
	}
	if err := c.ShouldBindJSON(&in); err != nil || !slices.Contains(introSides, in.Side) {
		fail(c, 400, "Say whether you buy, sell or both")
		return
	}
	ctx := c.Request.Context()
	known := a.categories(ctx)
	picked := []string{}
	for _, raw := range in.Categories {
		cat := strings.TrimSpace(raw)
		i := slices.IndexFunc(known, func(k string) bool { return strings.EqualFold(k, cat) })
		if i < 0 {
			fail(c, 400, "Choose categories from the list")
			return
		}
		if !slices.Contains(picked, known[i]) {
			picked = append(picked, known[i])
		}
	}
	if len(picked) > 30 {
		fail(c, 400, "Choose up to 30 categories")
		return
	}
	u := actor(c)
	intro := Intro{Side: in.Side, Categories: picked, At: time.Now().UTC().Truncate(time.Millisecond)}
	if _, err := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID}, bson.M{"$set": bson.M{"intro": intro}}); err != nil {
		dbError(c, err)
		return
	}
	a.forgetUser(ctx, u.ID)
	ok(c, 200, "Thanks, AnnexOne is set up for you", intro)
}
