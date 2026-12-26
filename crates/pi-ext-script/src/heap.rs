//! Memory hygiene for script values.
//!
//! Script values are `Rc`-based, so reference cycles (an object holding itself, a closure
//! stored in the scope it captures) would leak in a long-lived host. Every container created
//! during a run is registered here as a `Weak`; when the run ends, all live containers are
//! emptied, which breaks every cycle. Dropping goes through a queue so long chains of nested
//! values never recurse deeply.

use crate::interp::Scope;
use crate::value::{Array, Function, Object, Val};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

enum Tracked {
    Array(Weak<Array>),
    Object(Weak<Object>),
    Function(Weak<Function>),
}

impl Tracked {
    fn alive(&self) -> bool {
        match self {
            Tracked::Array(w) => w.strong_count() > 0,
            Tracked::Object(w) => w.strong_count() > 0,
            Tracked::Function(w) => w.strong_count() > 0,
        }
    }
}

#[derive(Default)]
struct Registry {
    items: Vec<Tracked>,
    compact_at: usize,
}

#[derive(Default)]
struct DropQueue {
    active: bool,
    vals: Vec<Val>,
    scopes: Vec<Rc<Scope>>,
}

thread_local! {
    static SESSIONS: RefCell<Vec<Registry>> = const { RefCell::new(Vec::new()) };
    static QUEUE: RefCell<DropQueue> = RefCell::new(DropQueue::default());
}

const MIN_COMPACT: usize = 4096;

fn track(item: Tracked) {
    let _ = SESSIONS.try_with(|s| {
        let mut sessions = s.borrow_mut();
        let Some(reg) = sessions.last_mut() else {
            return;
        };
        reg.items.push(item);
        if reg.items.len() >= reg.compact_at.max(MIN_COMPACT) {
            reg.items.retain(Tracked::alive);
            reg.compact_at = reg.items.len() * 2;
        }
    });
}

pub(crate) fn track_array(a: &Rc<Array>) {
    track(Tracked::Array(Rc::downgrade(a)));
}

pub(crate) fn track_object(o: &Rc<Object>) {
    track(Tracked::Object(Rc::downgrade(o)));
}

pub(crate) fn track_function(f: &Rc<Function>) {
    track(Tracked::Function(Rc::downgrade(f)));
}

/// Registers containers for the duration of one `run`; clears survivors on drop.
pub(crate) struct Session;

impl Session {
    pub(crate) fn begin() -> Session {
        SESSIONS.with(|s| s.borrow_mut().push(Registry::default()));
        Session
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let Ok(Some(reg)) = SESSIONS.try_with(|s| s.borrow_mut().pop()) else {
            return;
        };
        let mut vals = Vec::new();
        let mut scopes = Vec::new();
        for item in reg.items {
            match item {
                Tracked::Array(w) => {
                    if let Some(a) = w.upgrade() {
                        vals.extend(a.items.take());
                    }
                }
                Tracked::Object(w) => {
                    if let Some(o) = w.upgrade() {
                        vals.extend(o.props.take().into_values());
                    }
                }
                Tracked::Function(w) => {
                    if let Some(f) = w.upgrade() {
                        let (val, scope) = f.take_refs();
                        vals.extend(val);
                        scopes.extend(scope);
                    }
                }
            }
        }
        release(vals, scopes);
    }
}

pub(crate) fn holds_containers(v: &Val) -> bool {
    matches!(v, Val::Arr(_) | Val::Obj(_) | Val::Func(_))
}

/// Drops values without deep recursion: nested drops enqueue instead of recursing.
pub(crate) fn release(vals: Vec<Val>, scopes: Vec<Rc<Scope>>) {
    if scopes.is_empty() && !vals.iter().any(holds_containers) {
        return;
    }
    let started = QUEUE.try_with(|q| {
        let mut q = q.borrow_mut();
        q.vals.extend(vals.into_iter().filter(holds_containers));
        q.scopes.extend(scopes);
        if q.active {
            false
        } else {
            q.active = true;
            true
        }
    });
    if started != Ok(true) {
        return;
    }
    loop {
        let next = QUEUE.with(|q| {
            let mut q = q.borrow_mut();
            if let Some(v) = q.vals.pop() {
                Some((Some(v), None))
            } else if let Some(s) = q.scopes.pop() {
                Some((None, Some(s)))
            } else {
                q.active = false;
                None
            }
        });
        match next {
            Some(item) => drop(item),
            None => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Session;
    use crate::value::{Class, Props, Val};
    use std::rc::Rc;

    #[test]
    fn session_end_frees_reference_cycles() {
        let session = Session::begin();
        let obj = Val::new_object(Props::default(), Class::Plain);
        let arr = Val::new_array(Vec::new());
        let (Val::Obj(o), Val::Arr(a)) = (&obj, &arr) else {
            panic!("constructors return containers");
        };
        o.props.borrow_mut().set(Rc::from("list"), arr.clone());
        a.items.borrow_mut().push(obj.clone());
        let (weak_obj, weak_arr) = (Rc::downgrade(o), Rc::downgrade(a));
        drop((obj, arr));
        assert!(
            weak_obj.upgrade().is_some(),
            "the cycle keeps both alive during the run"
        );
        drop(session);
        assert!(weak_obj.upgrade().is_none() && weak_arr.upgrade().is_none());
    }

    #[test]
    fn long_chains_drop_without_recursion() {
        let handle = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let mut v = Val::new_array(Vec::new());
                for _ in 0..200_000 {
                    v = Val::new_array(vec![v]);
                }
                drop(v);
            })
            .expect("spawn thread");
        assert!(
            handle.join().is_ok(),
            "dropping a deep chain must not overflow the stack"
        );
    }
}
