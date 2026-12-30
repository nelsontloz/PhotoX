use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::task::AbortHandle;

/// Monotonic request cancellation scope. Each screen route owns a scope;
/// leaving the route bumps its generation, aborts in-flight reads and makes
/// stale responses invisible to the app.
#[derive(Debug)]
pub struct RequestScope {
    next_ticket: AtomicU64,
    inner: Mutex<ScopeInner>,
}

#[derive(Debug, Default)]
struct ScopeInner {
    generation: u64,
    current: HashMap<String, u64>,
    aborts: HashMap<String, AbortHandle>,
}

#[derive(Debug, Clone)]
pub struct RequestTicket {
    pub key: String,
    pub generation: u64,
    pub ticket: u64,
}

impl RequestScope {
    pub fn new() -> Self {
        Self {
            next_ticket: AtomicU64::new(1),
            inner: Mutex::new(ScopeInner::default()),
        }
    }

    pub fn generation(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation
    }

    /// Starts a request for `key`, superseding (and aborting) any previous
    /// request under the same key.
    pub fn begin(&self, key: impl Into<String>) -> RequestTicket {
        let key = key.into();
        let ticket = self.next_ticket.fetch_add(1, Ordering::Relaxed);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.current.insert(key.clone(), ticket);
        if let Some(abort) = inner.aborts.remove(&key) {
            abort.abort();
        }
        RequestTicket {
            key,
            generation: inner.generation,
            ticket,
        }
    }

    pub fn track(&self, ticket: &RequestTicket, abort: AbortHandle) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.generation == ticket.generation
            && inner.current.get(&ticket.key) == Some(&ticket.ticket)
        {
            inner.aborts.insert(ticket.key.clone(), abort);
        } else {
            abort.abort();
        }
    }

    pub fn is_current(&self, ticket: &RequestTicket) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.generation == ticket.generation
            && inner.current.get(&ticket.key) == Some(&ticket.ticket)
    }

    /// Marks the request complete and removes its slot.
    pub fn finish(&self, ticket: &RequestTicket) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.generation == ticket.generation
            && inner.current.get(&ticket.key) == Some(&ticket.ticket)
        {
            inner.current.remove(&ticket.key);
            inner.aborts.remove(&ticket.key);
            true
        } else {
            false
        }
    }

    /// Cancels every request in this scope (route change, sign-out).
    pub fn cancel_all(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.generation = inner.generation.wrapping_add(1);
        inner.current.clear();
        for (_, abort) in inner.aborts.drain() {
            abort.abort();
        }
    }
}

impl Default for RequestScope {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_tickets_and_cancel_invalidate_stale_responses() {
        let scope = RequestScope::new();
        let first = scope.begin("library");
        let second = scope.begin("library");
        assert!(!scope.is_current(&first));
        assert!(scope.is_current(&second));
        scope.cancel_all();
        assert!(!scope.is_current(&second));
        let third = scope.begin("library");
        assert!(scope.is_current(&third));
        assert!(scope.finish(&third));
        assert!(!scope.is_current(&third));
    }

    #[test]
    fn different_keys_are_independent() {
        let scope = RequestScope::new();
        let a = scope.begin("a");
        let b = scope.begin("b");
        assert!(scope.is_current(&a));
        assert!(scope.is_current(&b));
        scope.cancel_all();
        assert!(!scope.is_current(&a));
        assert!(!scope.is_current(&b));
    }
}
