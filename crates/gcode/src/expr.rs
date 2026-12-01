// SPDX-License-Identifier: AGPL-3.0-or-later
//! Custom macro values and expressions: `#101`, `[#1+SIN[30.]]`, `EQ`.

use std::collections::BTreeMap;

use cndt_geom::trig::sin_cos_degrees;

/// How deeply brackets may nest.
const DEPTH: u32 = 40;

/// What a variable or an expression holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Value {
    /// Never set (`#0`): the address it would feed is left out.
    Null,
    /// A number.
    Num(f64),
    /// Only the machine knows it.
    Unknown,
}

/// The variables a program can see.
#[derive(Debug, Default)]
pub(crate) struct Variables {
    /// `#1` to `#33` of the running program or macro.
    pub locals: BTreeMap<u32, Value>,
    /// `#100` to `#999` set during this run.
    pub commons: BTreeMap<u32, Value>,
}

impl Variables {
    pub fn get(&self, number: u32) -> Value {
        match number {
            0 => Value::Null,
            1..=33 => self.locals.get(&number).copied().unwrap_or(Value::Null),
            // Common variables not set here hold whatever the machine holds;
            // system variables are the machine's own.
            _ => self.commons.get(&number).copied().unwrap_or(Value::Unknown),
        }
    }

    pub fn set(&mut self, number: u32, value: Value) {
        match number {
            1..=33 => {
                self.locals.insert(number, value);
            }
            100..=999 => {
                self.commons.insert(number, value);
            }
            _ => {}
        }
    }
}

/// A variable's number from the value that names it.
pub(crate) fn number_of(value: f64) -> Option<u32> {
    let rounded = value.round();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    ((0.0..=1.0e8).contains(&rounded) && (value - rounded).abs() < 1e-6).then_some(rounded as u32)
}

/// Reads values and expressions from code with no spaces, upper case.
pub(crate) struct Reader<'code, 'vars> {
    pub rest: &'code str,
    variables: &'vars Variables,
    depth: u32,
}

/// Why an expression could not be worked out: a message for the person.
pub(crate) type Failure = &'static str;

const UNREADABLE: Failure = "a block that could not be read";

impl<'code, 'vars> Reader<'code, 'vars> {
    pub fn new(rest: &'code str, variables: &'vars Variables) -> Self {
        Self {
            rest,
            variables,
            depth: 0,
        }
    }

    pub fn take(&mut self, token: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    /// What may follow an address letter: a number, a variable or a
    /// bracketed expression, with an optional sign.
    pub fn word(&mut self) -> Result<Value, Failure> {
        self.depth += 1;
        if self.depth > DEPTH {
            return Err("an expression nested too deeply");
        }
        let value = if self.take("-") {
            map(self.word()?, |v| -v)
        } else if self.take("+") {
            self.word()?
        } else if self.take("#") {
            match self.word()? {
                Value::Num(n) => self.variables.get(number_of(n).ok_or(UNREADABLE)?),
                _ => Value::Unknown,
            }
        } else if self.rest.starts_with('[') {
            self.bracket()?
        } else {
            let length = self
                .rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(self.rest.len());
            let (number, rest) = self.rest.split_at(length);
            let value: f64 = number.parse().map_err(|_| UNREADABLE)?;
            if !value.is_finite() {
                return Err(UNREADABLE);
            }
            self.rest = rest;
            Value::Num(value)
        };
        self.depth -= 1;
        Ok(value)
    }

    /// `[ ... ]`, which may hold one comparison.
    pub fn bracket(&mut self) -> Result<Value, Failure> {
        if !self.take("[") {
            return Err(UNREADABLE);
        }
        let value = self.comparison()?;
        if !self.take("]") {
            return Err(UNREADABLE);
        }
        Ok(value)
    }

    pub fn comparison(&mut self) -> Result<Value, Failure> {
        let left = self.sum()?;
        for op in ["EQ", "NE", "GE", "GT", "LE", "LT"] {
            if self.take(op) {
                let right = self.sum()?;
                return Ok(compare(op, left, right));
            }
        }
        Ok(left)
    }

    fn sum(&mut self) -> Result<Value, Failure> {
        let mut value = self.term()?;
        loop {
            let op = ["+", "-", "XOR", "OR"].into_iter().find(|op| self.take(op));
            let Some(op) = op else { return Ok(value) };
            let right = self.term()?;
            value = both(value, right, |a, b| match op {
                "+" => a + b,
                "-" => a - b,
                "OR" => truth(a.abs() > 0.5 || b.abs() > 0.5),
                _ => truth((a.abs() > 0.5) != (b.abs() > 0.5)),
            });
        }
    }

    fn term(&mut self) -> Result<Value, Failure> {
        let mut value = self.primary()?;
        loop {
            let op = ["*", "/", "MOD", "AND"]
                .into_iter()
                .find(|op| self.take(op));
            let Some(op) = op else { return Ok(value) };
            let right = self.primary()?;
            if matches!(op, "/" | "MOD") && matches!(right, Value::Null | Value::Num(0.0)) {
                return Err("a division by zero, which stops the control");
            }
            value = both(value, right, |a, b| match op {
                "*" => a * b,
                "/" => a / b,
                "MOD" => a % b,
                _ => truth(a.abs() > 0.5 && b.abs() > 0.5),
            });
        }
    }

    fn primary(&mut self) -> Result<Value, Failure> {
        const FUNCTIONS: [&str; 15] = [
            "ASIN", "ACOS", "ATAN", "SIN", "COS", "TAN", "SQRT", "SQR", "ABS", "ROUND", "RND",
            "FIX", "FUP", "LN", "EXP",
        ];
        let Some(name) = FUNCTIONS.into_iter().find(|f| self.take(f)) else {
            return self.word();
        };
        let first = self.bracket()?;
        // The inverse and exponential functions use the platform's maths,
        // rounded so the last bit cannot differ between systems.
        let tidy = |v: f64| (v * 1.0e9).round() / 1.0e9;
        if name == "ATAN" {
            let second = if self.take("/") || self.rest.starts_with('[') {
                Some(self.bracket()?)
            } else {
                None
            };
            return Ok(match second {
                Some(x) => both(first, x, |y, x| {
                    tidy(y.atan2(x).to_degrees().rem_euclid(360.0))
                }),
                None => map(first, |v| tidy(v.atan().to_degrees())),
            });
        }
        let value = map(first, |v| match name {
            "SIN" => sin_cos_degrees(v).0,
            "COS" => sin_cos_degrees(v).1,
            "TAN" => {
                let (s, c) = sin_cos_degrees(v);
                s / c
            }
            "ASIN" => tidy(v.asin().to_degrees()),
            "ACOS" => tidy(v.acos().to_degrees()),
            "SQRT" | "SQR" => v.sqrt(),
            "ABS" => v.abs(),
            "ROUND" | "RND" => v.round(),
            "FIX" => v.trunc(),
            "FUP" => v.signum() * v.abs().ceil(),
            "LN" => tidy(v.ln()),
            _ => tidy(v.exp()),
        });
        match value {
            Value::Num(v) if !v.is_finite() => Err("a calculation with no result"),
            value => Ok(value),
        }
    }
}

const fn truth(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

fn map(value: Value, f: impl Fn(f64) -> f64) -> Value {
    match value {
        Value::Num(v) => Value::Num(f(v)),
        Value::Null => Value::Num(f(0.0)),
        Value::Unknown => Value::Unknown,
    }
}

/// Arithmetic counts an unset value as zero.
fn both(a: Value, b: Value, f: impl Fn(f64, f64) -> f64) -> Value {
    match (a, b) {
        (Value::Unknown, _) | (_, Value::Unknown) => Value::Unknown,
        (a, b) => {
            let number = |v| if let Value::Num(n) = v { n } else { 0.0 };
            let result = f(number(a), number(b));
            if result.is_finite() {
                Value::Num(result)
            } else {
                Value::Unknown
            }
        }
    }
}

/// `EQ` and `NE` tell an unset value from zero; the others do not.
fn compare(op: &str, a: Value, b: Value) -> Value {
    let same = |a: f64, b: f64| (a - b).abs() < 1e-9;
    if matches!(op, "EQ" | "NE") {
        let equal = match (a, b) {
            (Value::Unknown, _) | (_, Value::Unknown) => return Value::Unknown,
            (Value::Null, Value::Null) => true,
            (Value::Num(a), Value::Num(b)) => same(a, b),
            _ => false,
        };
        return Value::Num(truth(equal == (op == "EQ")));
    }
    both(a, b, |a, b| {
        truth(match op {
            "GE" => a > b || same(a, b),
            "GT" => a > b && !same(a, b),
            "LE" => a < b || same(a, b),
            _ => a < b && !same(a, b),
        })
    })
}
