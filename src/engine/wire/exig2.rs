// src/engine/wire/exig2.rs
//
// Values of the types EXIG 2 adds
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//
//! Numbers, typed pieces of text and ordered unions (a preview, for
//! EXI 2).
//!
//! | Type | Coded as |
//! |---|---|
//! | `number` | the sign when there can be one, the decimal places in as few bits as `places` takes, all digits as an Unsigned Integer |
//! | `pieces` | for each piece its place among those of the state, in as few bits as their count takes, then its value |
//! | `union` | the number of the first member that takes the text, in as few bits as their count takes, then the value as that member |
//!
//! One space between two numbers in `pieces` is not written. Any other
//! text between them is a piece, and so is the empty text: `10-5` is
//! 10, "" and -5.
//!
//! With `tokens`, a value runs up to the first text of the state after
//! it, or to the end, and nothing goes unwritten. The longest text that
//! fits is taken. A value that comes back in another spelling may not
//! be empty or hold one of those texts, and all of it must come back as
//! itself when it is written again: `500x` as a decimal, `00` and text
//! would be `5.000x`, then `5.0000x`.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::prepare::{lexical_string, unencodable};
use super::typed::prepare_typed;
use super::values::decode_typed;
use super::{Prepared, emit_value};
use crate::canonical::days_in;
use crate::coding::datatypes::*;
use crate::coding::names::{self, ReadTables, ValueRead};
use crate::coding::{Channel, Decoder, Encoder};
use crate::engine::err;
use crate::grammar::informed::{
    Piece, Pieces, Representation, Schema, SimpleTypeId,
};
use crate::lexical;
use crate::tables::SessionTables;
use crate::value::{OwnedValue, Value};
use crate::{DateTimeKind, ErrorKind, Limits, NameId, Result};

/// The most decimal places, or zeros an exponent adds.
const MAX_PLACES: u32 = 100;

/// A number: its digits, and how many of them are decimal places.
/// Neither end has a zero that says nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Number {
    negative: bool,
    digits: String,
    places: u32,
}

impl Number {
    /// `s` as [`number_end`] finds it. `None` when it has too many
    /// places.
    fn parse(s: &str) -> Option<Number> {
        let negative = s.starts_with('-');
        let s = s.trim_start_matches(['+', '-']);
        let (mantissa, exponent) = s.split_once(['e', 'E']).unwrap_or((s, ""));
        let (whole, fraction) =
            mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits = format!("{whole}{fraction}");
        let mut digits = String::from(digits.trim_start_matches('0'));
        if digits.is_empty() {
            return Some(Number {
                negative: false,
                digits: "0".into(),
                places: 0,
            });
        }
        let exponent = match exponent {
            "" => 0,
            e => e.parse::<i32>().ok()?,
        };
        let mut places = fraction.len() as i64 - i64::from(exponent);
        if places.unsigned_abs() > u64::from(MAX_PLACES) {
            return None;
        }
        while places > 0 && digits.ends_with('0') {
            digits.pop();
            places -= 1;
        }
        while places < 0 {
            digits.push('0');
            places += 1;
        }
        Some(Number { negative, digits, places: places as u32 })
    }

    fn spelled(&self) -> String {
        let sign = if self.negative { "-" } else { "" };
        if self.places == 0 {
            return format!("{sign}{}", self.digits);
        }
        let places = self.places as usize;
        let digits = format!("{:0>1$}", self.digits, places + 1);
        let (whole, fraction) = digits.split_at(digits.len() - places);
        format!("{sign}{whole}.{fraction}")
    }

    pub(super) fn into_value(self) -> OwnedValue {
        let s = self.spelled();
        if self.places == 0 {
            return match s.parse() {
                Ok(i) => OwnedValue::Int(i),
                Err(_) => OwnedValue::BigInt(s.into()),
            };
        }
        match lexical::parse_decimal(&s) {
            Ok(d) => OwnedValue::Decimal(d),
            Err(_) => OwnedValue::BigDecimal(s.into()),
        }
    }

    fn prepare(self, places: u32, signed: bool) -> Result<Prepared<'static>> {
        if self.places > places || self.negative && !signed {
            return Err(unencodable("a number its type has no room for"));
        }
        Ok(Prepared::Number(self, places, signed))
    }

    pub(super) fn emit<E: Encoder>(
        &self,
        e: &mut E,
        ch: Channel,
        places: u32,
        signed: bool,
    ) -> Result<()> {
        if signed {
            write_bool(e, ch, self.negative)?;
        }
        write_enum(e, ch, self.places, places + 1)?;
        write_uint_digits(e, ch, &self.digits)
    }
}

/// The end of the number that starts at `s[at]`: a sign or none, digits
/// with a point or none, and an exponent or none.
fn number_end(s: &[u8], at: usize) -> Option<usize> {
    let digits = |mut i: usize| {
        while s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let sign =
        |i: usize| i + usize::from(matches!(s.get(i), Some(b'+' | b'-')));
    let start = sign(at);
    let mut end = digits(start);
    let whole = end > start;
    if s.get(end) == Some(&b'.') {
        let fraction = digits(end + 1);
        if whole || fraction > end + 1 {
            end = fraction;
        }
    }
    if end == start {
        return None;
    }
    if matches!(s.get(end), Some(b'e' | b'E')) {
        let first = sign(end + 1);
        let exponent = digits(first);
        if exponent > first {
            end = exponent;
        }
    }
    Some(end)
}

#[derive(PartialEq)]
enum Token<'a> {
    Text(&'a str),
    Number(Number),
}

/// `s` as text and numbers. Two numbers always have a text between
/// them. With `exact`, a number spelled in another way than ours is
/// text.
fn tokens(s: &str, exact: bool) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let (mut done, mut at) = (0, 0);
    while at < s.len() {
        let Some(end) = number_end(s.as_bytes(), at) else {
            at += 1;
            continue;
        };
        let number = Number::parse(&s[at..end])
            .filter(|n| !exact || n.spelled() == s[at..end]);
        if let Some(n) = number {
            if at > done || !out.is_empty() {
                out.push(Token::Text(&s[done..at]));
            }
            out.push(Token::Number(n));
            done = end;
        }
        at = end;
    }
    if done < s.len() {
        out.push(Token::Text(&s[done..]));
    }
    out
}

pub(super) fn prepare_number(
    text: &str,
    places: u32,
    signed: bool,
) -> Result<Prepared<'static>> {
    let text = text.trim_matches([' ', '\t', '\n', '\r']);
    if number_end(text.as_bytes(), 0) != Some(text.len()) {
        return Err(unencodable("not a number"));
    }
    Number::parse(text)
        .ok_or_else(|| unencodable("a number with too many places"))?
        .prepare(places, signed)
}

pub(super) fn prepare_pieces(
    schema: &Schema,
    p: &Pieces,
    text: &str,
) -> Result<Prepared<'static>> {
    if p.tokens {
        let (spelled, pieces) = split(schema, p, text)?;
        if spelled != text && split(schema, p, &spelled)?.0 != spelled {
            return Err(unencodable("fields that would end elsewhere"));
        }
        return Ok(Prepared::Pieces(spelled, pieces));
    }
    let all = tokens(text, p.exact);
    let mut spelled = String::new();
    for t in &all {
        match t {
            Token::Text(s) => spelled.push_str(s),
            Token::Number(n) => spelled.push_str(&n.spelled()),
        }
    }
    if tokens(&spelled, p.exact) != all {
        return Err(unencodable("numbers that would run together"));
    }
    let is_number = |ty: SimpleTypeId| {
        matches!(schema.rep(ty), Representation::Number { .. })
    };
    let mut out = Vec::new();
    let mut state = 0;
    for (i, token) in all.iter().map(Some).chain([None]).enumerate() {
        if i > 0 && i + 1 < all.len() && *token.unwrap() == Token::Text(" ") {
            continue;
        }
        let pieces = &p.states[state];
        let find = |f: &dyn Fn(&Piece) -> bool| pieces.iter().position(f);
        // A text goes before a type that would take it too.
        let place = match token {
            None => find(&|x| matches!(x, Piece::End)),
            Some(Token::Text(s)) => {
                find(&|x| matches!(x, Piece::Text { text, .. } if **text == **s))
                    .or_else(|| {
                        find(&|x| {
                            matches!(x, Piece::Value { ty, .. } if !is_number(*ty))
                        })
                    })
            }
            Some(Token::Number(_)) => find(
                &|x| matches!(x, Piece::Value { ty, .. } if is_number(*ty)),
            ),
        };
        let place = place
            .ok_or_else(|| unencodable("text its type has no piece for"))?;
        let mut value = None;
        match &pieces[place] {
            Piece::End => {}
            Piece::Text { next, .. } => state = *next as usize,
            Piece::Value { ty, next } => {
                state = *next as usize;
                value = Some(match (token, schema.rep(*ty)) {
                    (
                        Some(Token::Number(n)),
                        Representation::Number { places, signed },
                    ) => n.clone().prepare(*places, *signed)?,
                    (Some(Token::Text(s)), _) => {
                        prepare_typed(schema, *ty, &Value::Str(s))?
                            .into_owned()
                    }
                    _ => unreachable!("a piece fits its token"),
                });
            }
        }
        out.push((place as u32, pieces.len() as u32, value));
    }
    Ok(Prepared::Pieces(spelled, out))
}

/// A piece's place among how many, and its value.
type Placed = (u32, u32, Option<Prepared<'static>>);

/// `text` as the pieces of `tokens`, and as they come back.
fn split(
    schema: &Schema,
    p: &Pieces,
    text: &str,
) -> Result<(String, Vec<Placed>)> {
    let mut spelled = String::new();
    let mut out = Vec::new();
    let (mut state, mut rest) = (0, text);
    loop {
        let pieces = &p.states[state];
        if let [Piece::Value { ty, next }] = &pieces[..] {
            state = *next as usize;
            let end = delimiter(rest, &p.states[state]);
            let (field, after) = rest.split_at(end.unwrap_or(rest.len()));
            rest = after;
            let v = prepare_typed(schema, *ty, &Value::Str(field))?;
            if field.is_empty() || !in_xsd_1_0(&v, field) {
                return Err(unencodable("a field its type does not take"));
            }
            let v = v.into_owned();
            let back = v.clone().into_value(schema, *ty);
            let back = lexical_string(&back.as_value())?;
            if back != field
                && (p.exact
                    || back.is_empty()
                    || delimiter(&back, &p.states[state]).is_some())
            {
                return Err(unencodable("a field that would change"));
            }
            spelled.push_str(&back);
            out.push((0, 1, Some(v)));
            continue;
        }
        let place = pieces
            .iter()
            .enumerate()
            .filter_map(|(i, piece)| match piece {
                Piece::Text { text, next } if rest.starts_with(&**text) => {
                    Some((text.len(), i, *next))
                }
                Piece::End if rest.is_empty() => Some((0, i, 0)),
                _ => None,
            })
            .max();
        let (len, i, next) = place
            .ok_or_else(|| unencodable("text its type has no piece for"))?;
        out.push((i as u32, pieces.len() as u32, None));
        if len == 0 {
            return Ok((spelled, out));
        }
        spelled.push_str(&rest[..len]);
        rest = &rest[len..];
        state = next as usize;
    }
}

/// Where the first text of `state` starts in `s`.
fn delimiter(s: &str, state: &[Piece]) -> Option<usize> {
    (0..s.len()).find(|&at| {
        state.iter().any(|piece| match piece {
            Piece::Text { text, .. } => {
                s.as_bytes()[at..].starts_with(text.as_bytes())
            }
            _ => false,
        })
    })
}

/// The first member that takes `text`. String tables play no part.
pub(super) fn prepare_union(
    schema: &Schema,
    members: &[SimpleTypeId],
    text: &str,
) -> Result<Prepared<'static>> {
    members
        .iter()
        .enumerate()
        .find_map(|(i, &ty)| {
            let v = prepare_typed(schema, ty, &Value::Str(text)).ok()?;
            in_xsd_1_0(&v, text).then(|| {
                let v = Box::new(v.into_owned());
                Prepared::Union(i as u32, members.len() as u32, ty, v)
            })
        })
        .ok_or_else(|| unencodable("no member of the union takes this value"))
}

/// Whether a value is one of XSD 1.0, which decides the member: `+INF`,
/// the year 0 and days a month does not have are not. Outside unions
/// they are written, as in EXI 1.
fn in_xsd_1_0(v: &Prepared<'_>, text: &str) -> bool {
    match v {
        Prepared::Float(_) => {
            !text.split_ascii_whitespace().any(|x| x == "+INF")
        }
        Prepared::DateTime(d) => {
            use DateTimeKind::*;
            let year = matches!(d.kind, GYear | GYearMonth | Date | DateTime);
            let y = if year { d.year } else { 2000 };
            y != 0
                && (d.month == 0 || d.day == 0 || d.day <= days_in(y, d.month))
        }
        Prepared::List(items) => items.iter().all(|v| in_xsd_1_0(v, text)),
        _ => true,
    }
}

pub(super) fn emit_pieces<E: Encoder>(
    e: &mut E,
    t: &mut SessionTables<'_>,
    name: NameId,
    pieces: &[Placed],
    prefixes: bool,
) -> Result<()> {
    for (place, count, value) in pieces {
        write_enum(e, Channel::Value(name), *place, *count)?;
        if let Some(v) = value {
            emit_value(e, t, name, v, prefixes)?;
        }
    }
    Ok(())
}

/// Whether values of `ty` are read by [`read`].
pub(super) fn is_new(schema: &Schema, ty: SimpleTypeId) -> bool {
    match schema.rep(ty) {
        Representation::Number { .. }
        | Representation::Pieces(_)
        | Representation::Union(_) => true,
        Representation::List(item) => is_new(schema, *item),
        _ => false,
    }
}

/// Reads a value of an EXIG 2 type, or a list of them.
pub(super) fn read<D: Decoder, T: ReadTables + ?Sized>(
    schema: &Schema,
    d: &mut D,
    t: &mut T,
    name: NameId,
    ty: SimpleTypeId,
    limits: &Limits,
) -> Result<OwnedValue> {
    if !matches!(schema.rep(ty), Representation::Number { .. }) {
        t.several_values()?;
    }
    Reading {
        schema,
        d,
        t,
        name,
        limits,
        items: limits.get_max_list_items(),
        chars: limits.get_max_value_chars(),
    }
    .value(ty)
}

/// Pieces and items can take no bits at all, so a value counts them and
/// its characters over all levels.
struct Reading<'a, D, T: ?Sized> {
    schema: &'a Schema,
    d: &'a mut D,
    t: &'a mut T,
    name: NameId,
    limits: &'a Limits,
    /// Pieces and list items that may still come.
    items: u32,
    /// Characters that may still come.
    chars: u64,
}

impl<D: Decoder, T: ReadTables + ?Sized> Reading<'_, D, T> {
    fn items(&mut self, n: u64) -> Result<()> {
        let left = u64::from(self.items).checked_sub(n).ok_or_else(|| {
            err(ErrorKind::Limit, "more pieces or items than max_list_items")
        })?;
        self.items = left as u32;
        Ok(())
    }

    fn text(&mut self, s: &str) -> Result<()> {
        let n = s.chars().count() as u64;
        self.chars = self.chars.checked_sub(n).ok_or_else(|| {
            err(ErrorKind::Limit, "a value longer than max_value_chars")
        })?;
        Ok(())
    }

    fn value(&mut self, ty: SimpleTypeId) -> Result<OwnedValue> {
        let ch = Channel::Value(self.name);
        let octets = self.limits.get_max_integer_octets();
        match self.schema.rep(ty) {
            Representation::String { charset } => {
                let mut s = String::new();
                let v = names::read_value(
                    self.d,
                    self.t,
                    self.name,
                    self.limits,
                    charset.as_deref(),
                    &mut s,
                )?;
                if let ValueRead::Hit(id) = v {
                    s = self.t.values().global_value_text(id).into();
                }
                self.text(&s)?;
                Ok(OwnedValue::Str(s.into()))
            }
            Representation::List(item) => {
                let n = read_uint(self.d, ch, octets)?;
                self.items(n)?;
                (0..n)
                    .map(|_| self.value(*item))
                    .collect::<Result<_>>()
                    .map(OwnedValue::List)
            }
            Representation::Union(members) => {
                let i = read_enum(self.d, ch, members.len() as u32)?;
                self.value(members[i as usize])
            }
            Representation::Number { places, signed } => {
                let negative = *signed && read_bool(self.d, ch)?;
                let places = read_enum(self.d, ch, places + 1)?;
                if places > MAX_PLACES {
                    return Err(err(
                        ErrorKind::Limit,
                        "a number with more than 100 decimal places",
                    ));
                }
                let digits = match read_uint_or_big(self.d, ch, octets)? {
                    Ok(v) => format!("{v}"),
                    Err(s) => s,
                };
                let negative = negative && digits != "0";
                Ok(Number { negative, digits, places }.into_value())
            }
            Representation::Pieces(p) => self.pieces(p),
            _ => decode_typed(self.schema, self.d, ch, ty, self.limits),
        }
    }

    fn pieces(&mut self, p: &Pieces) -> Result<OwnedValue> {
        let mut out = String::new();
        let mut state = 0;
        let mut after_number = false;
        loop {
            self.items(1)?;
            let pieces = &p.states[state];
            let ch = Channel::Value(self.name);
            let i = read_enum(self.d, ch, pieces.len() as u32)?;
            match &pieces[i as usize] {
                Piece::End => return Ok(OwnedValue::Str(out.into())),
                Piece::Text { text, next } => {
                    self.text(text)?;
                    out.push_str(text);
                    after_number = false;
                    state = *next as usize;
                }
                Piece::Value { ty, next } => {
                    let number = matches!(
                        self.schema.rep(*ty),
                        Representation::Number { .. }
                    );
                    if number && after_number && !p.tokens {
                        out.push(' ');
                    }
                    let v = self.value(*ty)?;
                    out.push_str(&lexical_string(&v.as_value())?);
                    after_number = number;
                    state = *next as usize;
                }
            }
        }
    }
}
