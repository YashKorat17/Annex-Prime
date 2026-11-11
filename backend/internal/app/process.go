package app

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"go.mongodb.org/mongo-driver/v2/bson"
	"go.mongodb.org/mongo-driver/v2/mongo"
	"go.mongodb.org/mongo-driver/v2/mongo/options"
)

// Processes, as in Annex Enterprise: the company keeps a catalogue of making steps (process types, each
// optionally on a work template, with a usual price); a product gets steps from it, in order, each pending, in
// process or done, and each optionally made for a customer at a price (Enterprise's jobs). A work that names a
// product's step (Record.ProcessID) finishes it, or, when the step is split among workers, leaves it in process
// for the next work. Steps live on the product (Record.Processes). A step is given to a group of employees, and its
// rates are per its template's unit: the works linked to it make its actual cost, and what they did × the
// customer's rate what the customer pays (stepBilled); the difference is the company's actual profit.

var processStatuses = []string{"pending", "in-process", "done"}

// selfCustomer is the customer of a step the company makes for itself (its own work, for its own stock): no
// customer pays for it, so its rate is only what it is worth; the employee's rate is still paid.
const selfCustomer = "self"

// validRate checks a customer's or an employee's rate.
func validRate(v *int64) bool { return v == nil || (*v >= 0 && *v <= maxMoney) }

// employees are a step's group: the employees it is given to, or the one employee of a step saved before groups.
func (p Process) employees() []string {
	if len(p.EmployeeIDs) > 0 || p.EmployeeID == "" {
		return p.EmployeeIDs
	}
	return []string{p.EmployeeID}
}

// setEmployees gives a step to these employees, each once, in a slice of its own (a step's copy never writes into
// the product it was copied from).
func (p *Process) setEmployees(ids []string) {
	out := []string{}
	for _, id := range ids {
		if id != "" && !slices.Contains(out, id) {
			out = append(out, id)
		}
	}
	p.EmployeeIDs, p.EmployeeID = out, ""
}

// rateBasis says what a step's rates are per, from the type of its work template: a gram (net weight; the weight on
// a difference work) for every type but pieces, and a piece for pieces and both (Wax: pieces and weight at once). A
// step on no template, or on one since removed, has flat rates for the whole step.
func rateBasis(company Company, templateID string) (grams, pieces bool) {
	i := slices.IndexFunc(company.WorkTemplates, func(t WorkTemplate) bool { return t.ID == templateID })
	if templateID == "" || i < 0 {
		return false, false
	}
	t := company.WorkTemplates[i].Type
	return t != "piece", hasPieces(t)
}

// workUnits are what a work did, that a step's rates are per: its net weight (its weight on a difference work) and
// its pieces.
func workUnits(w Record) (mg, pcs int64) {
	if mg = w.NetMg; w.Type == "diff" {
		mg = w.WeightMg
	}
	for _, p := range w.PieceRows {
		pcs += p.Pieces
	}
	return mg, pcs
}

// stepBilled is what the customer pays for a step: on a template, its rates × what the works linked to it did (per
// gram, per piece); on none, its flat rate. The company's own steps (Self) bill nobody.
func stepBilled(company Company, s Process, works []Record) int64 {
	if s.CustomerID == selfCustomer {
		return 0
	}
	grams, pieces := rateBasis(company, s.TemplateID)
	if !grams && !pieces {
		return s.RatePaise
	}
	var total int64
	for _, w := range works {
		mg, pcs := workUnits(w)
		if grams {
			v, err := perGram(mg, s.RatePaise)
			if err != nil {
				v = maxMoney
			}
			total += v
		}
		if pieces {
			total += pcs * s.PieceRate
		}
	}
	return min(total, maxMoney)
}

// stepWorks are the works linked to these steps, by step, with what stepBilled needs of them.
func (a *App) stepWorks(ctx context.Context, tid string, ids []string) (map[string][]Record, error) {
	by := map[string][]Record{}
	if len(ids) == 0 {
		return by, nil
	}
	works, err := a.findRecords(ctx, "works", bson.M{"tid": tid, "prc_id": bson.M{"$in": ids}, "is_delete": bson.M{"$ne": true}},
		options.Find().SetProjection(bson.M{"prc_id": 1, "type": 1, "net": 1, "wt": 1, "w_pcs": 1, "amt": 1}))
	for _, w := range works {
		by[w.ProcessID] = append(by[w.ProcessID], w)
	}
	return by, err
}

// saveProcessTypes replaces the company's process types: PUT /company/process-types {processTypes}.
// Whoever can change products can name them. Products keep the steps they were given.
func (a *App) saveProcessTypes(c *gin.Context) {
	if !requireWrite(c, "products") {
		return
	}
	var in struct {
		ProcessTypes []ProcessType `json:"processTypes"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid process types", err)
		return
	}
	if len(in.ProcessTypes) > 100 {
		fail(c, 400, "Up to 100 process types")
		return
	}
	for i := range in.ProcessTypes {
		t := &in.ProcessTypes[i]
		t.Name = titleWords(t.Name)
		if len(t.Name) < 2 || len(t.Name) > 60 {
			fail(c, 400, "A process type's name is 2–60 characters")
			return
		}
		if !validRate(&t.RatePaise) || !validRate(&t.EmployeeRatePaise) || !validRate(&t.PieceRatePaise) || !validRate(&t.EmployeePieceRatePaise) {
			fail(c, 400, "The rates of "+t.Name+" are outside the supported range")
			return
		}
		if slices.ContainsFunc(in.ProcessTypes[:i], func(x ProcessType) bool { return strings.EqualFold(x.Name, t.Name) }) {
			fail(c, 400, "A process type with this name already exists: "+t.Name)
			return
		}
		if _, err := uuid.Parse(t.ID); err != nil {
			t.ID = uuid.NewString()
		}
	}
	var after Company
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		var before Company
		if e := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tenant(c)}).Decode(&before); e != nil {
			return e
		}
		for _, t := range in.ProcessTypes {
			if e := templateOf(before, t.TemplateID, t.Name); e != nil {
				return e
			}
		}
		after = before
		after.ProcessTypes = in.ProcessTypes
		if _, e := a.db.Collection("companies").UpdateOne(ctx, bson.M{"_id": tenant(c)}, setFields(bson.M{"prc_t": in.ProcessTypes})); e != nil {
			return e
		}
		return a.auditChange(ctx, c, "updated process types", "companies", after.ID, after.Name, before, after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, "Process types saved", after)
}

// processCode is a step's code: the product's code and the step's number, one past the highest so far, so a
// removed step's number is never given again (PRD-1A2B3C4D-P3).
func processCode(product Record) string {
	n := len(product.Processes)
	for _, p := range product.Processes {
		if i := strings.LastIndex(p.Code, "-P"); i >= 0 {
			if v, err := strconv.Atoi(p.Code[i+2:]); err == nil && v > n {
				n = v
			}
		}
	}
	return fmt.Sprintf("%s-P%d", product.Code, n+1)
}

// changeProcesses runs one change to a product's steps in a transaction and answers with the product.
func (a *App) changeProcesses(c *gin.Context, message string, change func(ctx context.Context, product *Record) error) {
	if c.Param("kind") != "products" {
		fail(c, 404, "Unknown module")
		return
	}
	if !requireWrite(c, "products") {
		return
	}
	var after Record
	err := a.tx(c.Request.Context(), func(ctx context.Context) error {
		before, e := a.getRecord(ctx, tenant(c), "products", c.Param("id"))
		if e != nil {
			return e
		}
		after = before
		after.Processes = slices.Clone(before.Processes)
		if e = change(ctx, &after); e != nil {
			return e
		}
		return a.saveProcesses(ctx, c, before, &after)
	})
	if err != nil {
		operationError(c, err)
		return
	}
	ok(c, 200, message, a.named(c.Request.Context(), after))
}

// saveProcesses writes a product's steps and records the change in the activity log.
func (a *App) saveProcesses(ctx context.Context, c *gin.Context, before Record, after *Record) error {
	after.UpdatedAt = time.Now().UTC().Truncate(time.Millisecond)
	if _, err := a.col("products").UpdateOne(ctx, bson.M{"_id": after.ID, "tid": tenant(c)}, setFields(bson.M{"prc": after.Processes, "u_at": after.UpdatedAt})); err != nil {
		return err
	}
	// A customer on AES sees its processes there (aesProcesses) and hears when one is finished.
	finished := []string{}
	for _, p := range after.Processes {
		if p.Status == "done" && p.CustomerID != "" && p.CustomerID != selfCustomer && !slices.ContainsFunc(before.Processes, func(b Process) bool { return b.ID == p.ID && b.Status == "done" }) {
			finished = append(finished, p.ID)
		}
	}
	if len(finished) > 0 {
		tid, id := tenant(c), after.ID
		a.spawn("process notice", func() { a.processNotice(tid, id, finished) })
	}
	return a.auditChange(ctx, c, "updated processes", "products", after.ID, after.Code, before, after)
}

// templateOf checks that a process names a work template the company still has (or none).
func templateOf(company Company, id, name string) error {
	if id != "" && !slices.ContainsFunc(company.WorkTemplates, func(t WorkTemplate) bool { return t.ID == id }) {
		return businessError("The work template of " + name + " was removed; choose another")
	}
	return nil
}

// processCustomer checks the customer a step is made for and puts them in the product's metal book, as a
// document of that metal does. The company itself (selfCustomer) needs neither.
func (a *App) processCustomer(ctx context.Context, c *gin.Context, product Record, id string) error {
	if id == "" || id == selfCustomer {
		return nil
	}
	customer, err := a.getRecord(ctx, tenant(c), "customers", id)
	if errors.Is(err, mongo.ErrNoDocuments) {
		return businessError("This customer was removed; choose another")
	} else if err != nil {
		return err
	}
	return a.sameBook(ctx, tenant(c), customer, product.Metal)
}

// processEmployee checks the employee a step is given to, in the product's metal book as a work of that metal is.
func (a *App) processEmployee(ctx context.Context, c *gin.Context, product Record, id string) error {
	if id == "" {
		return nil
	}
	employee, err := a.getRecord(ctx, tenant(c), "employees", id)
	if errors.Is(err, mongo.ErrNoDocuments) || (err == nil && employee.IsDelete) {
		return businessError("This employee was removed; choose another")
	} else if err != nil {
		return err
	}
	return a.sameBook(ctx, tenant(c), employee, product.Metal)
}

// processInput is what adding or changing a step sends. On a change, a field left out stays as it was. RatePaise
// and PieceRatePaise are the customer's rates, EmployeeRatePaise and EmployeePieceRatePaise the employee's, each in
// the unit of the step's template (see rateBasis); employeeIds is the step's whole group. ID names the step a job's
// save changes (saveJob); blank adds one.
type processInput struct {
	ID                     string    `json:"id"`
	ProcessName            string    `json:"processName"`
	Name                   string    `json:"name"`
	TemplateID             *string   `json:"templateId"`
	CustomerID             *string   `json:"customerId"`
	RatePaise              *int64    `json:"ratePaise"`
	PieceRatePaise         *int64    `json:"pieceRatePaise"`
	EmployeeIDs            *[]string `json:"employeeIds"`
	EmployeeRatePaise      *int64    `json:"employeeRatePaise"`
	EmployeePieceRatePaise *int64    `json:"employeePieceRatePaise"`
	Status                 string    `json:"status"`
}

// ratesOK checks every rate a step's input sends.
func (in processInput) ratesOK() bool {
	return validRate(in.RatePaise) && validRate(in.PieceRatePaise) && validRate(in.EmployeeRatePaise) && validRate(in.EmployeePieceRatePaise) && (in.EmployeeIDs == nil || len(*in.EmployeeIDs) <= 20)
}

// empty: the input changes nothing on a step.
func (in processInput) empty() bool {
	return in.Status == "" && in.TemplateID == nil && in.CustomerID == nil && in.RatePaise == nil && in.PieceRatePaise == nil && in.EmployeeIDs == nil && in.EmployeeRatePaise == nil && in.EmployeePieceRatePaise == nil
}

// applyProcess puts what an input sends on a step: a new template, customer or employee is checked first (each
// once a save: checked).
func (a *App) applyProcess(ctx context.Context, c *gin.Context, company Company, product Record, p *Process, in processInput, checked map[string]bool) error {
	if in.ProcessName != "" {
		p.ProcessName = in.ProcessName
	}
	if in.TemplateID != nil && *in.TemplateID != p.TemplateID {
		if e := templateOf(company, *in.TemplateID, p.Name); e != nil {
			return e
		}
		p.TemplateID = *in.TemplateID
	}
	if in.CustomerID != nil && *in.CustomerID != p.CustomerID {
		if !checked["cus:"+*in.CustomerID] {
			if e := a.processCustomer(ctx, c, product, *in.CustomerID); e != nil {
				return e
			}
			checked["cus:"+*in.CustomerID] = true
		}
		p.CustomerID = *in.CustomerID
	}
	if in.EmployeeIDs != nil {
		for _, id := range *in.EmployeeIDs {
			if !checked["emp:"+id] && !slices.Contains(p.employees(), id) {
				if e := a.processEmployee(ctx, c, product, id); e != nil {
					return e
				}
				checked["emp:"+id] = true
			}
		}
		p.setEmployees(*in.EmployeeIDs)
	}
	for to, v := range map[*int64]*int64{&p.RatePaise: in.RatePaise, &p.PieceRate: in.PieceRatePaise, &p.EmpRate: in.EmployeeRatePaise, &p.EmpPieceRate: in.EmployeePieceRatePaise} {
		if v != nil {
			*to = *v
		}
	}
	return nil
}

// newProcess is a step for the end of a product: its process type's template and usual rates (when the catalogue
// has its name), then what the input sends.
func (a *App) newProcess(ctx context.Context, c *gin.Context, company Company, product Record, in processInput, checked map[string]bool) (Process, error) {
	p := Process{ID: uuid.NewString(), Code: processCode(product), ProcessName: in.ProcessName, Name: in.Name, Status: "pending", CreatedAt: time.Now().UTC().Truncate(time.Millisecond)}
	if in.TemplateID != nil && *in.TemplateID != "" {
		p.TemplateID = *in.TemplateID
	} else if i := slices.IndexFunc(company.WorkTemplates, func(t WorkTemplate) bool { return strings.EqualFold(t.Name, in.Name) }); i >= 0 {
		p.TemplateID = company.WorkTemplates[i].ID
	} else if i := slices.IndexFunc(company.ProcessTypes, func(t ProcessType) bool { return strings.EqualFold(t.Name, in.Name) }); i >= 0 {
		t := company.ProcessTypes[i]
		p.TemplateID, p.RatePaise, p.PieceRate = t.TemplateID, t.RatePaise, t.PieceRatePaise
	}
	if e := a.applyProcess(ctx, c, company, product, &p, in, checked); e != nil {
		return p, e
	}
	return p, templateOf(company, p.TemplateID, p.Name)
}

// stepNames checks the names of the steps an input adds (those without an ID) and every rate.
func stepNames(steps []processInput) string {
	for i := range steps {
		s := &steps[i]
		if s.ID == "" {
			if s.Name = titleWords(s.Name); len(s.Name) < 2 || len(s.Name) > 60 {
				return "Pick a process type for each step"
			}
		}
		if !s.ratesOK() {
			return "The rates of " + cmp.Or(s.Name, "a process") + " are outside the supported range, or it has over 20 employees"
		}
	}
	return ""
}

// addProcess puts steps at the end of a product, in order: POST /records/products/:id/processes {steps: [{name,
// templateId, customerId, ratePaise, pieceRatePaise, employeeIds, employeeRatePaise, employeePieceRatePaise}]},
// from the catalogue or typed; a job of several steps for a customer goes in at once. A process type's template and
// usual rates come with a step from the catalogue that sends none; customerId makes the step for that customer (or
// "self", the company), employeeIds gives it to that group.
func (a *App) addProcess(c *gin.Context) {
	var in struct {
		ProcessName string         `json:"processName"`
		Steps       []processInput `json:"steps"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid process", err)
		return
	}
	if len(in.Steps) < 1 || len(in.Steps) > 50 {
		fail(c, 400, "Pick a process type to add")
		return
	}
	for i := range in.Steps {
		in.Steps[i].ID = ""
	}
	if msg := stepNames(in.Steps); msg != "" {
		fail(c, 400, msg)
		return
	}
	message := "Process " + in.Steps[0].Name + " added"
	if len(in.Steps) > 1 {
		message = strconv.Itoa(len(in.Steps)) + " processes added"
	}
	a.changeProcesses(c, message, func(ctx context.Context, product *Record) error {
		if len(product.Processes)+len(in.Steps) > 50 {
			return businessError("A product holds up to 50 processes")
		}
		var company Company
		if e := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tenant(c)}).Decode(&company); e != nil {
			return e
		}
		checked := map[string]bool{}
		for _, s := range in.Steps {
			if s.ProcessName == "" && in.ProcessName != "" {
				s.ProcessName = in.ProcessName
			}
			p, e := a.newProcess(ctx, c, company, *product, s, checked)
			if e != nil {
				return e
			}
			product.Processes = append(product.Processes, p)
		}
		return nil
	})
}

// saveJob saves a job, one customer's steps on a product, at once: PUT /records/products/:id/processes {customerId,
// steps}. customerId names the job as it is ("" for stock, "self" for the company's own); a step with an id changes
// that step of the job (a customerId moves it to another), one without goes on the end, and the job's steps left
// out are removed (no steps: the whole job): the works that did them keep their figures and lose the link.
// Statuses change by PATCH and works.
func (a *App) saveJob(c *gin.Context) {
	var in struct {
		ProcessName string         `json:"processName"`
		CustomerID  string         `json:"customerId"`
		Steps       []processInput `json:"steps"`
	}
	if err := c.ShouldBindJSON(&in); err != nil {
		badBody(c, "Invalid process", err)
		return
	}
	if len(in.Steps) > 50 {
		fail(c, 400, "A process holds up to 50 steps")
		return
	}
	if msg := stepNames(in.Steps); msg != "" {
		fail(c, 400, msg)
		return
	}
	message := "Process saved"
	if len(in.Steps) == 0 {
		message = "Process deleted"
	}
	a.changeProcesses(c, message, func(ctx context.Context, product *Record) error {
		var company Company
		if e := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tenant(c)}).Decode(&company); e != nil {
			return e
		}
		job := map[string]bool{}
		for _, p := range product.Processes {
			if p.CustomerID == in.CustomerID {
				job[p.ID] = true
			}
		}
		keep, checked := map[string]bool{}, map[string]bool{}
		for _, s := range in.Steps {
			if s.ProcessName == "" && in.ProcessName != "" {
				s.ProcessName = in.ProcessName
			}
			if s.ID == "" {
				if s.CustomerID == nil {
					s.CustomerID = &in.CustomerID
				}
				p, e := a.newProcess(ctx, c, company, *product, s, checked)
				if e != nil {
					return e
				}
				product.Processes = append(product.Processes, p)
				continue
			}
			i := slices.IndexFunc(product.Processes, func(p Process) bool { return p.ID == s.ID })
			if i < 0 || !job[s.ID] || keep[s.ID] {
				return businessError("A step of this process was changed elsewhere; open it again")
			}
			keep[s.ID] = true
			if in.ProcessName != "" {
				product.Processes[i].ProcessName = in.ProcessName
			}
			if e := a.applyProcess(ctx, c, company, *product, &product.Processes[i], s, checked); e != nil {
				return e
			}
		}
		if len(product.Processes) > 50 {
			return businessError("A product holds up to 50 processes")
		}
		removed := []string{}
		product.Processes = slices.DeleteFunc(product.Processes, func(p Process) bool {
			gone := job[p.ID] && !keep[p.ID]
			if gone {
				removed = append(removed, p.ID)
			}
			return gone
		})
		if len(removed) == 0 {
			return nil
		}
		_, err := a.col("works").UpdateMany(ctx, bson.M{"tid": tenant(c), "prc_id": bson.M{"$in": removed}}, bson.M{"$unset": bson.M{"prc_id": "", "prc_pro": ""}})
		return err
	})
}

// updateProcess changes a step: PATCH /records/products/:id/processes/:pid {status, customerId, templateId,
// employeeIds and the rates}, each optional. Done stamps when; pending or in process reopens it, so the work that
// finished it no longer does.
func (a *App) updateProcess(c *gin.Context) {
	var in processInput
	if err := c.ShouldBindJSON(&in); err != nil || (in.Status != "" && !slices.Contains(processStatuses, in.Status)) {
		fail(c, 400, "Choose pending, in process or done")
		return
	}
	if in.empty() {
		fail(c, 400, "Nothing to change")
		return
	}
	if !in.ratesOK() {
		fail(c, 400, "The rates are outside the supported range, or the process has over 20 employees")
		return
	}
	a.changeProcesses(c, "Process updated", func(ctx context.Context, product *Record) error {
		i := slices.IndexFunc(product.Processes, func(p Process) bool { return p.ID == c.Param("pid") })
		if i < 0 {
			return businessError("This process was removed; open the product again")
		}
		var company Company
		if in.TemplateID != nil {
			if e := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tenant(c)}).Decode(&company); e != nil {
				return e
			}
		}
		p := &product.Processes[i]
		if e := a.applyProcess(ctx, c, company, *product, p, in, map[string]bool{}); e != nil {
			return e
		}
		if in.Status == "" {
			return nil
		}
		if p.Status = in.Status; in.Status == "done" {
			if p.CompletedAt == nil {
				now := time.Now().UTC().Truncate(time.Millisecond)
				p.CompletedAt = &now
			}
		} else {
			p.CompletedAt, p.WorkID = nil, ""
		}
		return nil
	})
}

// deleteProcess removes a step: DELETE /records/products/:id/processes/:pid. The works that did it keep their
// figures and lose the link.
func (a *App) deleteProcess(c *gin.Context) {
	a.changeProcesses(c, "Process removed", func(ctx context.Context, product *Record) error {
		i := slices.IndexFunc(product.Processes, func(p Process) bool { return p.ID == c.Param("pid") })
		if i < 0 {
			return businessError("This process was already removed")
		}
		product.Processes = slices.Delete(product.Processes, i, i+1)
		_, err := a.col("works").UpdateMany(ctx, bson.M{"tid": tenant(c), "prc_id": c.Param("pid")}, bson.M{"$unset": bson.M{"prc_id": "", "prc_pro": ""}})
		return err
	})
}

// linkWork applies a work to the product step it names, in the work's own transaction: the step it named
// before, if another, is released; the step it names now is finished (MarkDone, the default) or put in process.
// before is the work as it was (nil when new), after the work being saved (nil when deleted).
func (a *App) linkWork(ctx context.Context, c *gin.Context, before, after *Record) error {
	if before != nil && before.ProcessID != "" && (after == nil || after.ProcessID != before.ProcessID) {
		if err := a.releaseProcess(ctx, c, *before); err != nil {
			return err
		}
	}
	if after == nil {
		return nil
	}
	if after.ProcessID == "" {
		after.ProcessProduct = ""
		return nil
	}
	kept := before != nil && before.ProcessID == after.ProcessID
	if kept {
		after.ProcessProduct = before.ProcessProduct
	}
	product, err := a.getRecord(ctx, tenant(c), "products", after.ProcessProduct)
	if err != nil && !errors.Is(err, mongo.ErrNoDocuments) {
		return err
	}
	i := slices.IndexFunc(product.Processes, func(p Process) bool { return p.ID == after.ProcessID })
	if err != nil || i < 0 {
		if kept { // the product or its step went since; the work keeps its figures
			after.ProcessID, after.ProcessProduct = "", ""
			return nil
		}
		return businessError("This process was removed; choose another")
	}
	if after.Metal != "" && product.Metal != after.Metal {
		return businessError("Choose a process on a " + string(after.Metal) + " product")
	}
	next := product
	next.Processes = slices.Clone(product.Processes)
	p := &next.Processes[i]
	if !slices.Contains(p.employees(), after.CustomerID) { // whoever works on a step joins its group
		p.setEmployees(append(slices.Clone(p.employees()), after.CustomerID))
	}
	switch {
	case after.MarkDone == nil || *after.MarkDone:
		if p.Status != "done" {
			now := time.Now().UTC().Truncate(time.Millisecond)
			p.Status, p.WorkID, p.CompletedAt = "done", after.ID, &now
		}
	case p.WorkID == after.ID: // unticked on the work that finished it
		p.Status, p.WorkID, p.CompletedAt = "in-process", "", nil
	case p.Status != "done":
		p.Status = "in-process"
	}
	return a.saveProcesses(ctx, c, product, &next)
}

// releaseProcess undoes a work's hold on its step, when the work is deleted or now names another: a step the
// work finished, or one in process, goes back to in process while other works still name it, else to pending.
// A step finished by hand or by another work stays done.
func (a *App) releaseProcess(ctx context.Context, c *gin.Context, work Record) error {
	product, err := a.getRecord(ctx, tenant(c), "products", work.ProcessProduct)
	if errors.Is(err, mongo.ErrNoDocuments) {
		return nil
	} else if err != nil {
		return err
	}
	i := slices.IndexFunc(product.Processes, func(p Process) bool { return p.ID == work.ProcessID })
	if i < 0 || (product.Processes[i].Status == "done" && product.Processes[i].WorkID != work.ID) {
		return nil
	}
	others, err := a.col("works").CountDocuments(ctx, bson.M{"tid": tenant(c), "prc_id": work.ProcessID, "_id": bson.M{"$ne": work.ID}, "is_delete": bson.M{"$ne": true}})
	if err != nil {
		return err
	}
	next := product
	next.Processes = slices.Clone(product.Processes)
	p := &next.Processes[i]
	p.Status, p.WorkID, p.CompletedAt = map[bool]string{true: "in-process", false: "pending"}[others > 0], "", nil
	return a.saveProcesses(ctx, c, product, &next)
}

// postProcessCustomer posts or reverses the customer amount when a work is linked to a process step.
// dir is 1 for posting, -1 for reversing.
func (a *App) postProcessCustomer(ctx context.Context, c *gin.Context, r *Record, dir int64) (*PartyBalance, error) {
	if r == nil {
		return nil, nil
	}
	if dir < 0 {
		if r.ProcessCustomerID == "" || r.ProcessCustomerAmountPaise == 0 {
			return nil, nil
		}
		label := r.Code + " reversed · work"
		return a.postParty(ctx, c, "customers", r.ProcessCustomerID, label, r.Metal, -r.ProcessCustomerAmountPaise, 0)
	}

	if r.ProcessID == "" || r.ProcessProduct == "" {
		r.ProcessCustomerID = ""
		r.ProcessCustomerAmountPaise = 0
		return nil, nil
	}
	product, err := a.getRecord(ctx, tenant(c), "products", r.ProcessProduct)
	if err != nil {
		if errors.Is(err, mongo.ErrNoDocuments) {
			return nil, nil
		}
		return nil, err
	}
	i := slices.IndexFunc(product.Processes, func(p Process) bool { return p.ID == r.ProcessID })
	if i < 0 {
		return nil, nil
	}
	step := product.Processes[i]
	custID := step.CustomerID
	if custID == "" {
		custID = product.CustomerID
	}
	if custID == "" || custID == selfCustomer {
		r.ProcessCustomerID = ""
		r.ProcessCustomerAmountPaise = 0
		return nil, nil
	}

	var company Company
	if err := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tenant(c)}).Decode(&company); err != nil {
		return nil, err
	}

	grams, pieces := rateBasis(company, step.TemplateID)
	mg, pcs := workUnits(*r)
	var billed int64
	if !grams && !pieces {
		billed = step.RatePaise
	} else {
		if grams {
			v, err := perGram(mg, step.RatePaise)
			if err != nil {
				v = maxMoney
			}
			billed += v
		}
		if pieces {
			billed += pcs * step.PieceRate
		}
	}
	billed = min(billed, maxMoney)

	r.ProcessCustomerID = custID
	r.ProcessCustomerAmountPaise = billed
	if billed == 0 {
		return nil, nil
	}

	label := r.Code + " · " + cmp.Or(step.Name, "process")
	return a.postParty(ctx, c, "customers", custID, label, r.Metal, billed, 0)
}
