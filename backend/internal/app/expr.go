package app

import (
	"fmt"
	"math"
	"strconv"
	"strings"
)

// The site builder's formula language (2026-11-26). A site's pricing rules (Site.Rules) are formulas over a product
// and the site's variables, such as `weight * rate * (touch + wastage) / 100 + making`. The server works them out
// itself for every product it sends and every order it takes, so a page can show a price but never set one.
// AnnexOne Desktop has the same language for its preview (src/ui/lib/site/expr.ts); keep the two alike.
//
//	values     numbers and "strings"; true is 1, false is 0
//	operators  + - * / %  == != < <= > >=  && || !  ( )   (+ joins strings)
//	functions  if(test, then, else)  min(a, b…)  max(a, b…)  round(x[, places])  floor(x)  ceil(x)  abs(x)
//
// A name the formula uses must be known: a product's, a variable's or an earlier rule's.

const maxExprLen, maxExprDepth = 1000, 40

type exprParser struct {
	src   string
	i     int
	depth int
	vars  map[string]any
	err   error
}

// evalExpr works out src with vars (each a float64 or a string).
func evalExpr(src string, vars map[string]any) (any, error) {
	if len(src) > maxExprLen {
		return nil, fmt.Errorf("a formula is up to %d characters", maxExprLen)
	}
	p := &exprParser{src: src, vars: vars}
	v := p.or()
	p.space()
	if p.err == nil && p.i < len(p.src) {
		p.fail("%q is not understood", p.src[p.i:])
	}
	return v, p.err
}

// exprNumber is evalExpr's answer as a number; a string answer is an error.
func exprNumber(src string, vars map[string]any) (float64, error) {
	v, err := evalExpr(src, vars)
	if err != nil {
		return 0, err
	}
	n, isNum := v.(float64)
	if !isNum || math.IsNaN(n) || math.IsInf(n, 0) {
		return 0, fmt.Errorf("the formula gives no number")
	}
	return n, nil
}

func (p *exprParser) fail(format string, args ...any) {
	if p.err == nil {
		p.err = fmt.Errorf(format, args...)
	}
}

func (p *exprParser) space() {
	for p.i < len(p.src) && strings.ContainsRune(" \t\r\n", rune(p.src[p.i])) {
		p.i++
	}
}

// eat takes op when it comes next.
func (p *exprParser) eat(op string) bool {
	p.space()
	if strings.HasPrefix(p.src[p.i:], op) {
		p.i += len(op)
		return true
	}
	return false
}

func truthy(v any) bool {
	switch x := v.(type) {
	case float64:
		return x != 0
	case string:
		return x != ""
	}
	return false
}

func boolNum(b bool) float64 {
	if b {
		return 1
	}
	return 0
}

func (p *exprParser) num(v any, op string) float64 {
	n, isNum := v.(float64)
	if !isNum {
		p.fail("%s needs numbers", op)
	}
	return n
}

func (p *exprParser) or() any {
	v := p.and()
	for p.err == nil && p.eat("||") {
		r := p.and()
		v = boolNum(truthy(v) || truthy(r))
	}
	return v
}

func (p *exprParser) and() any {
	v := p.cmp()
	for p.err == nil && p.eat("&&") {
		r := p.cmp()
		v = boolNum(truthy(v) && truthy(r))
	}
	return v
}

func (p *exprParser) cmp() any {
	v := p.add()
	for _, op := range []string{"==", "!=", "<=", ">=", "<", ">"} {
		if p.err != nil || !p.eat(op) {
			continue
		}
		r := p.add()
		ln, lnum := v.(float64)
		rn, rnum := r.(float64)
		if op == "==" || op == "!=" {
			same := lnum && rnum && ln == rn || !lnum && !rnum && fmt.Sprint(v) == fmt.Sprint(r)
			return boolNum(same == (op == "=="))
		}
		if !lnum || !rnum {
			p.fail("%s needs numbers", op)
			return 0.0
		}
		return boolNum(op == "<" && ln < rn || op == "<=" && ln <= rn || op == ">" && ln > rn || op == ">=" && ln >= rn)
	}
	return v
}

func (p *exprParser) add() any {
	v := p.mul()
	for p.err == nil {
		switch {
		case p.eat("+"):
			r := p.mul()
			ls, lstr := v.(string)
			rs, rstr := r.(string)
			if lstr || rstr {
				if !lstr {
					ls = exprText(v)
				}
				if !rstr {
					rs = exprText(r)
				}
				v = ls + rs
				continue
			}
			v = p.num(v, "+") + p.num(r, "+")
		case p.eat("-"):
			r := p.mul()
			v = p.num(v, "-") - p.num(r, "-")
		default:
			return v
		}
	}
	return v
}

func (p *exprParser) mul() any {
	v := p.unary()
	for p.err == nil {
		var op string
		for _, o := range []string{"*", "/", "%"} {
			if p.eat(o) {
				op = o
				break
			}
		}
		if op == "" {
			return v
		}
		l, r := p.num(v, op), p.num(p.unary(), op)
		switch {
		case op == "*":
			v = l * r
		case r == 0:
			p.fail("a formula divides by zero")
			return 0.0
		case op == "/":
			v = l / r
		default:
			v = math.Mod(l, r)
		}
	}
	return v
}

func (p *exprParser) unary() any {
	if p.depth++; p.depth > maxExprDepth {
		p.fail("a formula nests too deep")
		return 0.0
	}
	defer func() { p.depth-- }()
	switch {
	case p.eat("-"):
		return -p.num(p.unary(), "-")
	case p.eat("!"):
		return boolNum(!truthy(p.unary()))
	}
	return p.primary()
}

func (p *exprParser) primary() any {
	p.space()
	if p.err != nil || p.i >= len(p.src) {
		p.fail("a formula ends too soon")
		return 0.0
	}
	ch := p.src[p.i]
	switch {
	case ch == '(':
		p.i++
		v := p.or()
		if !p.eat(")") {
			p.fail("a ( is not closed")
		}
		return v
	case ch == '"' || ch == '\'':
		end := strings.IndexByte(p.src[p.i+1:], ch)
		if end < 0 {
			p.fail("a text in quotes is not closed")
			return ""
		}
		s := p.src[p.i+1 : p.i+1+end]
		p.i += end + 2
		return s
	case ch >= '0' && ch <= '9' || ch == '.':
		start := p.i
		for p.i < len(p.src) && (p.src[p.i] >= '0' && p.src[p.i] <= '9' || p.src[p.i] == '.') {
			p.i++
		}
		n, err := strconv.ParseFloat(p.src[start:p.i], 64)
		if err != nil {
			p.fail("%q is not a number", p.src[start:p.i])
		}
		return n
	case ch == '_' || ch >= 'a' && ch <= 'z' || ch >= 'A' && ch <= 'Z':
		start := p.i
		for p.i < len(p.src) && (p.src[p.i] == '_' || p.src[p.i] >= 'a' && p.src[p.i] <= 'z' || p.src[p.i] >= 'A' && p.src[p.i] <= 'Z' || p.src[p.i] >= '0' && p.src[p.i] <= '9') {
			p.i++
		}
		name := p.src[start:p.i]
		if p.eat("(") {
			return p.call(name)
		}
		switch name {
		case "true":
			return 1.0
		case "false":
			return 0.0
		}
		v, known := p.vars[name]
		if !known {
			p.fail("%s is not a product field, variable or earlier rule", name)
			return 0.0
		}
		return v
	}
	p.fail("%q is not understood", string(ch))
	return 0.0
}

func (p *exprParser) call(name string) any {
	var args []any
	if !p.eat(")") {
		for p.err == nil {
			args = append(args, p.or())
			if p.eat(")") {
				break
			}
			if !p.eat(",") {
				p.fail("%s( is not closed", name)
				return 0.0
			}
		}
	}
	if p.err != nil {
		return 0.0
	}
	need := func(lo, hi int) bool {
		if len(args) < lo || len(args) > hi {
			p.fail("%s takes %d to %d values", name, lo, hi)
			return false
		}
		return true
	}
	switch name {
	case "if":
		if !need(3, 3) {
			return 0.0
		}
		if truthy(args[0]) {
			return args[1]
		}
		return args[2]
	case "min", "max":
		if !need(1, 20) {
			return 0.0
		}
		best := p.num(args[0], name)
		for _, a := range args[1:] {
			if n := p.num(a, name); name == "min" && n < best || name == "max" && n > best {
				best = n
			}
		}
		return best
	case "round":
		if !need(1, 2) {
			return 0.0
		}
		scale := 1.0
		if len(args) == 2 {
			scale = math.Pow(10, math.Round(p.num(args[1], name)))
		}
		return math.Round(p.num(args[0], name)*scale) / scale
	case "floor", "ceil", "abs":
		if !need(1, 1) {
			return 0.0
		}
		return map[string]func(float64) float64{"floor": math.Floor, "ceil": math.Ceil, "abs": math.Abs}[name](p.num(args[0], name))
	}
	p.fail("%s() is not a function here", name)
	return 0.0
}

// exprText is a value as text: numbers without a needless .0.
func exprText(v any) string {
	if n, isNum := v.(float64); isNum {
		return strconv.FormatFloat(n, 'f', -1, 64)
	}
	return fmt.Sprint(v)
}
