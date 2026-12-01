//! A closed expression grammar; no interpreter, arbitrary names or execution.
use crate::Result;

const UNSUPPORTED: &str =
    "Unsupported formula element; use A, B, arithmetic, comparisons, abs, sqrt, log, min, max";
const SYNTAX: &str = "Invalid formula syntax";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Num(f64),
    A,
    B,
    Plus,
    Minus,
    Mul,
    Div,
    Lp,
    Rp,
    Comma,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Abs,
    Sqrt,
    Log,
    Min,
    Max,
    End,
}

#[derive(Debug)]
enum Expr {
    Num(f64),
    A,
    B,
    Unary(Token, Box<Expr>),
    Binary(Token, Box<Expr>, Box<Expr>),
}

pub(super) struct Formula {
    root: Expr,
    pub(super) uses_b: bool,
}

fn lex(s: &str) -> Result<Vec<Token>> {
    let s = s.as_bytes();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < s.len() {
        let c = s[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || c == b'.' {
            let start = i;
            if c == b'0'
                && i + 1 < s.len()
                && matches!(s[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
            {
                let radix = match s[i + 1].to_ascii_lowercase() {
                    b'x' => 16,
                    b'b' => 2,
                    _ => 8,
                };
                i += 2;
                let digits = i;
                while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'_') {
                    i += 1;
                }
                let t = std::str::from_utf8(&s[digits..i])?.replace('_', "");
                let n = u64::from_str_radix(&t, radix).map_err(|_| SYNTAX)? as f64;
                if n > 1e9 {
                    return Err(UNSUPPORTED.into());
                }
                tokens.push(Token::Num(n));
                continue;
            }
            while i < s.len() && (s[i].is_ascii_digit() || s[i] == b'_') {
                i += 1;
            }
            if i < s.len() && s[i] == b'.' {
                i += 1;
                while i < s.len() && (s[i].is_ascii_digit() || s[i] == b'_') {
                    i += 1;
                }
            }
            if i < s.len() && matches!(s[i], b'e' | b'E') {
                i += 1;
                if i < s.len() && matches!(s[i], b'+' | b'-') {
                    i += 1;
                }
                while i < s.len() && (s[i].is_ascii_digit() || s[i] == b'_') {
                    i += 1;
                }
            }
            let t = std::str::from_utf8(&s[start..i])?;
            let n = t.replace('_', "").parse::<f64>().map_err(|_| SYNTAX)?;
            if !n.is_finite() || n.abs() > 1e9 {
                return Err(UNSUPPORTED.into());
            }
            tokens.push(Token::Num(n));
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            i += 1;
            while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'_') {
                i += 1;
            }
            tokens.push(match &s[start..i] {
                b"A" => Token::A,
                b"B" => Token::B,
                b"abs" => Token::Abs,
                b"sqrt" => Token::Sqrt,
                b"log" => Token::Log,
                b"min" => Token::Min,
                b"max" => Token::Max,
                _ => return Err(UNSUPPORTED.into()),
            });
            continue;
        }
        let next = s.get(i + 1).copied();
        let (t, n) = match (c, next) {
            (b'*', Some(b'*')) | (b'/', Some(b'/')) => return Err(UNSUPPORTED.into()),
            (b'<', Some(b'=')) => (Token::Le, 2),
            (b'>', Some(b'=')) => (Token::Ge, 2),
            (b'=', Some(b'=')) => (Token::Eq, 2),
            (b'!', Some(b'=')) => (Token::Ne, 2),
            (b'+', _) => (Token::Plus, 1),
            (b'-', _) => (Token::Minus, 1),
            (b'*', _) => (Token::Mul, 1),
            (b'/', _) => (Token::Div, 1),
            (b'(', _) => (Token::Lp, 1),
            (b')', _) => (Token::Rp, 1),
            (b',', _) => (Token::Comma, 1),
            (b'<', _) => (Token::Lt, 1),
            (b'>', _) => (Token::Gt, 1),
            _ => return Err(UNSUPPORTED.into()),
        };
        tokens.push(t);
        i += n;
    }
    tokens.push(Token::End);
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    nodes: usize,
    a: bool,
    b: bool,
}
impl Parser {
    fn peek(&self) -> Token {
        self.tokens[self.at]
    }
    fn take(&mut self) -> Token {
        let t = self.peek();
        if t != Token::End {
            self.at += 1;
        }
        t
    }
    fn eat(&mut self, t: Token) -> Result<()> {
        if self.take() == t {
            Ok(())
        } else {
            Err(SYNTAX.into())
        }
    }
    fn node(&mut self, n: usize) -> Result<()> {
        self.nodes += n;
        if self.nodes > 64 {
            Err("Formula too complex".into())
        } else {
            Ok(())
        }
    }
    fn comparison(&mut self) -> Result<Expr> {
        let left = self.sum()?;
        if matches!(
            self.peek(),
            Token::Lt | Token::Le | Token::Gt | Token::Ge | Token::Eq | Token::Ne
        ) {
            let op = self.take();
            let right = self.sum()?;
            self.node(2)?;
            if matches!(
                self.peek(),
                Token::Lt | Token::Le | Token::Gt | Token::Ge | Token::Eq | Token::Ne
            ) {
                return Err(UNSUPPORTED.into());
            }
            Ok(Expr::Binary(op, Box::new(left), Box::new(right)))
        } else {
            Ok(left)
        }
    }
    fn sum(&mut self) -> Result<Expr> {
        let mut e = self.product()?;
        while matches!(self.peek(), Token::Plus | Token::Minus) {
            let op = self.take();
            let r = self.product()?;
            self.node(2)?;
            e = Expr::Binary(op, Box::new(e), Box::new(r));
        }
        Ok(e)
    }
    fn product(&mut self) -> Result<Expr> {
        let mut e = self.atom()?;
        while matches!(self.peek(), Token::Mul | Token::Div) {
            let op = self.take();
            let r = self.atom()?;
            self.node(2)?;
            e = Expr::Binary(op, Box::new(e), Box::new(r));
        }
        Ok(e)
    }
    fn atom(&mut self) -> Result<Expr> {
        let t = self.take();
        match t {
            Token::Num(n) => {
                self.node(1)?;
                Ok(Expr::Num(n))
            }
            Token::A => {
                self.a = true;
                self.node(2)?;
                Ok(Expr::A)
            }
            Token::B => {
                self.b = true;
                self.node(2)?;
                Ok(Expr::B)
            }
            Token::Plus | Token::Minus => {
                self.node(2)?;
                Ok(Expr::Unary(t, Box::new(self.atom()?)))
            }
            Token::Lp => {
                let e = self.comparison()?;
                self.eat(Token::Rp)?;
                Ok(e)
            }
            Token::Abs | Token::Sqrt | Token::Log | Token::Min | Token::Max => {
                self.node(3)?;
                self.eat(Token::Lp)?;
                let a = self.comparison()?;
                let e = if matches!(t, Token::Min | Token::Max) {
                    self.eat(Token::Comma)?;
                    let b = self.comparison()?;
                    Expr::Binary(t, Box::new(a), Box::new(b))
                } else {
                    Expr::Unary(t, Box::new(a))
                };
                if self.peek() == Token::Comma {
                    self.take();
                }
                self.eat(Token::Rp)?;
                Ok(e)
            }
            _ => Err(SYNTAX.into()),
        }
    }
}

impl Expr {
    fn eval(&self, a: f64, b: f64) -> f64 {
        use Token::*;
        let clean = |v: f64| if v.is_finite() { v } else { f64::NAN };
        match self {
            Expr::Num(n) => *n,
            Expr::A => a,
            Expr::B => b,
            Expr::Unary(t, x) => {
                let x = x.eval(a, b);
                match t {
                    Plus => x,
                    Minus => -x,
                    Abs => clean(x.abs()),
                    Sqrt => clean(x.sqrt()),
                    Log => clean(x.ln()),
                    _ => f64::NAN,
                }
            }
            Expr::Binary(t, x, y) => {
                let (x, y) = (x.eval(a, b), y.eval(a, b));
                if !x.is_finite() || !y.is_finite() {
                    return f64::NAN;
                }
                match t {
                    Plus => clean(x + y),
                    Minus => clean(x - y),
                    Mul => clean(x * y),
                    Div => clean(x / y),
                    Min => x.min(y),
                    Max => x.max(y),
                    Lt => (x < y) as u8 as f64,
                    Le => (x <= y) as u8 as f64,
                    Gt => (x > y) as u8 as f64,
                    Ge => (x >= y) as u8 as f64,
                    Eq => (x == y) as u8 as f64,
                    Ne => (x != y) as u8 as f64,
                    _ => f64::NAN,
                }
            }
        }
    }
}
impl Formula {
    pub(super) fn compile(s: &str) -> Result<Self> {
        if !(1..=200).contains(&s.chars().count()) {
            return Err("Formula must be 1–200 characters".into());
        }
        let mut p = Parser {
            tokens: lex(s)?,
            at: 0,
            nodes: 1,
            a: false,
            b: false,
        };
        let root = p.comparison()?;
        if p.peek() != Token::End {
            return Err(SYNTAX.into());
        }
        if !p.a {
            return Err("Formula must reference A".into());
        }
        Ok(Self { root, uses_b: p.b })
    }
    pub(super) fn eval(&self, a: f64, b: f64) -> f64 {
        self.root.eval(a, b)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expressions() {
        for (s, a, b, expected) in [
            ("(B-A)*2", 1., 5., 8.),
            ("A>8", 9., 0., 1.),
            ("sqrt(abs(A))+max(B,2)", -9., 4., 7.),
            ("A/2+1", 6., 0., 4.),
            ("A+0x10", 1., 0., 17.),
        ] {
            assert_eq!(Formula::compile(s).unwrap().eval(a, b), expected);
        }
    }
    #[test]
    fn closed_grammar() {
        for s in [
            "__import__('os')",
            "A.__class__",
            "A[0]",
            "A**2",
            "A//2",
            "A<2<3",
            "B+1",
            "A+",
            "A;B",
            "A+1e999",
        ] {
            assert!(Formula::compile(s).is_err(), "{s}");
        }
        assert!(Formula::compile("A/0").unwrap().eval(1., 0.).is_nan());
    }
}
