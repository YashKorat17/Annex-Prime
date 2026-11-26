package app

import (
	"context"
	"fmt"
	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
	"golang.org/x/crypto/bcrypt"
	"strings"
	"time"
)

func validRole(role string) bool {
	return role == "admin" || role == "manager" || role == "accountant" || role == "staff" || role == "viewer"
}

// listTeam: GET /team?limit=, oldest first (15 unless asked, up to 200).
func (a *App) listTeam(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	limit, good := listLimit(c, 200)
	if !good {
		return
	}
	// A firm's team is its own people and the owner of the account it belongs to.
	cur, err := a.db.Collection("users").Find(c.Request.Context(), bson.M{"$or": bson.A{bson.M{"tid": tenant(c)}, bson.M{"firms": tenant(c)}}}, options.Find().SetSort(bson.D{{Key: "c_at", Value: 1}}).SetLimit(limit))
	if err != nil {
		dbError(c, err)
		return
	}
	rows := []User{}
	if err = cur.All(c.Request.Context(), &rows); err != nil {
		dbError(c, err)
		return
	}
	c.JSON(200, gin.H{"message": fmt.Sprintf("%d team members", len(rows)), "data": rows})
}
func (a *App) createUser(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	var in struct {
		Name     string `json:"name"`
		Email    string `json:"email"`
		Username string `json:"username"`
		Password string `json:"password"`
		Role     string `json:"role"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid user", err)
		return
	}
	in.Email = strings.ToLower(strings.TrimSpace(in.Email))
	in.Username = strings.ToLower(strings.TrimSpace(in.Username))
	in.Name = titleWords(in.Name)
	if len(in.Name) < 2 || len(in.Name) > 100 || !validEmail(in.Email) || !validPassword(in.Password) || !validRole(in.Role) {
		fail(c, 400, "Provide name, email, username, role, and a 8–72 character initial password")
		return
	}
	// Every member has a username, like the owner: they sign in with it, and it stays theirs for good.
	if !usernamePattern.MatchString(in.Username) {
		fail(c, 400, usernameRule)
		return
	}
	if words, err := a.taken(c.Request.Context(), in.Username, "", ""); err != nil {
		dbError(c, err)
		return
	} else if words != "" {
		fail(c, 409, words)
		return
	}
	if actor(c).Role == "admin" && in.Role == "admin" {
		fail(c, 403, "Only the company owner can appoint administrators")
		return
	}
	if !a.roomForMember(c) {
		return
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(in.Password), 12)
	if err != nil {
		fail(c, 500, "Cannot secure password")
		return
	}
	u := User{ID: uuid.NewString(), TenantID: tenant(c), Name: in.Name, Email: in.Email, Username: in.Username, Role: in.Role, PasswordHash: string(hash), Active: true, CreatedAt: time.Now().UTC()}
	err = a.tx(c.Request.Context(), func(ctx context.Context) error {
		if _, e := a.db.Collection("users").InsertOne(ctx, u); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "created team member", "users", u.ID, u.Name+" · "+u.Role, nil, u)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 201, u.Name+" can now sign in as "+u.Role, u)
}
func (a *App) updateUser(c *gin.Context) {
	if !requireWrite(c, "team") {
		return
	}
	var in struct {
		Role   string `json:"role"`
		Active bool   `json:"active"`
	}
	if c.ShouldBindJSON(&in) != nil || !validRole(in.Role) {
		fail(c, 400, "Select a valid role")
		return
	}
	// Turning someone back on takes a place on the plan, like adding them.
	if in.Active {
		n, e := a.db.Collection("users").CountDocuments(c.Request.Context(), bson.M{"_id": c.Param("id"), "tid": tenant(c), "active": true})
		if e != nil {
			dbError(c, e)
			return
		}
		if n == 0 && !a.roomForMember(c) {
			return
		}
	}
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var u User
		if e := a.db.Collection("users").FindOne(ctx, bson.M{"_id": c.Param("id"), "tid": tenant(c)}).Decode(&u); e != nil {
			return e
		}
		if u.Role == "owner" || u.ID == actor(c).ID {
			return businessError("The owner and your own account cannot be changed here")
		}
		if actor(c).Role == "admin" && (u.Role == "admin" || in.Role == "admin") {
			return businessError("Only the owner can manage administrators")
		}
		_, e := a.db.Collection("users").UpdateOne(ctx, bson.M{"_id": u.ID, "tid": tenant(c)}, setFields(bson.M{"role": in.Role, "active": in.Active}))
		if e != nil {
			return e
		}
		after := u
		after.Role = in.Role
		after.Active = in.Active
		return a.auditChange(ctx, c, "updated team access", "users", u.ID, u.Name+" · "+in.Role, u, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	a.forgetUser(c.Request.Context(), c.Param("id"))
	if !in.Active {
		_ = a.endSessions(c.Request.Context(), c.Param("id"), "")
	}
	ok(c, 200, "Team access updated", nil)
}
