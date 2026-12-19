//! Variable attributes and sparse arrays belong to one shell session.
use crate::{
    Shell, ShellIo, arithmetic, expand,
    syntax::{self, Word, WordPartKind},
};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
};

mod declare;
mod mapfile;
pub(crate) use declare::{declare, is_declaration};
pub(crate) use mapfile::mapfile;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Attributes {
    pub array: Option<Array>,
    pub readonly: bool,
    integer: bool,
    upper: bool,
    lower: bool,
    pub(crate) initialized: bool,
    pub(crate) exported: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Array {
    Indexed(BTreeMap<i64, OsString>),
    Associative(BTreeMap<String, OsString>),
}

impl Array {
    fn empty(assoc: bool) -> Self {
        if assoc {
            Self::Associative(BTreeMap::new())
        } else {
            Self::Indexed(BTreeMap::new())
        }
    }
    pub fn associative(&self) -> bool {
        matches!(self, Self::Associative(_))
    }
    pub fn get(&self, key: &str) -> Option<&OsStr> {
        match self {
            Self::Indexed(items) => items.get(&key.parse::<i64>().ok()?),
            Self::Associative(items) => items.get(key),
        }
        .map(OsString::as_os_str)
    }
    pub(crate) fn last(&self) -> i64 {
        match self {
            Self::Indexed(items) => items.last_key_value().map_or(-1, |(i, _)| *i),
            Self::Associative(_) => -1,
        }
    }
    pub(crate) fn put(&mut self, key: &str, value: OsString) {
        match self {
            Self::Indexed(items) => {
                items.insert(key.parse().expect("resolved array index"), value);
            }
            Self::Associative(items) => {
                items.insert(key.to_owned(), value);
            }
        }
    }
    pub fn entries(&self) -> Vec<(String, &OsStr)> {
        match self {
            Self::Indexed(items) => items
                .iter()
                .map(|(i, v)| (i.to_string(), v.as_os_str()))
                .collect(),
            Self::Associative(items) => items
                .iter()
                .map(|(k, v)| (k.clone(), v.as_os_str()))
                .collect(),
        }
    }
}

enum Expanded {
    Single(Option<String>, OsString),
    List(Vec<(Option<String>, OsString, bool)>),
}

pub(crate) struct Assignment {
    pub name: String,
    pub index: Option<Word>,
    pub value: Word,
    pub append: bool,
}

pub(crate) fn assignment(word: &Word) -> Option<Assignment> {
    parse_assignment(word, false)
}

// Split only at unquoted assignment syntax. Quoted fragments in a subscript
// and RHS retain their original quote context for separate scalar expansion.
fn parse_assignment(word: &Word, element: bool) -> Option<Assignment> {
    let WordPartKind::Text(first) = &word.parts.first()?.kind else {
        return None;
    };
    if !first.contains(['[', '=']) || (element && !first.starts_with('[')) {
        return None;
    }
    let mut value = word.clone();
    let (name, index, append) = if let Some((name, tail)) = first.split_once('[')
        && (if element {
            name.is_empty()
        } else {
            syntax::valid_name(name)
        }) {
        let mut index = word.clone();
        index.parts[0].kind = WordPartKind::Text(tail.into());
        let (i, pos, append) = index.parts.iter().enumerate().find_map(|(i, part)| {
            let WordPartKind::Text(text) = &part.kind else {
                return None;
            };
            text.find("]=")
                .map(|p| (i, p, false))
                .or_else(|| text.find("]+=").map(|p| (i, p, true)))
        })?;
        index.parts.truncate(i + 1);
        let WordPartKind::Text(text) = &mut index.parts[i].kind else {
            return None;
        };
        value.parts.drain(..i);
        value.parts[0].kind = WordPartKind::Text(text[pos + 2 + usize::from(append)..].into());
        text.truncate(pos);
        (name, Some(index), append)
    } else {
        if element {
            return None;
        }
        let (name, rhs) = first.split_once('=')?;
        let append = name.ends_with('+');
        let name = name.strip_suffix('+').unwrap_or(name);
        if !syntax::valid_name(name) {
            return None;
        }
        value.parts[0].kind = WordPartKind::Text(rhs.into());
        (name, None, append)
    };
    if matches!(&value.parts[0].kind, WordPartKind::Text(s) if s.is_empty()) {
        value.parts.remove(0);
    }
    Some(Assignment {
        name: name.into(),
        index,
        value,
        append,
    })
}

pub(crate) fn reference(name: &str) -> Option<(&str, &str)> {
    let (base, key) = name.strip_suffix(']')?.split_once('[')?;
    syntax::valid_name(base).then_some((base, key))
}

impl Shell {
    pub(crate) fn array(&self, name: &str) -> Option<&Array> {
        self.attributes.get(name)?.array.as_ref()
    }
    pub(crate) fn set_captures(&mut self, captures: Vec<OsString>) {
        let entries = (0i64..).zip(captures).collect();
        self.attributes.insert(
            "BASH_REMATCH".into(),
            Attributes {
                array: Some(Array::Indexed(entries)),
                initialized: true,
                ..Default::default()
            },
        );
    }
    pub(crate) fn writable(&self, name: &str) -> Result<(), String> {
        let base = reference(name).map_or(name, |(base, _)| base);
        if self.attributes.get(base).is_some_and(|a| a.readonly) {
            return Err(format!("{base}: readonly variable"));
        }
        Ok(())
    }
    pub(crate) fn make_array(
        &mut self,
        name: &str,
        assoc: bool,
        clear: bool,
    ) -> Result<(), String> {
        if let Some(array) = self.array(name) {
            if array.associative() != assoc {
                return Err(format!("{name}: incompatible array type"));
            }
            if !clear {
                return Ok(());
            }
        }
        let mut array = Array::empty(assoc);
        let mut initialized = clear;
        if !clear && let Some(value) = self.var(name) {
            array.put("0", value.into());
            initialized = true;
        }
        let mut attrs = self.attributes.remove(name).unwrap_or_default();
        attrs.exported |= self.env(name).is_some() || self.export_on_assignment(name);
        self.unset(name);
        attrs.array = Some(array);
        attrs.initialized = initialized;
        self.attributes.insert(name.into(), attrs);
        Ok(())
    }
    pub(crate) fn numeric_key(&self, name: &str, index: i64) -> Result<String, String> {
        let index = if index < 0 {
            let last = self.array(name).map_or_else(
                || if self.var(name).is_some() { 0 } else { -1 },
                Array::last,
            );
            last + (index + 1)
        } else {
            index
        };
        if index < 0 {
            return Err(format!("{name}: bad array subscript"));
        }
        Ok(index.to_string())
    }
    pub(crate) fn key_for(
        &mut self,
        name: &str,
        word: &Word,
        assoc: bool,
        io: &mut ShellIo,
    ) -> Result<String, expand::ExpansionError> {
        if word.parts.is_empty()
            || matches!(word.parts.as_slice(), [part] if matches!(&part.kind,WordPartKind::Text(s) if s.is_empty()))
        {
            return Err(expand::error(word, "bad array subscript"));
        }
        if assoc {
            let raw = expand::scalar(word, self, io)?;
            let key = raw.to_string_lossy();
            if key.is_empty() {
                return Err(expand::error(word, "empty associative array key"));
            }
            return Ok(key.into_owned());
        }
        let n = expand::arithmetic(word, self, io)?;
        self.numeric_key(name, n)
            .map_err(|e| expand::error(word, e))
    }
    pub(crate) fn assign_value(
        &mut self,
        name: &str,
        mut value: OsString,
        append: bool,
    ) -> Result<(), String> {
        self.writable(name)?;
        let base = reference(name).map_or(name, |(n, _)| n);
        if let Some(attrs) = self.attributes.get(base) {
            if attrs.integer {
                let operand = arithmetic::evaluate(&value.to_string_lossy(), self)
                    .map_err(|_| format!("{name}: invalid integer expression"))?;
                let old = if append {
                    self.var(name)
                        .and_then(OsStr::to_str)
                        .and_then(|s| s.parse::<i64>().ok())
                        .unwrap_or(0)
                } else {
                    0
                };
                value = old.wrapping_add(operand).to_string().into();
            } else {
                if attrs.upper {
                    value = value.to_string_lossy().to_uppercase().into();
                }
                if attrs.lower {
                    value = value.to_string_lossy().to_lowercase().into();
                }
            }
        }
        if append && !self.attributes.get(base).is_some_and(|a| a.integer) {
            let mut combined = self.var(name).unwrap_or_default().to_owned();
            combined.push(value);
            value = combined;
        }
        if let Some((base, key)) = reference(name) {
            self.make_array(
                base,
                self.array(base).is_some_and(Array::associative),
                false,
            )?;
            if !self.array(base).is_some_and(Array::associative) && key.parse::<i64>().is_err() {
                return Err(format!("{name}: invalid index"));
            }
        }
        self.set_var(name, value);
        Ok(())
    }

    fn expand_assignment(
        &mut self,
        assignment: &Assignment,
        assoc: bool,
        io: &mut ShellIo,
    ) -> Result<Expanded, expand::ExpansionError> {
        let name = self.parameter_name(&assignment.name).to_owned();
        let word = &assignment.value;
        let fail = |e| expand::error(word, e);
        self.writable(&name).map_err(fail)?;
        if let [part] = word.parts.as_slice()
            && let WordPartKind::Array(elements) = &part.kind
        {
            // Expand before clearing so a=("${a[@]}" new) can copy itself.
            let mut values = Vec::new();
            for element in elements {
                if let Some(entry) = parse_assignment(element, true) {
                    let index = entry.index.as_ref().unwrap();
                    let key = if assoc {
                        self.key_for(&name, index, true, io)?
                    } else {
                        // Resolve negative offsets against the elements already stored.
                        expand::arithmetic(index, self, io)?.to_string()
                    };
                    let value = expand::scalar(&entry.value, self, io)?;
                    values.push((Some(key), value, entry.append));
                } else {
                    for value in expand::fields(element, self, io, true)? {
                        values.push((None, value, false));
                    }
                }
            }
            return Ok(Expanded::List(values));
        }
        let key = assignment
            .index
            .as_ref()
            .map(|index| self.key_for(&name, index, assoc, io))
            .transpose()?;
        Ok(Expanded::Single(key, expand::scalar(word, self, io)?))
    }

    pub(crate) fn apply_assignment(
        &mut self,
        assignment: &Assignment,
        io: &mut ShellIo,
    ) -> Result<(), expand::ExpansionError> {
        let name = self.parameter_name(&assignment.name);
        let assoc = self.array(name).is_some_and(Array::associative);
        let expanded = self.expand_assignment(assignment, assoc, io)?;
        self.store_assignment(assignment, expanded)
    }

    fn store_assignment(
        &mut self,
        assignment: &Assignment,
        expanded: Expanded,
    ) -> Result<(), expand::ExpansionError> {
        let name = self.parameter_name(&assignment.name);
        let fail = |e| expand::error(&assignment.value, e);
        let assoc = self.array(name).is_some_and(Array::associative);
        match expanded {
            Expanded::Single(index, value) => {
                let target = index.map_or_else(|| name.to_owned(), |key| format!("{name}[{key}]"));
                self.assign_value(&target, value, assignment.append)
                    .map_err(fail)
            }
            Expanded::List(values) => {
                self.make_array(name, assoc, !assignment.append)
                    .map_err(fail)?;
                let mut next = self.array(name).unwrap().last().checked_add(1);
                let mut iter = values.into_iter();
                while let Some((key, mut value, append)) = iter.next() {
                    let key = if let Some(key) = key {
                        if assoc {
                            key
                        } else {
                            self.numeric_key(
                                name,
                                key.parse().map_err(|_| fail("invalid index".into()))?,
                            )
                            .map_err(fail)?
                        }
                    } else if assoc {
                        let key = value.to_string_lossy().into_owned();
                        if key.is_empty() {
                            return Err(fail("empty associative array key".into()));
                        }
                        value = iter.next().map(|(_, v, _)| v).unwrap_or_default();
                        key
                    } else {
                        next.ok_or_else(|| fail("array index overflow".into()))?
                            .to_string()
                    };
                    if !assoc {
                        next = key.parse::<i64>().ok().and_then(|n| n.checked_add(1));
                    }
                    self.assign_value(&format!("{name}[{key}]"), value, append)
                        .map_err(fail)?;
                }
                Ok(())
            }
        }
    }

    // Builtins receive expanded strings. Support a variable as the subscript
    // without reparsing arbitrary argument contents as shell commands.
    pub(crate) fn builtin_key(&mut self, base: &str, index: &str) -> Result<String, String> {
        if matches!(index, "@" | "*") {
            return Ok(index.into());
        }
        let variable = index
            .strip_prefix('$')
            .map(|s| {
                s.strip_prefix('{')
                    .and_then(|s| s.strip_suffix('}'))
                    .unwrap_or(s)
            })
            .filter(|s| syntax::valid_name(s));
        if self.array(base).is_some_and(Array::associative) {
            let key = variable.map_or_else(
                || index.to_owned(),
                |name| self.parameter(name).to_string_lossy().into_owned(),
            );
            if key.is_empty() {
                return Err("empty associative array key".into());
            }
            return Ok(key);
        }
        let n = arithmetic::evaluate(variable.unwrap_or(index), self)
            .map_err(|_| "bad array subscript")?;
        self.numeric_key(base, n)
    }

    pub(crate) fn remove_element(&mut self, name: &str, key: &str) {
        if let Some(array) = self.attributes.get_mut(name).and_then(|a| a.array.as_mut()) {
            match array {
                Array::Indexed(items) if matches!(key, "@" | "*") => items.clear(),
                Array::Indexed(items) => {
                    if let Ok(n) = key.parse::<i64>() {
                        items.remove(&n);
                    }
                }
                Array::Associative(items) => {
                    items.remove(key);
                }
            }
        } else if key == "0" {
            self.unset(name);
        }
    }
}
