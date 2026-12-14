package app

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"log"
	"math/big"
	"mime"
	"net"
	"net/smtp"
	"strings"
	"time"

	"github.com/gin-gonic/gin"
	"github.com/google/uuid"
	"github.com/redis/go-redis/v9"
	"go.mongodb.org/mongo-driver/v2/bson"
)

const (
	otpTTL      = 10 * time.Minute
	otpWait     = time.Minute
	otpAttempts = 5
	// Five tries per code: a cap on codes is what keeps guessing a reset code from working in the end.
	otpDaily = 10
)

// errMailLogin means the mail server refused this server's own account, so the person's address is not at fault.
var errMailLogin = errors.New("the mail server refused the login")

var checkOTPScript = redis.NewScript(`
local h = redis.call('HGET', KEYS[1], 'hash')
if not h or h == '' then
    return -1
end
local tries = redis.call('HINCRBY', KEYS[1], 'tries', 1)
local maxTries = tonumber(ARGV[2])
if tries > maxTries then
    redis.call('DEL', KEYS[1])
    return -2
end
if ARGV[1] ~= '' and h == ARGV[1] then
    redis.call('DEL', KEYS[1])
    return 0
end
if tries >= maxTries then
    redis.call('DEL', KEYS[1])
    return -2
end
return 1
`)

func otpKey(purpose, email string) string {
	sum := sha256.Sum256([]byte(email))
	return "annexprime:otp:" + purpose + ":" + hex.EncodeToString(sum[:])
}
func otpHash(purpose, email, code string) string {
	sum := sha256.Sum256([]byte(purpose + "\x00" + email + "\x00" + code))
	return hex.EncodeToString(sum[:])
}

// sendOTP emails a 6-digit code for sign-up ("register") or a password reset ("reset").
// A reset code goes only to an existing account, but the reply is the same either way.
func (a *App) sendOTP(c *gin.Context) {
	var in struct {
		Email    string `json:"email"`
		Login    string `json:"login"`
		Purpose  string `json:"purpose"`
		Username string `json:"username"`
		Slug     string `json:"slug"`
		GSTIN    string `json:"gstin"`
	}
	email := ""
	login := ""
	if c.ShouldBindJSON(&in) == nil {
		email = strings.ToLower(strings.TrimSpace(in.Email))
		login = strings.ToLower(strings.TrimSpace(in.Login))
	}
	ctx := c.Request.Context()
	if in.Purpose == "reset" {
		target := cmpOr(email, login)
		if target == "" {
			fail(c, 400, "Enter your email or username")
			return
		}
		if !validEmail(target) {
			if strings.Contains(target, "@") || !usernamePattern.MatchString(target) {
				fail(c, 400, "Enter a valid email or username")
				return
			}
			// Username provided: resolve the owner's email silently if present; preserve non-enumerating reply otherwise.
			// The reply names the username, never the email behind it: anyone may type a username here, and the
			// account's address is not theirs to learn.
			// The wait between codes is counted on the username itself, before it is looked up, so asking twice answers
			// alike whether or not an account has it; the email's own limits then answer nothing back.
			if fresh, err := a.redis.SetNX(ctx, otpKey("reset-name", target)+":wait", 1, otpWait).Result(); err != nil {
				fail(c, 503, "Verification service unavailable; try again")
				return
			} else if !fresh {
				fail(c, 429, "Wait a minute before asking for another code")
				return
			}
			if u, _, _, err := a.findLoginTarget(ctx, target); err == nil && u.Email != "" {
				if _, err := a.newCode(ctx, in.Purpose, u.Email); err != nil {
					log.Printf("reset code for a username: %v", err)
				}
			}
			ok(c, 200, "If an account uses "+target+", we sent a 6-digit code to its email. It expires in 10 minutes.", nil)
			return
		} else {
			email = target
		}
		a.mailCode(c, in.Purpose, email)
		return
	}
	if !validEmail(email) || in.Purpose != "register" {
		fail(c, 400, "Enter a valid email")
		return
	}
	if in.Purpose == "register" {
		if words, err := a.taken(ctx, strings.ToLower(strings.TrimSpace(in.Username)), strings.ToLower(strings.TrimSpace(in.Slug)), strings.ToUpper(strings.TrimSpace(in.GSTIN))); err != nil {
			dbError(c, err)
			return
		} else if words != "" {
			fail(c, 409, words)
			return
		}
	}
	a.mailCode(c, in.Purpose, email)
}

// codeDigits is how long a purpose's code is: the master console's sign-in takes 10 digits, every other code 6.
func codeDigits(purpose string) int {
	if purpose == "master" {
		return 10
	}
	return 6
}

// codeError is why a code could not be sent, with the status the API answers.
type codeError struct {
	status int
	msg    string
}

func (e *codeError) Error() string { return e.msg }

// mailCode emails a code for purpose ("register", "reset", "main" for a main device, "delete" for deleting an
// account, "password" for changing it signed in, "master" for signing in to the master console) and says so.
func (a *App) mailCode(c *gin.Context, purpose, email string) {
	sent, err := a.newCode(c.Request.Context(), purpose, email)
	var ce *codeError
	if errors.As(err, &ce) {
		fail(c, ce.status, ce.msg)
		return
	}
	ok(c, 200, sent, nil)
}

// newCode makes and emails a code for purpose (codeDigits long) and returns what to tell the person.
func (a *App) newCode(ctx context.Context, purpose, email string) (string, error) {
	key := otpKey(purpose, email)
	digits := codeDigits(purpose)
	// Limits come before the account check, so asking twice answers alike for every address and tells no one who has an account.
	if fresh, err := a.redis.SetNX(ctx, key+":wait", 1, otpWait).Result(); err != nil {
		return "", &codeError{503, "Verification service unavailable; try again"}
	} else if !fresh {
		return "", &codeError{429, "Wait a minute before asking for another code"}
	}
	if used, err := a.bump(ctx, key+":day", 24*time.Hour); err != nil {
		return "", &codeError{503, "Verification service unavailable; try again"}
	} else if used > otpDaily {
		return "", &codeError{429, "Too many codes for this email today. Try again tomorrow."}
	}
	sent := fmt.Sprintf("We sent a %d-digit code to %s. It expires in 10 minutes.", digits, email)
	if purpose == "master" {
		sent = fmt.Sprintf("We sent a %d-digit code to %s. It expires in 10 minutes.", digits, maskEmail(email))
	}
	if purpose == "reset" {
		sent = "If an account uses " + email + ", we sent it a 6-digit code. It expires in 10 minutes."
		if n, err := a.db.Collection("users").CountDocuments(ctx, bson.M{"email": email, "active": true}); err != nil || n == 0 {
			return sent, nil
		}
	}
	limit := new(big.Int).Exp(big.NewInt(10), big.NewInt(int64(digits)), nil)
	n, err := rand.Int(rand.Reader, limit)
	if err != nil {
		return "", &codeError{500, "Could not create a code"}
	}
	code := fmt.Sprintf("%0*d", digits, n.Int64())
	pipe := a.redis.TxPipeline()
	pipe.Del(ctx, key)
	pipe.HSet(ctx, key, "hash", otpHash(purpose, email, code), "tries", 0)
	pipe.Expire(ctx, key, otpTTL)
	if _, err = pipe.Exec(ctx); err != nil {
		return "", &codeError{503, "Verification service unavailable; try again"}
	}
	what := map[string]string{"register": "create your AnnexOne company", "reset": "reset your AnnexOne password", "main": "make a device your main AnnexOne device, the one that signs out your others", "delete": "delete your AnnexOne account", "password": "change your AnnexOne password", "master": "sign in to the AnnexOne master console"}[purpose]
	if purpose == "firm-new" { // firms.go: registering another company on the account
		what = "register another company on your AnnexOne account"
	}
	if strings.HasPrefix(purpose, "firm-delete:") { // firms.go: one company of the account, for good
		what = "delete a company and all its data from your AnnexOne account"
	}
	subject, text := "Your AnnexOne code: "+code, "Your code to "+what+" is "+code+".\r\n\r\nIt expires in 10 minutes. If you did not ask for it, ignore this email.\r\n"
	if purpose == "master" {
		// The subject stays without the code: a lock screen showing it would hand the console to whoever holds the phone.
		subject = "Your AnnexOne master console sign-in code"
		text += "\r\nIf this was not you, change your password at once: the password was right.\r\n"
	}
	// Every code answers at once and is mailed in the background, so the page never waits for the mail server
	// (which would also show a reset's address has an account). A failed email frees the minute's wait, so asking
	// again works at once; the person sees only that no code came.
	a.spawn("code email", func() {
		if err := a.mail(email, subject, text); err != nil {
			log.Printf("verification email to %s failed: %v", email, err)
			delCtx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
			defer cancel()
			_ = a.redis.Del(delCtx, key, key+":wait").Err()
		}
	})
	return sent, nil
}

// maskEmail shows enough of an address to recognise it: y****7@gmail.com.
func maskEmail(email string) string {
	at := strings.LastIndex(email, "@")
	if at < 1 {
		return email
	}
	name := email[:at]
	if len(name) <= 2 {
		return name[:1] + "****" + email[at:]
	}
	return name[:1] + "****" + name[len(name)-1:] + email[at:]
}

// checkOTP accepts a code once; five wrong tries cancel it.
func (a *App) checkOTP(ctx context.Context, purpose, email, code string) error {
	trimmed := strings.TrimSpace(code)
	expectedHash := ""
	if len(trimmed) == codeDigits(purpose) {
		expectedHash = otpHash(purpose, email, trimmed)
	}
	key := otpKey(purpose, email)
	res, err := checkOTPScript.Run(ctx, a.redis, []string{key}, expectedHash, otpAttempts).Int64()
	if err != nil {
		return err
	}
	switch res {
	case 0:
		return nil
	case -1:
		return businessError("The code has expired; ask for a new one")
	case -2:
		return businessError("Too many wrong codes; ask for a new one")
	default:
		return businessError("The code is incorrect")
	}
}

// sendMail sends plain text over SMTP: STARTTLS on 587, TLS on 465. Without SMTP_HOST
// (development only; production refuses to start) the message is printed in the API terminal.
func (a *App) sendMail(to, subject, body string) error {
	return a.deliverMail(to, subject, "Content-Type: text/plain; charset=UTF-8\r\n\r\n"+body)
}

// sendMailFile sends plain text with one file attached (a bill's PDF), as multipart/mixed.
func (a *App) sendMailFile(to, subject, body, name, kind string, data []byte) error {
	boundary := "annexone-" + strings.ReplaceAll(uuid.NewString(), "-", "")
	enc := base64.StdEncoding.EncodeToString(data)
	var b strings.Builder
	b.WriteString("Content-Type: multipart/mixed; boundary=\"" + boundary + "\"\r\n\r\n")
	b.WriteString("--" + boundary + "\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n" + body + "\r\n")
	b.WriteString("--" + boundary + "\r\nContent-Type: " + kind + "; name=\"" + name + "\"\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"" + name + "\"\r\n\r\n")
	for len(enc) > 76 {
		b.WriteString(enc[:76] + "\r\n")
		enc = enc[76:]
	}
	b.WriteString(enc + "\r\n--" + boundary + "--\r\n")
	return a.deliverMail(to, subject, b.String())
}

// deliverMail sends one message whose content headers and body are given.
func (a *App) deliverMail(to, subject, content string) error {
	cfg := a.cfg
	if cfg.SMTPHost == "" {
		log.Printf("SMTP is not configured; email to %s: %s", to, subject)
		return nil
	}
	addr := net.JoinHostPort(cfg.SMTPHost, cfg.SMTPPort)
	tlsConfig := &tls.Config{ServerName: cfg.SMTPHost, MinVersion: tls.VersionTLS12}
	var conn net.Conn
	var err error
	dialer := &net.Dialer{Timeout: 10 * time.Second}
	if cfg.SMTPPort == "465" {
		conn, err = tls.DialWithDialer(dialer, "tcp", addr, tlsConfig)
	} else {
		conn, err = dialer.Dial("tcp", addr)
	}
	if err != nil {
		return err
	}
	_ = conn.SetDeadline(time.Now().Add(20 * time.Second))
	client, err := smtp.NewClient(conn, cfg.SMTPHost)
	if err != nil {
		conn.Close()
		return err
	}
	defer client.Close()
	if ok, _ := client.Extension("STARTTLS"); ok && cfg.SMTPPort != "465" {
		if err = client.StartTLS(tlsConfig); err != nil {
			return err
		}
	}
	if cfg.SMTPUser != "" {
		if err = client.Auth(smtp.PlainAuth("", cfg.SMTPUser, cfg.SMTPPassword, cfg.SMTPHost)); err != nil {
			return fmt.Errorf("%w: %v", errMailLogin, err)
		}
	}
	if err = client.Mail(cfg.SMTPFrom); err != nil {
		return err
	}
	if err = client.Rcpt(to); err != nil {
		return err
	}
	w, err := client.Data()
	if err != nil {
		return err
	}
	// to is a validated address and subject is ours, so no header can be injected.
	msg := "From: AnnexOne <" + cfg.SMTPFrom + ">\r\nTo: " + to + "\r\nSubject: " + mime.QEncoding.Encode("utf-8", subject) + "\r\nDate: " + time.Now().Format(time.RFC1123Z) + "\r\nMIME-Version: 1.0\r\n" + content
	if _, err = w.Write([]byte(msg)); err != nil {
		return err
	}
	if err = w.Close(); err != nil {
		return err
	}
	return client.Quit()
}
