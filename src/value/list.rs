// src/value/list.rs
//
// Lists of values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

use super::{OwnedValue, Value};

/// The items of a list value: borrowed values, or the items of an
/// [`OwnedValue::List`].
///
/// ```
/// use exi::{ListRef, OwnedValue, Value};
/// let owned = OwnedValue::List(vec![OwnedValue::Int(1), OwnedValue::Str("a".into())]);
/// let v = owned.as_value();
/// let Value::List(items) = v else { unreachable!() };
/// assert_eq!(items.len(), 2);
/// assert_eq!(items.iter().collect::<Vec<_>>(), [Value::Int(1), Value::Str("a")]);
/// assert_eq!(v.to_owned(), owned);
/// assert!(ListRef::Values(&[]).is_empty());
/// ```
#[derive(Copy, Clone, Debug)]
pub enum ListRef<'a> {
    Values(&'a [Value<'a>]),
    Owned(&'a [OwnedValue]),
}

impl<'a> ListRef<'a> {
    /// Returns the number of items.
    ///
    /// ```
    /// use exi::{ListRef, Value};
    /// assert_eq!(ListRef::Values(&[Value::Int(1)]).len(), 1);
    /// ```
    pub fn len(&self) -> usize {
        match self {
            ListRef::Values(v) => v.len(),
            ListRef::Owned(v) => v.len(),
        }
    }
    /// Tests whether the list has no items.
    ///
    /// ```
    /// use exi::ListRef;
    /// assert!(ListRef::Values(&[]).is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Returns the item at a zero-based index, or `None` if it is out
    /// of range.
    ///
    /// ```
    /// use exi::{ListRef, Value};
    /// assert_eq!(ListRef::Values(&[Value::Int(1)]).get(0), Some(Value::Int(1)));
    /// ```
    pub fn get(&self, i: usize) -> Option<Value<'a>> {
        match self {
            ListRef::Values(v) => v.get(i).copied(),
            ListRef::Owned(v) => v.get(i).map(OwnedValue::as_value),
        }
    }
    /// Yields each list item in order.
    ///
    /// ```
    /// use exi::{ListRef, Value};
    /// let values = [Value::Int(1), Value::Int(2)];
    /// let items = ListRef::Values(&values);
    /// assert_eq!(items.iter().collect::<Vec<_>>(), values);
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = Value<'a>> + '_ {
        (0..self.len()).map(|i| self.get(i).expect("index below len"))
    }
}

/// Item by item.
impl PartialEq for ListRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self.iter().zip(other.iter()).all(|(a, b)| a == b)
    }
}

impl Eq for ListRef<'_> {}
