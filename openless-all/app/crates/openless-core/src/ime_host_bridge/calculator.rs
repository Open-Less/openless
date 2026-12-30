//! Bounded, exact local rational arithmetic. No float, evaluator, I/O or expression engine.
const MAX: usize = 128;
#[derive(Clone, Copy, Debug, PartialEq)]
struct Number(i128, i128);
impl Number {
    fn new(n: i128, d: i128) -> Option<Self> {
        if d == 0 {
            return None;
        }
        let (mut a, mut b) = (n.checked_abs()?, d.checked_abs()?);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let g = a.max(1);
        let sign = if d < 0 { -1 } else { 1 };
        Some(Self(
            n.checked_div(g)?.checked_mul(sign)?,
            d.checked_div(g)?.checked_mul(sign)?,
        ))
    }
    fn op(self, rhs: Self, op: u8) -> Option<Self> {
        let Self(a, b) = self;
        let Self(c, d) = rhs;
        match op {
            b'+' => Self::new(
                a.checked_mul(d)?.checked_add(c.checked_mul(b)?)?,
                b.checked_mul(d)?,
            ),
            b'-' => Self::new(
                a.checked_mul(d)?.checked_sub(c.checked_mul(b)?)?,
                b.checked_mul(d)?,
            ),
            b'*' => Self::new(a.checked_mul(c)?, b.checked_mul(d)?),
            b'/' => Self::new(a.checked_mul(d)?, b.checked_mul(c)?),
            _ => None,
        }
    }
    fn text(self) -> Option<String> {
        let Self(n, d) = self;
        if d == 1 {
            return Some(n.to_string());
        }
        let mut rest = d;
        for p in [2, 5] {
            while rest % p == 0 {
                rest /= p;
            }
        }
        // Non-terminating decimals remain exact fractions rather than silently rounding.
        if rest != 1 {
            return Some(format!("{n}/{d}"));
        }
        let mut r = n.checked_abs()? % d;
        let mut out = format!("{}{}.", if n < 0 { "-" } else { "" }, n.checked_abs()? / d);
        while r != 0 {
            r = r.checked_mul(10)?;
            out.push(char::from(b'0' + (r / d) as u8));
            r %= d;
            if out.len() > MAX {
                return None;
            }
        }
        Some(out)
    }
}
struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Parser<'_> {
    fn expression(&mut self, depth: usize, min: u8) -> Option<Number> {
        if depth > 16 {
            return None;
        }
        let mut lhs = match *self.bytes.get(self.at)? {
            b'+' | b'-' => {
                let sign = self.bytes[self.at];
                self.at += 1;
                let v = self.expression(depth + 1, 3)?;
                if sign == b'-' {
                    Number::new(v.0.checked_neg()?, v.1)?
                } else {
                    v
                }
            }
            b'(' => {
                self.at += 1;
                let v = self.expression(depth + 1, 0)?;
                if self.bytes.get(self.at) != Some(&b')') {
                    return None;
                }
                self.at += 1;
                v
            }
            _ => {
                let mut n = 0i128;
                let mut d = 1i128;
                let mut dot = false;
                let mut digits = 0;
                while let Some(&c) = self.bytes.get(self.at) {
                    if c == b'.' && !dot {
                        dot = true;
                        self.at += 1;
                        continue;
                    }
                    if !c.is_ascii_digit() {
                        break;
                    }
                    digits += 1;
                    n = n.checked_mul(10)?.checked_add((c - b'0') as i128)?;
                    if dot {
                        d = d.checked_mul(10)?;
                    }
                    self.at += 1;
                }
                if digits == 0 {
                    return None;
                }
                Number::new(n, d)?
            }
        };
        while let Some(&op) = self.bytes.get(self.at) {
            let precedence = match op {
                b'+' | b'-' => 1,
                b'*' | b'/' => 2,
                _ => break,
            };
            if precedence < min {
                break;
            }
            self.at += 1;
            let rhs = self.expression(depth + 1, precedence + 1)?;
            lhs = lhs.op(rhs, op)?;
        }
        Some(lhs)
    }
}
pub(super) fn calculate(input: &str) -> Option<String> {
    if input.len() > MAX || !input.ends_with('=') {
        return None;
    }
    let body = input.strip_suffix('=')?;
    let mut p = Parser {
        bytes: body.as_bytes(),
        at: 0,
    };
    let value = p.expression(0, 0)?;
    if p.at != body.len() {
        return None;
    }
    value.text()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact() {
        for (s, v) in [
            ("125*8=", "1000"),
            ("0.1+0.2=", "0.3"),
            ("(2+3)*4=", "20"),
            ("1/3=", "1/3"),
            ("-1/8=", "-0.125"),
            ("8/4/2=", "1"),
            ("1--2=", "3"),
        ] {
            assert_eq!(calculate(s).as_deref(), Some(v), "{s}");
        }
    }
    #[test]
    fn rejects() {
        for s in [
            "1/0=",
            "1/(2-2)=",
            "1..2=",
            "()=",
            "1+2",
            "1+2==",
            "alert(1)=",
            "2 3=",
            "999999999999999999999999999999999999999*99=",
        ] {
            assert_eq!(calculate(s), None, "{s}");
        }
        assert!(calculate(&format!("{}1{}=", "(".repeat(17), ")".repeat(17))).is_none());
        assert!(calculate(&format!("{}=", "1".repeat(129))).is_none());
    }
}
