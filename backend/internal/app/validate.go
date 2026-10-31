package app

import (
	"regexp"
	"strings"
	"unicode"
)

var (
	phonePattern   = regexp.MustCompile(`^\+?[0-9(][0-9 ()-]{5,18}[0-9]$`)
	gstinPattern   = regexp.MustCompile(`^[0-9]{2}[A-Z]{5}[0-9]{4}[A-Z][1-9A-Z]Z[0-9A-Z]$`)
	panPattern     = regexp.MustCompile(`^[A-Z]{5}[0-9]{4}[A-Z]$`)
	pincodePattern = regexp.MustCompile(`^[1-9][0-9]{5}$`)
	hsnPattern     = regexp.MustCompile(`^[0-9]{4,8}$`)
)

// titleWords is how every name is stored: single spaces, each word with only its first letter
// capital ("SILVER payal" → "Silver Payal").
func titleWords(s string) string {
	words := strings.Fields(s)
	for i, w := range words {
		r := []rune(strings.ToLower(w))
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
func validGSTIN(s string) bool   { return s == "" || gstinPattern.MatchString(s) }
func validPAN(s string) bool     { return s == "" || panPattern.MatchString(s) }
func validPincode(s string) bool { return s == "" || pincodePattern.MatchString(s) }
func validHSN(s string) bool     { return s == "" || hsnPattern.MatchString(s) }
