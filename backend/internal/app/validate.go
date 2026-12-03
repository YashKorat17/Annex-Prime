package app

import (
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"reflect"
	"regexp"
	"strings"
	"unicode"

	"github.com/gin-gonic/gin"
)

// badBody answers a request body the API cannot read with what is wrong in a few words:
// "Invalid record: lines.weight must be a whole number".
func badBody(c *gin.Context, what string, err error) {
	var typeErr *json.UnmarshalTypeError
	var syntaxErr *json.SyntaxError
	var tooBig *http.MaxBytesError
	reason := "it could not be read"
	switch {
	case errors.As(err, &typeErr) && typeErr.Field != "":
		want := "a valid value"
		switch typeErr.Type.Kind() {
		case reflect.String:
			want = "text"
		case reflect.Bool:
			want = "true or false"
		case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64, reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64:
			want = "a whole number"
		case reflect.Float32, reflect.Float64:
			want = "a number"
		case reflect.Slice, reflect.Array:
			want = "a list"
		case reflect.Map, reflect.Struct:
			want = "an object"
		}
		// A path can hold a map key the sender chose, so a long one is cut short.
		field := typeErr.Field
		if len(field) > 60 {
			field = "a field"
		}
		reason = field + " must be " + want
	case errors.As(err, &tooBig):
		reason = "it is too large"
	case errors.Is(err, io.EOF):
		reason = "nothing was sent"
	case errors.As(err, &syntaxErr), errors.Is(err, io.ErrUnexpectedEOF):
		reason = "it is not valid JSON"
	}
	fail(c, 400, what+": "+reason)
}

var (
	phonePattern   = regexp.MustCompile(`^\+?[0-9(][0-9 ()-]{5,18}[0-9]$`)
	gstinPattern   = regexp.MustCompile(`^[0-9]{2}[A-Z]{5}[0-9]{4}[A-Z][1-9A-Z]Z[0-9A-Z]$`)
	panPattern     = regexp.MustCompile(`^[A-Z]{5}[0-9]{4}[A-Z]$`)
	pincodePattern = regexp.MustCompile(`^[1-9][0-9]{5}$`)
	hsnPattern     = regexp.MustCompile(`^[0-9]{4,8}$`)
)

// titleWords is how every name is stored: single spaces, each word starting with a capital letter
// while keeping any capitals typed ("silver payal" → "Silver Payal", "RK gold" → "RK Gold").
func titleWords(s string) string {
	words := strings.Fields(s)
	for i, w := range words {
		r := []rune(w)
		r[0] = unicode.ToUpper(r[0])
		words[i] = string(r)
	}
	return strings.Join(words, " ")
}

// groupPath tidies a group's place among groups: "shop/front counter" → "Shop / Front Counter", a group
// inside a group. Levels are held in the one name, so no group record exists and an empty group cannot.
func groupPath(s string) string {
	levels := []string{}
	for _, level := range strings.Split(s, "/") {
		if level = titleWords(level); level != "" {
			levels = append(levels, level)
		}
	}
	return strings.Join(levels, " / ")
}

// phoneRequired is the answer when a customer is saved without a phone number.
const phoneRequired = "Enter at least one phone number for the customer"

// validPhone accepts Indian and international numbers with spaces, dashes or brackets: 7–15 digits.
func validPhone(p string) bool {
	digits := 0
	for _, r := range p {
		if unicode.IsDigit(r) {
			digits++
		}
	}
	return phonePattern.MatchString(p) && digits >= 7 && digits <= 15
}
func validGSTIN(s string) bool { return s == "" || gstinPattern.MatchString(s) }
func validPAN(s string) bool   { return s == "" || panPattern.MatchString(s) }
func validHSN(s string) bool   { return s == "" || hsnPattern.MatchString(s) }

// indianStates are the states and union territories a business, customer or buyer is in, as the web app lists them
// (frontend/src/lib/types.ts, indianStates), written as titleWords writes them. A state is picked from this list.
var indianStates = []string{"Andhra Pradesh", "Arunachal Pradesh", "Assam", "Bihar", "Chhattisgarh", "Goa", "Gujarat", "Haryana", "Himachal Pradesh", "Jharkhand", "Karnataka", "Kerala",
	"Madhya Pradesh", "Maharashtra", "Manipur", "Meghalaya", "Mizoram", "Nagaland", "Odisha", "Punjab", "Rajasthan", "Sikkim", "Tamil Nadu", "Telangana", "Tripura", "Uttar Pradesh",
	"Uttarakhand", "West Bengal", "Andaman And Nicobar Islands", "Chandigarh", "Dadra And Nagar Haveli And Daman And Diu", "Delhi", "Jammu And Kashmir", "Ladakh", "Lakshadweep", "Puducherry"}

// stateOf is a state as the list writes it, matched without regard to case or extra spaces; ok is false for one not on it.
func stateOf(s string) (string, bool) {
	s = strings.Join(strings.Fields(s), " ")
	for _, x := range indianStates {
		if strings.EqualFold(x, s) {
			return x, true
		}
	}
	return s, false
}
