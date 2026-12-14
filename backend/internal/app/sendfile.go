package app

import (
	"io"
	"log"
	"net/http"
	"os"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
)

// Sending a document's PDF: by email from the record (an invoice, a payment, an expense…), with the PDF the app drew
// attached, to up to five addresses; or in Messages to the business the party is on AnnexMart (chat.go), as a file
// the other business opens. The app draws the PDF as the print settings say, so what is sent is what prints.

const (
	maxSendPDF  = 20 << 20 // a bill's PDF is a few hundred kB; 20 MB leaves room for photos
	maxSendTo   = 5
	maxSendNote = 2000
)

// readPDF reads an uploaded PDF form file; problem says what is wrong with it.
func readPDF(c *gin.Context, field string) (data []byte, name, problem string) {
	header, err := c.FormFile(field)
	if err != nil {
		return nil, "", "Attach the PDF"
	}
	if header.Size < 5 || header.Size > maxSendPDF {
		return nil, "", "The PDF must be up to 20 MB"
	}
	f, err := header.Open()
	if err != nil {
		return nil, "", "The PDF could not be read"
	}
	defer f.Close()
	data, err = io.ReadAll(io.LimitReader(f, maxSendPDF+1))
	if err != nil || !strings.HasPrefix(string(data[:min(len(data), 5)]), "%PDF-") {
		return nil, "", "Only a PDF can be sent"
	}
	name = pdfFileName(header.Filename)
	return data, name, ""
}

// pdfFileName keeps a file's name to letters, digits, spaces, dots, hyphens and underscores, ending in .pdf.
func pdfFileName(name string) string {
	var b strings.Builder
	for _, r := range name {
		if r == '.' || r == '-' || r == '_' || r == ' ' || (r >= '0' && r <= '9') || (r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') {
			b.WriteRune(r)
		}
	}
	out := strings.TrimSpace(b.String())
	if len(out) > 100 {
		out = out[:100]
	}
	if out == "" || out == ".pdf" {
		out = "document.pdf"
	}
	if !strings.HasSuffix(strings.ToLower(out), ".pdf") {
		out += ".pdf"
	}
	return out
}

// emailRecord: POST /records/:kind/:id/email (multipart: to, note, file). The record must be the company's own.
func (a *App) emailRecord(c *gin.Context) {
	kind := c.Param("kind")
	if _, known := kinds[kind]; !known || !requireRead(c, kind) {
		if !known {
			fail(c, 404, "Unknown module")
		}
		return
	}
	ctx := c.Request.Context()
	r, err := a.getRecord(ctx, tenant(c), kind, c.Param("id"))
	if err != nil || r.IsDelete {
		fail(c, 404, "This record was deleted")
		return
	}
	to := []string{}
	for _, addr := range strings.Split(c.PostForm("to"), ",") {
		addr = strings.ToLower(strings.TrimSpace(addr))
		if addr == "" {
			continue
		}
		if !validEmail(addr) {
			fail(c, 400, "Enter valid email addresses, separated by commas")
			return
		}
		if !strings.Contains(strings.Join(to, ","), addr) {
			to = append(to, addr)
		}
	}
	if len(to) == 0 || len(to) > maxSendTo {
		fail(c, 400, "Enter 1 to 5 email addresses")
		return
	}
	note := strings.TrimSpace(c.PostForm("note"))
	if utf8.RuneCountInString(note) > maxSendNote {
		fail(c, 400, "A message is at most 2,000 characters")
		return
	}
	data, name, problem := readPDF(c, "file")
	if problem != "" {
		fail(c, 400, problem)
		return
	}
	var company Company
	if err = a.readCompany(ctx, tenant(c), &company); err != nil {
		dbError(c, err)
		return
	}
	business := strings.Join(strings.Fields(company.Name), " ")
	what := labelOf(r)
	subject := business + " · " + what + " " + r.Code
	body := strings.TrimSpace(note)
	if body != "" {
		body += "\r\n\r\n"
	}
	body += "Please find " + strings.ToLower(what) + " " + r.Code + " from " + business + " attached as a PDF.\r\n"
	if company.Phone != "" || company.Email != "" {
		body += "\r\n" + strings.Join(cleanList([]string{business, company.Phone, company.Email}), " · ") + "\r\n"
	}
	body += "\r\nSent with AnnexOne."
	sent := []string{}
	for _, addr := range to {
		if e := a.sendMailFile(addr, subject, body, name, "application/pdf", data); e != nil {
			log.Printf("record email to %s failed: %v", addr, e)
			continue
		}
		sent = append(sent, addr)
	}
	if len(sent) == 0 {
		fail(c, 502, "The email could not be sent; try again in a while")
		return
	}
	_ = a.auditChange(ctx, c, "emailed "+strings.ToLower(what), kind, r.ID, r.Code+" to "+strings.Join(sent, ", "), nil, nil)
	ok(c, 200, "Emailed "+r.Code+" to "+strings.Join(sent, ", "), nil)
}

// sendChatFile: POST /chat/with/:tid/file (multipart: file, text, replyTo): a PDF in a conversation.
func (a *App) sendChatFile(c *gin.Context) {
	if !canChat(actor(c).Role) {
		fail(c, 403, "Your role does not allow this action")
		return
	}
	text := strings.TrimSpace(c.PostForm("text"))
	if utf8.RuneCountInString(text) > maxChatText {
		fail(c, 400, "A message is at most 4,000 characters")
		return
	}
	data, name, problem := readPDF(c, "file")
	if problem != "" {
		fail(c, 400, problem)
		return
	}
	ch, other, found := a.chatWith(c, true)
	if !found || !a.replyOK(c, ch, c.PostForm("replyTo")) {
		return
	}
	me, u, now := tenant(c), actor(c), time.Now().UTC().Truncate(time.Millisecond)
	m := ChatMessage{ID: uuid.NewString(), Chat: ch.ID, From: me, By: u.ID, ByName: u.Name, Kind: "file", At: now, Reply: c.PostForm("replyTo"), FileName: name}
	rel := uploadRel(me, "chat", m.ID, ".pdf", now)
	if err := writeFile(a.uploadPath(rel), strings.NewReader(string(data))); err != nil {
		log.Printf("chat: storing a file failed: %v", err)
		fail(c, 500, "The file could not be sent")
		return
	}
	m.Media = &PostMedia{Type: "application/pdf", Path: rel, Size: int64(len(data))}
	var err error
	if m.Sealed, err = a.seal(m.ID, text); err != nil {
		_ = os.Remove(a.uploadPath(rel))
		fail(c, 500, "The message could not be sent")
		return
	}
	if !a.newMessage(c, ch, other, m) {
		a.dropChatFiles(m)
		return
	}
	out, err := a.shownMessages(c.Request.Context(), me, []ChatMessage{m})
	if err != nil {
		dbError(c, err)
		return
	}
	ok(c, 201, "Sent "+name, out[0])
}

// serveChatFile sends a message's PDF, named, to open in the browser.
func serveChatFile(c *gin.Context, m ChatMessage, f *os.File) {
	c.Header("Content-Type", "application/pdf")
	c.Header("Content-Disposition", `inline; filename="`+pdfFileName(m.FileName)+`"`)
	c.Header("Cache-Control", "private, max-age=86400")
	http.ServeContent(c.Writer, c.Request, "", m.At, f)
}
