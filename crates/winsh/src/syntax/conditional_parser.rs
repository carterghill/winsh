use super::*;
use crate::syntax::Condition;

impl Parser<'_> {
    // Store long chains as lists so only negation and parentheses need recursion.
    pub(super) fn condition(&mut self, depth: usize) -> Result<Condition, ParseError> {
        let mut alternatives = Vec::new();
        loop {
            let mut terms = vec![self.condition_term(depth)?];
            self.skip_trivia()?;
            while self.source[self.pos..].starts_with("&&") {
                self.pos += 2;
                terms.push(self.condition_term(depth)?);
                self.skip_trivia()?;
            }
            alternatives.push(if terms.len() == 1 {
                terms.pop().unwrap()
            } else {
                Condition::And(terms)
            });
            if !self.source[self.pos..].starts_with("||") {
                break;
            }
            self.pos += 2;
        }
        Ok(if alternatives.len() == 1 {
            alternatives.pop().unwrap()
        } else {
            Condition::Or(alternatives)
        })
    }

    fn condition_term(&mut self, depth: usize) -> Result<Condition, ParseError> {
        if depth > 64 {
            return Err(self.error(
                ParseErrorKind::UnsupportedSyntax("conditional nesting beyond 64 levels"),
                self.pos,
                0,
            ));
        }
        self.skip_trivia()?;
        if self.take_keyword("!") {
            return Ok(Condition::Not(Box::new(self.condition_term(depth + 1)?)));
        }
        if self.peek() == Some('(') {
            self.pos += 1;
            let condition = self.condition(depth + 1)?;
            self.expect_keyword(")")?;
            return Ok(condition);
        }
        let left = self.condition_word(false)?;
        if let Some(
            op @ ("-n" | "-z" | "-v" | "-t" | "-e" | "-a" | "-f" | "-d" | "-s" | "-r" | "-w" | "-x"
            | "-h" | "-L" | "-o"),
        ) = plain(&left)
        {
            return Ok(Condition::Unary {
                op: op.into(),
                word: self.condition_word(false)?,
            });
        }
        self.skip_spaces();
        let op = if let Some(ch @ ('<' | '>')) = self.peek() {
            self.pos += 1;
            ch.to_string()
        } else if self.keyword("]]") || !self.at_word_start() {
            return Ok(Condition::Unary {
                op: "-n".into(),
                word: left,
            });
        } else {
            let operator = self.word()?;
            match plain(&operator) {
                Some(
                    op @ ("=" | "==" | "!=" | "=~" | "-eq" | "-ne" | "-gt" | "-lt" | "-ge" | "-le"
                    | "-nt" | "-ot" | "-ef"),
                ) => op.to_owned(),
                _ => {
                    return Err(self.error(
                        ParseErrorKind::Unexpected("conditional operator"),
                        operator.span.start,
                        operator.span.len(),
                    ));
                }
            }
        };
        let right = self.condition_word(op == "=~")?;
        Ok(Condition::Binary { left, op, right })
    }

    fn condition_word(&mut self, regex: bool) -> Result<Word, ParseError> {
        self.skip_spaces();
        if self.peek().is_none() {
            return Err(self.error(ParseErrorKind::Expected("conditional operand"), self.pos, 0));
        }
        if self.keyword("]]") || !regex && !self.at_word_start() {
            return Err(self.error(
                ParseErrorKind::Unexpected("missing conditional operand"),
                self.pos,
                0,
            ));
        }
        if !regex {
            return self.word();
        }
        // Parentheses and pipes are regex syntax here. Quotes, backslashes
        // and nested shell substitutions still use the usual word parser.
        let mut groups = 0;
        let mut class = false;
        let word = fragment(self, false, |ch| {
            match ch {
                ' ' | '\t' | '\n' | ';' if groups == 0 => return true,
                '[' => class = true,
                ']' => class = false,
                '(' if !class => groups += 1,
                ')' if !class && groups == 0 => return true,
                ')' if !class => groups -= 1,
                _ => {}
            }
            false
        })?;
        if word.parts.is_empty() {
            return Err(self.error(ParseErrorKind::Unexpected("missing regex"), self.pos, 0));
        }
        Ok(word)
    }
}
