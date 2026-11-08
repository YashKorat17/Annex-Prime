package app

import (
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
)

// Processes, as in Annex Enterprise: the company keeps a catalogue of making steps (process types, each
// optionally on a work template, with a usual price); a product gets steps from it, in order, each pending, in
// process or done, and each optionally made for a customer at a price (Enterprise's jobs). A work that names a
// product's step (Record.ProcessID) finishes it, or, when the step is split among workers, leaves it in process
// for the next work. Steps live on the product (Record.Processes).

var processStatuses = []string{"pending", "in-process", "done"}

// selfCustomer is the customer of a step the company makes for itself (its own work, for its own stock): no
// customer pays for it, so its rate is only what it is worth; the employee's rate is still paid.
const selfCustomer = "self"

// validRate checks a customer's or an employee's rate.
func validRate(v *int64) bool { return v == nil || (*v >= 0 && *v <= maxMoney) }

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
		if !validRate(&t.RatePaise) || !validRate(&t.EmployeeRatePaise) {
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

// processInput is what adding or changing a step sends. On a change, a field left out stays as it was.
// RatePaise is the customer's rate, EmployeeRatePaise the employee's.
type processInput struct {
	Name              string  `json:"name"`
	TemplateID        *string `json:"templateId"`
	CustomerID        *string `json:"customerId"`
	RatePaise         *int64  `json:"ratePaise"`
	EmployeeID        *string `json:"employeeId"`
	EmployeeRatePaise *int64  `json:"employeeRatePaise"`
	Status            string  `json:"status"`
}

// addProcess puts steps at the end of a product, in order: POST /records/products/:id/processes {steps: [{name,
// templateId, customerId, ratePaise, employeeId, employeeRatePaise}]}, from the catalogue or typed; a job of several
// steps for a customer goes in at once. A process type's template and usual rates come with a step from the
// catalogue that sends none; customerId makes the step for that customer (or "self", the company), employeeId
// gives it to that employee.
func (a *App) addProcess(c *gin.Context) {
	var in struct {
		Steps []processInput `json:"steps"`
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
		s := &in.Steps[i]
		if s.Name = titleWords(s.Name); len(s.Name) < 2 || len(s.Name) > 60 {
			fail(c, 400, "Pick a process type for each step")
			return
		}
		if !validRate(s.RatePaise) || !validRate(s.EmployeeRatePaise) {
			fail(c, 400, "The rates of "+s.Name+" are outside the supported range")
			return
		}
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
			p := Process{ID: uuid.NewString(), Code: processCode(*product), Name: s.Name, Status: "pending", CreatedAt: time.Now().UTC().Truncate(time.Millisecond)}
			if i := slices.IndexFunc(company.ProcessTypes, func(t ProcessType) bool { return strings.EqualFold(t.Name, s.Name) }); i >= 0 {
				p.TemplateID, p.RatePaise, p.EmpRate = company.ProcessTypes[i].TemplateID, company.ProcessTypes[i].RatePaise, company.ProcessTypes[i].EmployeeRatePaise
			}
			if s.TemplateID != nil {
				p.TemplateID = *s.TemplateID
			}
			if s.RatePaise != nil {
				p.RatePaise = *s.RatePaise
			}
			if s.CustomerID != nil {
				p.CustomerID = *s.CustomerID
			}
			if s.EmployeeRatePaise != nil {
				p.EmpRate = *s.EmployeeRatePaise
			}
			if s.EmployeeID != nil {
				p.EmployeeID = *s.EmployeeID
			}
			if e := templateOf(company, p.TemplateID, p.Name); e != nil {
				return e
			}
			if !checked[p.CustomerID] {
				if e := a.processCustomer(ctx, c, *product, p.CustomerID); e != nil {
					return e
				}
				checked[p.CustomerID] = true
			}
			if !checked["emp:"+p.EmployeeID] {
				if e := a.processEmployee(ctx, c, *product, p.EmployeeID); e != nil {
					return e
				}
				checked["emp:"+p.EmployeeID] = true
			}
			product.Processes = append(product.Processes, p)
		}
		return nil
	})
}

// updateProcess changes a step: PATCH /records/products/:id/processes/:pid {status, customerId, ratePaise,
// employeeId, employeeRatePaise, templateId}, each optional. Done stamps when; pending or in process reopens it, so the work that finished it no
// longer does.
func (a *App) updateProcess(c *gin.Context) {
	var in processInput
	if err := c.ShouldBindJSON(&in); err != nil || (in.Status != "" && !slices.Contains(processStatuses, in.Status)) {
		fail(c, 400, "Choose pending, in process or done")
		return
	}
	if in.Status == "" && in.CustomerID == nil && in.RatePaise == nil && in.EmployeeID == nil && in.EmployeeRatePaise == nil && in.TemplateID == nil {
		fail(c, 400, "Nothing to change")
		return
	}
	if !validRate(in.RatePaise) || !validRate(in.EmployeeRatePaise) {
		fail(c, 400, "The rates are outside the supported range")
		return
	}
	a.changeProcesses(c, "Process updated", func(ctx context.Context, product *Record) error {
		i := slices.IndexFunc(product.Processes, func(p Process) bool { return p.ID == c.Param("pid") })
		if i < 0 {
			return businessError("This process was removed; open the product again")
		}
		p := &product.Processes[i]
		if in.CustomerID != nil && *in.CustomerID != p.CustomerID {
			if e := a.processCustomer(ctx, c, *product, *in.CustomerID); e != nil {
				return e
			}
			p.CustomerID = *in.CustomerID
		}
		if in.EmployeeID != nil && *in.EmployeeID != p.EmployeeID {
			if e := a.processEmployee(ctx, c, *product, *in.EmployeeID); e != nil {
				return e
			}
			p.EmployeeID = *in.EmployeeID
		}
		if in.EmployeeRatePaise != nil {
			p.EmpRate = *in.EmployeeRatePaise
		}
		if in.TemplateID != nil && *in.TemplateID != p.TemplateID {
			var company Company
			if e := a.db.Collection("companies").FindOne(ctx, bson.M{"_id": tenant(c)}).Decode(&company); e != nil {
				return e
			}
			if e := templateOf(company, *in.TemplateID, p.Name); e != nil {
				return e
			}
			p.TemplateID = *in.TemplateID
		}
		if in.RatePaise != nil {
			p.RatePaise = *in.RatePaise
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
	p.EmployeeID = after.CustomerID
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
