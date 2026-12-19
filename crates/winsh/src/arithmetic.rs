use crate::{Shell, expand::ExpansionFailure};

type Result<T> = std::result::Result<T, ExpansionFailure>;

pub(crate) fn evaluate(source: &str, shell: &mut Shell) -> Result<i64> {
    // Also bound fan-out from variables whose values refer to other variables.
    let mut reads = 0;
    Parser {
        source,
        pos: 0,
        shell,
        reads: &mut reads,
        depth: 0,
    }
    .run()
}

struct Parser<'s, 'a> {
    source: &'s str,
    pos: usize,
    shell: &'a mut Shell,
    reads: &'a mut usize,
    depth: usize,
}

// Longest spelling first where one operator is a prefix of another.
const ASSIGN: u8 = 2;
const CONDITIONAL: u8 = 3;
const POWER: u8 = 14;
const OPERATORS: &[(&str, u8)] = &[
    (",", 1),
    ("<<=", ASSIGN),
    (">>=", ASSIGN),
    ("+=", ASSIGN),
    ("-=", ASSIGN),
    ("*=", ASSIGN),
    ("/=", ASSIGN),
    ("%=", ASSIGN),
    ("&=", ASSIGN),
    ("^=", ASSIGN),
    ("|=", ASSIGN),
    ("?", CONDITIONAL),
    ("||", 4),
    ("&&", 5),
    ("|", 6),
    ("^", 7),
    ("&", 8),
    ("==", 9),
    ("!=", 9),
    ("=", ASSIGN),
    ("<=", 10),
    (">=", 10),
    ("<<", 11),
    (">>", 11),
    ("<", 10),
    (">", 10),
    ("+", 12),
    ("-", 12),
    ("**", POWER),
    ("*", 13),
    ("/", 13),
    ("%", 13),
];

impl<'s> Parser<'s, '_> {
    fn run(mut self) -> Result<i64> {
        if self.rest().is_empty() {
            return Ok(0);
        }
        let value = self.expression(0, true)?;
        if !self.rest().is_empty() {
            return Err("unsupported arithmetic expression".into());
        }
        Ok(value)
    }

    fn rest(&mut self) -> &'s str {
        let rest = self.source[self.pos..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        self.pos = self.source.len() - rest.len();
        rest
    }

    fn variable(&mut self, name: &str) -> Result<i64> {
        let Some(value) = self.shell.var(name) else {
            return if self.shell.options.nounset {
                Err(ExpansionFailure::Unbound(name.into()))
            } else {
                Ok(0)
            };
        };
        let text = value.to_string_lossy();
        if let Some(n) = integer_literal(text.trim()) {
            return Ok(n as i64);
        }
        *self.reads += 1;
        if *self.reads > 65536 {
            return Err("arithmetic variable evaluation limit".into());
        }
        // Reparse only arithmetic, never run shell commands from a variable.
        let source = text.into_owned();
        Parser {
            source: &source,
            pos: 0,
            shell: self.shell,
            reads: self.reads,
            depth: self.depth,
        }
        .run()
    }

    fn update(&mut self, name: &str, value: i64) -> Result<()> {
        self.shell
            .assign_value(name, value.to_string().into(), false)
            .map_err(Into::into)
    }

    fn name(&mut self) -> Option<&'s str> {
        let rest = self.rest();
        if !rest.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic()) {
            return None;
        }
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        self.pos += len;
        Some(&rest[..len])
    }

    fn target(&mut self, active: bool) -> Result<Option<String>> {
        let Some(name) = self.name() else {
            return Ok(None);
        };
        if !self.rest().starts_with('[') {
            return Ok(Some(name.to_owned()));
        }
        self.pos += 1;
        let key = if self
            .shell
            .array(name)
            .is_some_and(crate::variables::Array::associative)
        {
            let (key, _) = self.rest().split_once(']').ok_or("expected ]")?;
            if key.is_empty() {
                return Err("empty associative array key".into());
            }
            self.pos += key.len();
            key.to_owned()
        } else {
            let n = self.expression(0, active)?;
            if active {
                self.shell.numeric_key(name, n)?
            } else {
                "0".into()
            }
        };
        if !self.rest().starts_with(']') {
            return Err("expected ]".into());
        }
        self.pos += 1;
        Ok(Some(format!("{name}[{key}]")))
    }

    fn increment(&mut self) -> Option<i64> {
        let rest = self.rest();
        let delta = if rest.starts_with("++") {
            1
        } else if rest.starts_with("--") {
            -1
        } else {
            return None;
        };
        self.pos += 2;
        Some(delta)
    }

    // Only an unmodified variable reference can be the target of assignment.
    fn operand(&mut self, active: bool) -> Result<(i64, Option<String>)> {
        if let Some(name) = self.target(active)? {
            let rest = self.rest();
            let assigning = rest.starts_with('=') && !rest.starts_with("==");
            let value = if active && !assigning {
                self.variable(&name)?
            } else {
                0
            };
            if let Some(delta) = self.increment() {
                if active {
                    self.update(&name, value.wrapping_add(delta))?;
                }
                return Ok((value, None));
            }
            return Ok((value, Some(name)));
        }
        let rest = self.rest();
        let start = self.pos;
        if let Some(delta) = self.increment() {
            if let Some(name) = self.target(active)? {
                if !active {
                    return Ok((0, None));
                }
                let value = self.variable(&name)?.wrapping_add(delta);
                self.update(&name, value)?;
                return Ok((value, None));
            }
            // Without a name, ++2 and --2 are pairs of unary operators.
            self.pos = start;
        }
        let value = if let Some(op) = rest
            .chars()
            .next()
            .filter(|c| matches!(c, '+' | '-' | '!' | '~'))
        {
            self.pos += 1;
            let value = self.expression(POWER + 1, active)?;
            match op {
                '-' => value.wrapping_neg(),
                '!' => i64::from(value == 0),
                '~' => !value,
                _ => value,
            }
        } else if rest.starts_with('(') {
            self.pos += 1;
            let value = self.expression(0, active)?;
            if !self.rest().starts_with(')') {
                return Err("expected ) in arithmetic expression".into());
            }
            self.pos += 1;
            value
        } else {
            let len = rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'#' | b'@'))
                .count();
            if len == 0 {
                return Err("expected integer or variable in arithmetic expression".into());
            }
            self.pos += len;
            let token = &rest[..len];
            integer(token).ok_or_else(|| format!("invalid arithmetic integer: {token}"))?
        };
        Ok((value, None))
    }

    fn expression(&mut self, minimum: u8, active: bool) -> Result<i64> {
        self.depth += 1;
        if self.depth > 64 {
            return Err("arithmetic nesting limit (64)".into());
        }
        let (mut left, mut target) = self.operand(active)?;
        loop {
            let rest = self.rest();
            let Some(&(op, precedence)) = OPERATORS.iter().find(|(op, _)| rest.starts_with(op))
            else {
                break;
            };
            if precedence < minimum {
                break;
            }
            self.pos += op.len();
            let name = target.take();
            if op == "?" {
                let yes = self.expression(0, active && left != 0)?;
                if !self.rest().starts_with(':') {
                    return Err("expected : in conditional expression".into());
                }
                self.pos += 1;
                let no = self.expression(CONDITIONAL, active && left == 0)?;
                left = if left != 0 { yes } else { no };
                continue;
            }
            // Parse skipped operands too, suppressing variable reads, writes
            // and arithmetic faults in the unselected branches.
            let right_active = active && !(op == "&&" && left == 0 || op == "||" && left != 0);
            let right_min = if matches!(precedence, ASSIGN | POWER) {
                precedence
            } else {
                precedence + 1
            };
            let right = self.expression(right_min, right_active)?;
            if !active {
                left = 0;
                continue;
            }
            if precedence == ASSIGN {
                let name = name.ok_or("arithmetic assignment requires a variable")?;
                left = if op == "=" {
                    right
                } else {
                    binary(&op[..op.len() - 1], left, right)?
                };
                self.update(&name, left)?;
            } else {
                left = binary(op, left, right)?;
            }
        }
        self.depth -= 1;
        Ok(left)
    }
}

fn binary(op: &str, left: i64, right: i64) -> Result<i64> {
    Ok(match op {
        "," => right,
        "+" => left.wrapping_add(right),
        "-" => left.wrapping_sub(right),
        "*" => left.wrapping_mul(right),
        "/" if right != 0 => left.wrapping_div(right),
        "%" if right != 0 => left.wrapping_rem(right),
        "/" | "%" => return Err("division by zero".into()),
        "**" if right < 0 => return Err("negative exponent".into()),
        "**" => {
            let mut result = 1i64;
            let (mut base, mut power) = (left, right);
            while power != 0 {
                if power & 1 != 0 {
                    result = result.wrapping_mul(base);
                }
                base = base.wrapping_mul(base);
                power >>= 1;
            }
            result
        }
        "<<" => left.wrapping_shl(right as u32),
        ">>" => left.wrapping_shr(right as u32),
        "==" => i64::from(left == right),
        "!=" => i64::from(left != right),
        "<" => i64::from(left < right),
        ">" => i64::from(left > right),
        "<=" => i64::from(left <= right),
        ">=" => i64::from(left >= right),
        "&&" => i64::from(left != 0 && right != 0),
        "||" => i64::from(left != 0 || right != 0),
        "&" => left & right,
        "|" => left | right,
        "^" => left ^ right,
        _ => unreachable!(),
    })
}

fn integer(text: &str) -> Option<i64> {
    let Some((base, digits)) = text.split_once('#') else {
        return integer_literal(text).map(|n| n as i64);
    };
    let base = base.parse::<i64>().ok()?;
    if !(2..=64).contains(&base) || digits.is_empty() {
        return None;
    }
    let mut value = 0i64;
    for ch in digits.bytes() {
        let digit = match ch {
            b'0'..=b'9' => ch - b'0',
            b'a'..=b'z' => ch - b'a' + 10,
            b'A'..=b'Z' => ch - b'A' + if base <= 36 { 10 } else { 36 },
            b'@' => 62,
            b'_' => 63,
            _ => return None,
        };
        if i64::from(digit) >= base {
            return None;
        }
        value = value.wrapping_mul(base).wrapping_add(i64::from(digit));
    }
    Some(value)
}

/// A signed result wide enough to hold every unsigned 64-bit printf operand.
pub(crate) fn integer_literal(text: &str) -> Option<i128> {
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (digits, radix) = if let Some(hex) = unsigned
        .strip_prefix("0x")
        .or_else(|| unsigned.strip_prefix("0X"))
    {
        (hex, 16)
    } else if unsigned.starts_with('0') {
        (unsigned, 8)
    } else {
        (unsigned, 10)
    };
    if !digits.as_bytes().first()?.is_ascii_hexdigit() {
        return None;
    }
    let magnitude = i128::from(u64::from_str_radix(digits, radix).ok()?);
    Some(if text.starts_with('-') {
        -magnitude
    } else {
        magnitude
    })
}
