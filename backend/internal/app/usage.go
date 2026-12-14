package app

import (
	"bufio"
	"cmp"
	"context"
	"encoding/json"
	"io/fs"
	"log"
	"mime"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"annexprime/backend/internal/docdb"
	"annexprime/backend/internal/docdb/options"
)

// Usage (/api/root/usage) and the kept activity logs (/api/root/logs): the root console's view of how each person
// uses AnnexOne, and a copy of every company's activity log on disk, for safety.
//
// Every activity-log entry goes to MongoDB (audit) and, once it is committed, as one JSON line to
// LOG_DIR/<YYYY-MM-DD>.jsonl (India's day). The files are only ever appended to: deleting a company, its owner's
// account or restoring a backup takes its entries out of MongoDB but never out of them, so who did what, when and
// from where stays on the server. Only the root console lists and downloads them.

// auditBatch is the context key a.tx keeps a transaction's entries under, so they reach the file only after it commits.
type auditBatch struct{}

// saveAudit adds one entry to the activity log, and to the day's file: now, or when its transaction commits.
func (a *App) saveAudit(ctx context.Context, e Audit) error {
	if batch, inTx := ctx.Value(auditBatch{}).(*[]Audit); inTx {
		*batch = append(*batch, e)
		return nil
	}
	if _, err := a.db.Collection("audit").InsertOne(ctx, e); err != nil {
		return err
	}
	a.auditGen.Add(1)
	a.keepLogs(e)
	return nil
}

// logLine is what the files keep of an entry: who, which company, what, when, from where and what changed. The
// record's whole before and after stay in MongoDB alone.
type logLine struct {
	ID        string        `json:"id"`
	At        time.Time     `json:"at"`
	CompanyID string        `json:"companyId,omitempty"`
	Actor     string        `json:"actor,omitempty"`
	ActorID   string        `json:"actorId,omitempty"`
	Email     string        `json:"email,omitempty"`
	Role      string        `json:"role,omitempty"`
	Action    string        `json:"action"`
	Entity    string        `json:"entity,omitempty"`
	RecordID  string        `json:"recordId,omitempty"`
	Detail    string        `json:"detail,omitempty"`
	IP        string        `json:"ip,omitempty"`
	Agent     string        `json:"agent,omitempty"`
	Method    string        `json:"method,omitempty"`
	Path      string        `json:"path,omitempty"`
	RequestID string        `json:"requestId,omitempty"`
	Changes   []AuditChange `json:"changes,omitempty"`
}

// keepLogs queues activity-log lines onto a background buffered file writer so requests do not wait on file opens/closes.
func (a *App) keepLogs(events ...Audit) {
	if len(events) == 0 {
		return
	}
	cp := slices.Clone(events)
	select {
	case a.logQ <- cp:
	default:
		a.writeLogLines(cp)
	}
}

type dayLogWriter struct {
	f *os.File
	w *bufio.Writer
}

func (a *App) logWorker() {
	defer close(a.logDone)
	files := map[string]*dayLogWriter{}
	closeAll := func() {
		for day, dl := range files {
			_ = dl.w.Flush()
			_ = dl.f.Close()
			delete(files, day)
		}
	}
	defer closeAll()
	ticker := time.NewTicker(250 * time.Millisecond)
	defer ticker.Stop()
	dirReady := false
	writeBatch := func(events []Audit) {
		if len(events) == 0 {
			return
		}
		if !dirReady {
			if err := os.MkdirAll(a.cfg.LogDir, 0o700); err != nil {
				log.Printf("activity log file: %v", err)
				return
			}
			dirReady = true
		}
		for _, e := range events {
			line, err := json.Marshal(logLine{ID: e.ID, At: e.At, CompanyID: e.TenantID, Actor: e.Actor, ActorID: e.ActorID, Email: e.ActorEmail, Role: e.ActorRole, Action: e.Action, Entity: e.Entity, RecordID: e.RecordID, Detail: e.Detail, IP: e.IP, Agent: e.UserAgent, Method: e.Method, Path: e.Path, RequestID: e.RequestID, Changes: e.Changes})
			if err != nil {
				log.Printf("activity log file: %v", err)
				continue
			}
			day := e.At.In(istZone).Format("2006-01-02")
			dl := files[day]
			if dl == nil {
				if len(files) >= 4 {
					closeAll()
				}
				f, err := os.OpenFile(filepath.Join(a.cfg.LogDir, day+".jsonl"), os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o600)
				if err != nil {
					log.Printf("activity log file: %v", err)
					continue
				}
				dl = &dayLogWriter{f: f, w: bufio.NewWriterSize(f, 64*1024)}
				files[day] = dl
			}
			_, _ = dl.w.Write(line)
			_ = dl.w.WriteByte('\n')
		}
	}
	for {
		select {
		case <-a.quit:
			for {
				select {
				case b := <-a.logQ:
					writeBatch(b)
				default:
					return
				}
			}
		case b := <-a.logQ:
			writeBatch(b)
		case <-ticker.C:
			for _, dl := range files {
				_ = dl.w.Flush()
			}
		}
	}
}

func (a *App) writeLogLines(events []Audit) {
	if len(events) == 0 {
		return
	}
	if err := os.MkdirAll(a.cfg.LogDir, 0o700); err != nil {
		log.Printf("activity log file: %v", err)
		return
	}
	for _, e := range events {
		line, err := json.Marshal(logLine{ID: e.ID, At: e.At, CompanyID: e.TenantID, Actor: e.Actor, ActorID: e.ActorID, Email: e.ActorEmail, Role: e.ActorRole, Action: e.Action, Entity: e.Entity, RecordID: e.RecordID, Detail: e.Detail, IP: e.IP, Agent: e.UserAgent, Method: e.Method, Path: e.Path, RequestID: e.RequestID, Changes: e.Changes})
		if err != nil {
			continue
		}
		f, err := os.OpenFile(filepath.Join(a.cfg.LogDir, e.At.In(istZone).Format("2006-01-02")+".jsonl"), os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o600)
		if err != nil {
			return
		}
		_, _ = f.Write(append(line, '\n'))
		_ = f.Close()
	}
}

// ----- usage -----

// UsageUser is one person's use of AnnexOne in the period.
type UsageUser struct {
	ID         string     `json:"id"`
	Name       string     `json:"name"`
	Email      string     `json:"email"`
	Username   string     `json:"username"`
	Role       string     `json:"role"`
	Root       bool       `json:"root,omitempty"`
	Active     bool       `json:"active"`
	Company    string     `json:"company"` // the company the person belongs to (an owner's registered one)
	CreatedAt  time.Time  `json:"createdAt"`
	Devices    int        `json:"devices"` // signed in now
	LastSeen   *time.Time `json:"lastSeen,omitempty"`
	Actions    int64      `json:"actions"` // activity-log entries in the period
	SignIns    int64      `json:"signIns"`
	ActiveDays int64      `json:"activeDays"`
	LastAction string     `json:"lastAction,omitempty"`
	LastAt     *time.Time `json:"lastAt,omitempty"`
	LastIP     string     `json:"lastIp,omitempty"`
}

// UsageCompany is one company's size and activity.
type UsageCompany struct {
	ID      string     `json:"id"`
	Name    string     `json:"name"`
	Owner   string     `json:"owner"`
	Users   int        `json:"users"`   // team members, the owner not counted
	Records int64      `json:"records"` // not deleted
	Storage int64      `json:"storage"` // bytes of its uploads on disk
	Actions int64      `json:"actions"` // activity-log entries in the period
	LastAt  *time.Time `json:"lastAt,omitempty"`
}

// rootUsage: GET /root/usage?days=30, every person's and company's use of AnnexOne in the last days (1–366).
// ponytail: reads every user's sessions, counts every record collection and walks every company's uploads per load;
// keep the numbers in a collection, updated hourly, if the server grows past a few thousand users.
func (a *App) rootUsage(c *gin.Context) {
	days, err := strconv.Atoi(c.DefaultQuery("days", "30"))
	if err != nil || days < 1 || days > 366 {
		fail(c, 400, "Days must be 1–366")
		return
	}
	ctx := c.Request.Context()
	since := time.Now().UTC().AddDate(0, 0, -days)
	var users []User
	cur, err := a.db.Collection("users").Find(ctx, bson.M{}, options.Find().SetProjection(bson.M{"name": 1, "email": 1, "uname": 1, "role": 1, "tid": 1, "active": 1, "c_at": 1, "root": 1, "firms": 1}).SetLimit(20000))
	if err != nil {
		dbError(c, err)
		return
	}
	if err = cur.All(ctx, &users); err != nil {
		dbError(c, err)
		return
	}
	var companies []Company
	cur, err = a.db.Collection("companies").Find(ctx, bson.M{}, options.Find().SetProjection(bson.M{"name": 1}).SetLimit(20000))
	if err != nil {
		dbError(c, err)
		return
	}
	if err = cur.All(ctx, &companies); err != nil {
		dbError(c, err)
		return
	}
	// The activity log in the period, by person and by company, newest first so $first is the latest.
	type byPerson struct {
		ID     string    `bson:"_id"`
		N      int64     `bson:"n"`
		In     int64     `bson:"in"`
		Days   int64     `bson:"days"`
		Last   time.Time `bson:"last"`
		Action string    `bson:"what"`
		IP     string    `bson:"ip"`
	}
	type byCompany struct {
		ID   string    `bson:"_id"`
		N    int64     `bson:"n"`
		Last time.Time `bson:"last"`
	}
	var facets []struct {
		People    []byPerson  `bson:"people"`
		Companies []byCompany `bson:"companies"`
	}
	cur, err = a.db.Collection("audit").Aggregate(ctx, docdb.Pipeline{
		{{Key: "$match", Value: bson.M{"at": bson.M{"$gte": since}}}},
		{{Key: "$sort", Value: bson.D{{Key: "at", Value: -1}}}},
		{{Key: "$facet", Value: bson.M{
			"people": bson.A{
				bson.M{"$match": bson.M{"act_id": bson.M{"$gt": ""}}},
				bson.M{"$group": bson.M{"_id": "$act_id", "n": bson.M{"$sum": 1}, "in": bson.M{"$sum": bson.M{"$cond": bson.A{bson.M{"$eq": bson.A{"$action", "signed in"}}, 1, 0}}}, "last": bson.M{"$first": "$at"}, "what": bson.M{"$first": "$action"}, "ip": bson.M{"$first": "$ip"}, "days": bson.M{"$addToSet": bson.M{"$dateToString": bson.M{"format": "%Y-%m-%d", "date": "$at", "timezone": "+05:30"}}}}},
				bson.M{"$set": bson.M{"days": bson.M{"$size": "$days"}}},
			},
			"companies": bson.A{
				bson.M{"$match": bson.M{"tid": bson.M{"$gt": ""}}},
				bson.M{"$group": bson.M{"_id": "$tid", "n": bson.M{"$sum": 1}, "last": bson.M{"$first": "$at"}}},
			},
		}}},
	}, options.Aggregate().SetAllowDiskUse(true))
	if err != nil {
		dbError(c, err)
		return
	}
	if err = cur.All(ctx, &facets); err != nil {
		dbError(c, err)
		return
	}
	people, busy := map[string]byPerson{}, map[string]byCompany{}
	if len(facets) == 1 {
		for _, p := range facets[0].People {
			people[p.ID] = p
		}
		for _, x := range facets[0].Companies {
			busy[x.ID] = x
		}
	}
	// Records per company, every kind, deleted ones left out.
	records := map[string]int64{}
	var recMu sync.Mutex
	var recWG sync.WaitGroup
	var recErr error
	for kind := range kinds {
		recWG.Add(1)
		go func(k string) {
			defer recWG.Done()
			var groups []struct {
				ID string `bson:"_id"`
				N  int64  `bson:"n"`
			}
			cur, e := a.col(k).Aggregate(ctx, docdb.Pipeline{
				{{Key: "$match", Value: bson.M{"is_delete": bson.M{"$ne": true}}}},
				{{Key: "$group", Value: bson.M{"_id": "$tid", "n": bson.M{"$sum": 1}}}},
			})
			if e == nil {
				e = cur.All(ctx, &groups)
			}
			recMu.Lock()
			if e != nil && recErr == nil {
				recErr = e
			}
			for _, g := range groups {
				records[g.ID] += g.N
			}
			recMu.Unlock()
		}(kind)
	}
	recWG.Wait()
	if recErr != nil {
		dbError(c, recErr)
		return
	}
	names, owners, team := map[string]string{}, map[string]string{}, map[string]int{}
	for _, co := range companies {
		names[co.ID] = co.Name
	}
	for _, u := range users {
		if u.Role == "owner" {
			for _, id := range firmIDs(u) {
				owners[id] = u.Name
			}
		} else {
			team[u.TenantID]++
		}
	}
	out := make([]UsageUser, 0, len(users))
	for _, u := range users {
		x := UsageUser{ID: u.ID, Name: u.Name, Email: u.Email, Username: u.Username, Role: u.Role, Root: u.Root, Active: u.Active, Company: names[u.TenantID], CreatedAt: u.CreatedAt}
		if sessions, e := a.sessionsOf(ctx, u.ID); e == nil {
			x.Devices = len(sessions)
			for _, s := range sessions {
				if seen := s.Seen; x.LastSeen == nil || seen.After(*x.LastSeen) {
					x.LastSeen = &seen
				}
			}
		}
		if p, found := people[u.ID]; found {
			x.Actions, x.SignIns, x.ActiveDays, x.LastAction, x.LastIP = p.N, p.In, p.Days, p.Action, p.IP
			x.LastAt = &p.Last
		}
		out = append(out, x)
	}
	// Latest used first: a live session's last request, else the last activity-log entry.
	latest := func(x UsageUser) time.Time {
		if x.LastSeen != nil && (x.LastAt == nil || x.LastSeen.After(*x.LastAt)) {
			return *x.LastSeen
		}
		if x.LastAt != nil {
			return *x.LastAt
		}
		return time.Time{}
	}
	slices.SortFunc(out, func(p, q UsageUser) int { return latest(q).Compare(latest(p)) })
	cos := make([]UsageCompany, 0, len(companies))
	for _, co := range companies {
		x := UsageCompany{ID: co.ID, Name: co.Name, Owner: owners[co.ID], Users: team[co.ID], Records: records[co.ID], Storage: a.uploadBytes(co.ID)}
		if b, found := busy[co.ID]; found {
			x.Actions, x.LastAt = b.N, &b.Last
		}
		cos = append(cos, x)
	}
	slices.SortFunc(cos, func(p, q UsageCompany) int { return cmp.Compare(q.Storage, p.Storage) })
	ok(c, 200, strconv.Itoa(len(out))+" people", gin.H{"days": days, "since": since, "users": out, "companies": cos})
}

// uploadBytes adds up a company's uploads on disk, UPLOAD_DIR/<company>.
func (a *App) uploadBytes(tid string) int64 {
	if _, err := uuid.Parse(tid); err != nil {
		return 0 // never a path outside the company's own folder
	}
	var n int64
	_ = filepath.WalkDir(filepath.Join(a.cfg.UploadDir, tid), func(_ string, d fs.DirEntry, err error) error {
		if err == nil && !d.IsDir() {
			if info, e := d.Info(); e == nil {
				n += info.Size()
			}
		}
		return nil
	})
	return n
}

// ----- kept logs -----

// LogFile is one day's file of the activity logs.
type LogFile struct {
	Day     string    `json:"day"`
	Size    int64     `json:"size"`
	Updated time.Time `json:"updated"`
}

// rootLogs: GET /root/logs, the days whose activity is kept on disk, newest first.
func (a *App) rootLogs(c *gin.Context) {
	entries, err := os.ReadDir(a.cfg.LogDir)
	if err != nil && !os.IsNotExist(err) {
		fail(c, 500, "The kept logs cannot be read; see the API log")
		log.Printf("kept logs: %v", err)
		return
	}
	files := []LogFile{}
	var total int64
	for _, e := range entries {
		day, isLog := strings.CutSuffix(e.Name(), ".jsonl")
		if _, bad := time.Parse("2006-01-02", day); !isLog || bad != nil || e.IsDir() {
			continue
		}
		if info, ierr := e.Info(); ierr == nil {
			files = append(files, LogFile{Day: day, Size: info.Size(), Updated: info.ModTime().UTC()})
			total += info.Size()
		}
	}
	slices.SortFunc(files, func(p, q LogFile) int { return strings.Compare(q.Day, p.Day) })
	ok(c, 200, strconv.Itoa(len(files))+" days", gin.H{"files": files, "size": total})
}

// rootLogFile: GET /root/logs/:day downloads one day's file. Each download is in the root company's activity log.
func (a *App) rootLogFile(c *gin.Context) {
	day := c.Param("day")
	if _, err := time.Parse("2006-01-02", day); err != nil {
		fail(c, 400, "A day is YYYY-MM-DD")
		return
	}
	path := filepath.Join(a.cfg.LogDir, day+".jsonl")
	if info, err := os.Stat(path); err != nil || info.IsDir() {
		fail(c, 404, "No activity is kept for "+day)
		return
	}
	if err := a.auditChange(c.Request.Context(), c, "downloaded activity log", "logs", day, "The activity log of "+day, nil, nil); err != nil {
		log.Printf("activity log: %v", err)
	}
	c.Header("Content-Disposition", mime.FormatMediaType("attachment", map[string]string{"filename": "AnnexOne-activity-" + day + ".jsonl"}))
	c.Header("Content-Type", "application/x-ndjson")
	c.File(path)
}
