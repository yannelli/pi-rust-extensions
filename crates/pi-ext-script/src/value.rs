//! Script values.

use crate::Json;
use crate::ast::FnDef;
use crate::builtins::Native;
use crate::heap;
use crate::interp::Scope;
use crate::regex::Regex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

/// A script value. Clone is cheap (Rc).
#[derive(Clone)]
pub enum Val {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<str>),
    Arr(Rc<Array>),
    Obj(Rc<Object>),
    Func(Rc<Function>),
}

/// Array storage; mutations are visible through every alias.
pub struct Array {
    pub(crate) items: RefCell<Vec<Val>>,
}

/// Object storage with insertion-ordered keys.
pub struct Object {
    pub(crate) props: RefCell<Props>,
    pub(crate) class: Class,
}

pub(crate) enum Class {
    Plain,
    Error,
    Regex(Rc<Regex>),
}

/// A callable: script closure, host function, or built-in.
pub struct Function {
    pub(crate) kind: FuncKind,
}

pub(crate) enum FuncKind {
    Closure {
        def: Rc<FnDef>,
        env: RefCell<Option<Rc<Scope>>>,
    },
    Host(Rc<str>),
    Native(Native),
    /// A built-in method read off a value without calling it, e.g. `const push = arr.push`.
    Method {
        this: RefCell<Val>,
        name: Rc<str>,
    },
}

impl Function {
    pub(crate) fn take_refs(&self) -> (Option<Val>, Option<Rc<Scope>>) {
        match &self.kind {
            FuncKind::Closure { env, .. } => (None, env.take()),
            FuncKind::Method { this, .. } => (Some(this.replace(Val::Undefined)), None),
            _ => (None, None),
        }
    }
}

impl Drop for Array {
    fn drop(&mut self) {
        heap::release(std::mem::take(self.items.get_mut()), Vec::new());
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        heap::release(
            std::mem::take(self.props.get_mut()).into_values(),
            Vec::new(),
        );
    }
}

impl Drop for Function {
    fn drop(&mut self) {
        let (val, scope) = self.take_refs();
        heap::release(val.into_iter().collect(), scope.into_iter().collect());
    }
}

const INDEX_AT: usize = 12;

#[derive(Default)]
pub(crate) struct Props {
    entries: Vec<(Rc<str>, Val)>,
    index: Option<HashMap<Rc<str>, usize>>,
}

impl Props {
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    fn position(&self, key: &str) -> Option<usize> {
        match &self.index {
            Some(ix) => ix.get(key).copied(),
            None => self.entries.iter().position(|(k, _)| k.as_ref() == key),
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Val> {
        self.position(key).map(|i| &self.entries[i].1)
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.position(key).is_some()
    }

    pub(crate) fn set(&mut self, key: Rc<str>, val: Val) {
        if let Some(i) = self.position(&key) {
            self.entries[i].1 = val;
            return;
        }
        self.entries.push((key.clone(), val));
        let at = self.entries.len() - 1;
        match &mut self.index {
            Some(ix) => {
                ix.insert(key, at);
            }
            None if self.entries.len() > INDEX_AT => self.rebuild_index(),
            None => {}
        }
    }

    fn rebuild_index(&mut self) {
        let ix = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, (k, _))| (k.clone(), i))
            .collect();
        self.index = Some(ix);
    }

    pub(crate) fn remove(&mut self, key: &str) -> Option<Val> {
        let i = self.position(key)?;
        let (_, v) = self.entries.remove(i);
        if self.index.is_some() {
            self.rebuild_index();
        }
        Some(v)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &(Rc<str>, Val)> {
        self.entries.iter()
    }

    pub(crate) fn keys(&self) -> Vec<Rc<str>> {
        self.entries.iter().map(|(k, _)| k.clone()).collect()
    }

    pub(crate) fn into_values(self) -> Vec<Val> {
        self.entries.into_iter().map(|(_, v)| v).collect()
    }
}

const MAX_JSON_DEPTH: usize = 256;
/// Memory that a value may take as JSON without a run's limits: four times the default
/// `max_string_bytes`.
const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;
/// About the memory of one `serde_json::Value` or object entry, besides its text.
const JSON_NODE_BYTES: usize = 32;

fn num_to_json(n: f64) -> Json {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        Json::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Json::Null, Json::Number)
    }
}

impl Val {
    pub fn string(s: &str) -> Val {
        Val::Str(Rc::from(s))
    }

    pub(crate) fn new_array(items: Vec<Val>) -> Val {
        let rc = Rc::new(Array {
            items: RefCell::new(items),
        });
        heap::track_array(&rc);
        Val::Arr(rc)
    }

    pub(crate) fn new_object(props: Props, class: Class) -> Val {
        let rc = Rc::new(Object {
            props: RefCell::new(props),
            class,
        });
        heap::track_object(&rc);
        Val::Obj(rc)
    }

    pub(crate) fn new_function(kind: FuncKind) -> Val {
        let tracked = matches!(kind, FuncKind::Closure { .. } | FuncKind::Method { .. });
        let rc = Rc::new(Function { kind });
        if tracked {
            heap::track_function(&rc);
        }
        Val::Func(rc)
    }

    /// JSON form: functions and undefined become null in arrays and are omitted from objects;
    /// non-finite numbers become null; cyclic or too-deep values become null.
    pub fn to_json(&self) -> Json {
        self.to_json_checked().unwrap_or(Json::Null)
    }

    pub(crate) fn to_json_checked(&self) -> Result<Json, String> {
        self.to_json_within(MAX_JSON_BYTES)
    }

    /// JSON form within about `max_bytes` of memory. Every value counts, so an array that holds
    /// another twice, as `a = [a, a]` repeated, fails early instead of growing per round.
    pub(crate) fn to_json_within(&self, max_bytes: usize) -> Result<Json, String> {
        let mut ancestors = Vec::new();
        let mut bytes_left = max_bytes;
        self.json_inner(&mut ancestors, &mut bytes_left)
    }

    fn json_inner(
        &self,
        ancestors: &mut Vec<usize>,
        bytes_left: &mut usize,
    ) -> Result<Json, String> {
        let size = match self {
            Val::Str(s) => JSON_NODE_BYTES + s.len(),
            _ => JSON_NODE_BYTES,
        };
        *bytes_left = bytes_left
            .checked_sub(size)
            .ok_or_else(|| "value is too large".to_owned())?;
        Ok(match self {
            Val::Undefined | Val::Null | Val::Func(_) => Json::Null,
            Val::Bool(b) => Json::Bool(*b),
            Val::Num(n) => num_to_json(*n),
            Val::Str(s) => Json::String(s.to_string()),
            Val::Arr(a) => {
                let id = Rc::as_ptr(a) as usize;
                enter(ancestors, id)?;
                let items = a.items.borrow().clone();
                let out = items
                    .iter()
                    .map(|v| v.json_inner(ancestors, bytes_left))
                    .collect::<Result<Vec<_>, _>>()?;
                ancestors.pop();
                Json::Array(out)
            }
            Val::Obj(o) => {
                let id = Rc::as_ptr(o) as usize;
                enter(ancestors, id)?;
                let entries: Vec<(Rc<str>, Val)> = o.props.borrow().iter().cloned().collect();
                let mut map = serde_json::Map::new();
                for (k, v) in entries {
                    if !matches!(v, Val::Undefined | Val::Func(_)) {
                        *bytes_left = bytes_left
                            .checked_sub(JSON_NODE_BYTES + k.len())
                            .ok_or_else(|| "value is too large".to_owned())?;
                        map.insert(k.to_string(), v.json_inner(ancestors, bytes_left)?);
                    }
                }
                ancestors.pop();
                Json::Object(map)
            }
        })
    }

    pub fn from_json(v: &Json) -> Val {
        Val::from_json_depth(v, 0)
    }

    fn from_json_depth(v: &Json, depth: usize) -> Val {
        if depth > MAX_JSON_DEPTH {
            return Val::Null;
        }
        match v {
            Json::Null => Val::Null,
            Json::Bool(b) => Val::Bool(*b),
            Json::Number(n) => Val::Num(n.as_f64().unwrap_or(f64::NAN)),
            Json::String(s) => Val::string(s),
            Json::Array(items) => Val::new_array(
                items
                    .iter()
                    .map(|i| Val::from_json_depth(i, depth + 1))
                    .collect(),
            ),
            Json::Object(map) => {
                let mut props = Props::default();
                for (k, v) in map {
                    props.set(Rc::from(k.as_str()), Val::from_json_depth(v, depth + 1));
                }
                Val::new_object(props, Class::Plain)
            }
        }
    }

    /// Elements of a `Val::Arr` (cheap clones); empty for any other value.
    pub fn array_items(&self) -> Vec<Val> {
        match self {
            Val::Arr(a) => a.items.borrow().clone(),
            _ => Vec::new(),
        }
    }

    /// An object's own property, or an array element / `length`; `Val::Undefined` otherwise.
    pub fn get(&self, key: &str) -> Val {
        match self {
            Val::Obj(o) => o.props.borrow().get(key).cloned().unwrap_or(Val::Undefined),
            Val::Arr(a) if key == "length" => Val::Num(a.items.borrow().len() as f64),
            Val::Arr(a) => key
                .parse::<usize>()
                .ok()
                .and_then(|i| a.items.borrow().get(i).cloned())
                .unwrap_or(Val::Undefined),
            _ => Val::Undefined,
        }
    }

    pub fn is_callable(&self) -> bool {
        matches!(self, Val::Func(_))
    }

    pub fn truthy(&self) -> bool {
        match self {
            Val::Undefined | Val::Null => false,
            Val::Bool(b) => *b,
            Val::Num(n) => *n != 0.0 && !n.is_nan(),
            Val::Str(s) => !s.is_empty(),
            Val::Arr(_) | Val::Obj(_) | Val::Func(_) => true,
        }
    }

    pub(crate) fn is_nullish(&self) -> bool {
        matches!(self, Val::Undefined | Val::Null)
    }

    pub(crate) fn type_of(&self) -> &'static str {
        match self {
            Val::Undefined => "undefined",
            Val::Null | Val::Arr(_) | Val::Obj(_) => "object",
            Val::Bool(_) => "boolean",
            Val::Num(_) => "number",
            Val::Str(_) => "string",
            Val::Func(_) => "function",
        }
    }
}

fn enter(ancestors: &mut Vec<usize>, id: usize) -> Result<(), String> {
    if ancestors.contains(&id) {
        return Err("value contains a cycle".into());
    }
    if ancestors.len() >= MAX_JSON_DEPTH {
        return Err("value is nested too deeply".into());
    }
    ancestors.push(id);
    Ok(())
}

impl fmt::Debug for Val {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Val::Undefined => f.write_str("undefined"),
            Val::Func(_) => f.write_str("[function]"),
            other => write!(f, "{}", other.to_json()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Val;
    use serde_json::json;

    #[test]
    fn array_items_returns_elements_or_empty() {
        let arr = Val::from_json(&json!([1, "a", [2]]));
        let items = arr.array_items();
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].to_json(), json!("a"));
        assert_eq!(items[2].to_json(), json!([2]));
        assert!(Val::from_json(&json!({"a": 1})).array_items().is_empty());
        assert!(Val::Num(1.0).array_items().is_empty());
    }

    #[test]
    fn get_reads_own_properties_and_indices() {
        let obj = Val::from_json(&json!({"name": "x", "list": [10, 20]}));
        assert_eq!(obj.get("name").to_json(), json!("x"));
        assert!(matches!(obj.get("missing"), Val::Undefined));
        let list = obj.get("list");
        assert_eq!(list.get("1").to_json(), json!(20));
        assert_eq!(list.get("length").to_json(), json!(2));
        assert!(matches!(list.get("5"), Val::Undefined));
        assert!(matches!(list.get("x"), Val::Undefined));
        assert!(matches!(Val::string("abc").get("length"), Val::Undefined));
    }
}
