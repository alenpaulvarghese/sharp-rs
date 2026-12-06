//! Process-wide limits on how much work runs at once.

#[cfg(feature = "tokio")]
use std::sync::PoisonError;
use std::sync::{Condvar, LazyLock, Mutex};
use std::time::Instant;

/// sharp gets the same default from the size of Node's worker pool.
const DEFAULT_MAX_PIPELINES: usize = 4;

struct Gate {
    state: Mutex<GateState>,
    freed: Condvar,
}

struct GateState {
    active: usize,
    limit: usize,
}

impl Gate {
    fn new(limit: usize) -> Self {
        Self {
            state: Mutex::new(GateState { active: 0, limit }),
            freed: Condvar::new(),
        }
    }

    fn acquire(&self) -> Permit<'_> {
        let mut state = self.state.lock().unwrap();
        while state.active >= state.limit {
            state = self.freed.wait(state).unwrap();
        }
        state.active += 1;
        Permit { gate: self }
    }

    fn acquire_until(&self, deadline: Instant) -> Option<Permit<'_>> {
        let mut state = self.state.lock().unwrap();
        while state.active >= state.limit {
            let remaining = deadline.checked_duration_since(Instant::now())?;
            if remaining.is_zero() {
                return None;
            }
            let (guard, wait_result) = self.freed.wait_timeout(state, remaining).unwrap();
            state = guard;
            if wait_result.timed_out() && state.active >= state.limit {
                return None;
            }
        }
        state.active += 1;
        Some(Permit { gate: self })
    }

    /// Returns the previous limit.
    fn set_limit(&self, limit: usize) -> usize {
        let mut state = self.state.lock().unwrap();
        let previous = std::mem::replace(&mut state.limit, limit);
        self.freed.notify_all();
        previous
    }
}

pub(crate) struct Permit<'a> {
    gate: &'a Gate,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.gate.state.lock().unwrap().active -= 1;
        self.gate.freed.notify_one();
    }
}

fn default_max_pipelines() -> usize {
    static DEFAULT: LazyLock<usize> = LazyLock::new(|| {
        let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
        cores.min(DEFAULT_MAX_PIPELINES)
    });
    *DEFAULT
}

static PIPELINES: LazyLock<Gate> = LazyLock::new(|| Gate::new(default_max_pipelines()));

/// Waits for a turn to run a pipeline. This is what actually enforces the limit.
pub(crate) fn acquire_pipeline(deadline: Option<Instant>) -> Option<Permit<'static>> {
    match deadline {
        Some(deadline) => PIPELINES.acquire_until(deadline),
        None => Some(PIPELINES.acquire()),
    }
}

/// Async pipelines wait here first, so a burst of requests queues without
/// occupying Tokio's blocking threads, which the application needs for other work.
#[cfg(feature = "tokio")]
pub(crate) struct AsyncGate {
    semaphore: tokio::sync::Semaphore,
    /// Permits that should have been removed when the limit was lowered but were
    /// in use at the time. They're removed as they come back.
    debt: Mutex<usize>,
}

#[cfg(feature = "tokio")]
pub(crate) struct AsyncPermit {
    permit: Option<tokio::sync::SemaphorePermit<'static>>,
    gate: &'static AsyncGate,
}

#[cfg(feature = "tokio")]
impl Drop for AsyncPermit {
    fn drop(&mut self) {
        // A panic elsewhere mustn't turn every later release into another one.
        let mut debt = self
            .gate
            .debt
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let permit = self.permit.take().expect("taken only here");
        if *debt > 0 {
            *debt -= 1;
            permit.forget();
        }
    }
}

#[cfg(feature = "tokio")]
impl AsyncGate {
    fn new(limit: usize) -> Self {
        Self {
            semaphore: tokio::sync::Semaphore::new(limit),
            debt: Mutex::new(0),
        }
    }

    pub(crate) async fn acquire(&'static self) -> AsyncPermit {
        let permit = self
            .semaphore
            .acquire()
            .await
            .expect("this semaphore is never closed");
        AsyncPermit {
            permit: Some(permit),
            gate: self,
        }
    }

    fn resize(&self, debt: &mut usize, previous: usize, limit: usize) {
        if limit > previous {
            let repaid = (*debt).min(limit - previous);
            *debt -= repaid;
            self.semaphore.add_permits(limit - previous - repaid);
        } else {
            let wanted = previous - limit;
            *debt += wanted - self.semaphore.forget_permits(wanted);
        }
    }
}

#[cfg(feature = "tokio")]
pub(crate) static ASYNC_PIPELINES: LazyLock<AsyncGate> =
    LazyLock::new(|| AsyncGate::new(default_max_pipelines()));

/// Sets the maximum number of pipelines that may run concurrently across the process.
///
/// Excess callers wait their turn without holding Tokio blocking threads when
/// using the async API. The default is `4`, or the CPU core count if lower.
/// Peak memory grows with this limit because each active pipeline holds its own
/// decode and encode buffers. Values below `1` are clamped to `1`.
///
/// # Examples
///
/// ```
/// sharp_rs::set_max_pipelines(2);
/// ```
pub fn set_max_pipelines(limit: usize) {
    let limit = limit.max(1);

    #[cfg(feature = "tokio")]
    {
        // Held across both updates so that concurrent calls stay consistent.
        let limit = limit.min(tokio::sync::Semaphore::MAX_PERMITS);
        let mut debt = ASYNC_PIPELINES
            .debt
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let previous = PIPELINES.set_limit(limit);
        ASYNC_PIPELINES.resize(&mut debt, previous, limit);
    }
    #[cfg(not(feature = "tokio"))]
    PIPELINES.set_limit(limit);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn peak_active(gate: Arc<Gate>, threads: usize) -> usize {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let (gate, active, peak) = (gate.clone(), active.clone(), peak.clone());
                std::thread::spawn(move || {
                    let _permit = gate.acquire();
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    active.fetch_sub(1, Ordering::SeqCst);
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        peak.load(Ordering::SeqCst)
    }

    #[test]
    fn never_exceeds_the_limit_and_finishes_every_waiter() {
        assert!(peak_active(Arc::new(Gate::new(3)), 32) <= 3);
    }

    #[test]
    fn uses_the_whole_limit_under_load() {
        assert_eq!(peak_active(Arc::new(Gate::new(3)), 32), 3);
    }

    #[test]
    fn raising_the_limit_wakes_waiters() {
        let gate = Arc::new(Gate::new(1));
        let held = gate.acquire();
        let waiter = {
            let gate = gate.clone();
            std::thread::spawn(move || drop(gate.acquire()))
        };
        std::thread::sleep(std::time::Duration::from_millis(10));
        assert!(!waiter.is_finished());
        gate.set_limit(2);
        waiter.join().unwrap();
        drop(held);
    }

    #[cfg(feature = "tokio")]
    mod async_gate {
        use super::*;

        fn gate(limit: usize) -> &'static AsyncGate {
            Box::leak(Box::new(AsyncGate::new(limit)))
        }

        #[tokio::test]
        async fn lowering_while_permits_are_in_use_takes_effect_as_they_return() {
            let gate = gate(4);
            let permits = [
                gate.acquire().await,
                gate.acquire().await,
                gate.acquire().await,
                gate.acquire().await,
            ];
            gate.resize(&mut gate.debt.lock().unwrap(), 4, 1);
            drop(permits);
            assert_eq!(gate.semaphore.available_permits(), 1);
        }

        #[tokio::test]
        async fn raising_repays_debt_before_adding_permits() {
            let gate = gate(4);
            let permits = [
                gate.acquire().await,
                gate.acquire().await,
                gate.acquire().await,
                gate.acquire().await,
            ];
            gate.resize(&mut gate.debt.lock().unwrap(), 4, 1);
            gate.resize(&mut gate.debt.lock().unwrap(), 1, 3);
            drop(permits);
            assert_eq!(gate.semaphore.available_permits(), 3);
        }

        #[tokio::test]
        async fn repeated_changes_under_load_do_not_drift() {
            let gate = gate(4);
            for _ in 0..50 {
                let held = gate.acquire().await;
                gate.resize(&mut gate.debt.lock().unwrap(), 4, 1);
                gate.resize(&mut gate.debt.lock().unwrap(), 1, 4);
                drop(held);
            }
            assert_eq!(gate.semaphore.available_permits(), 4);
        }

        #[tokio::test]
        async fn lowering_with_free_permits_removes_them_immediately() {
            let gate = gate(4);
            gate.resize(&mut gate.debt.lock().unwrap(), 4, 2);
            assert_eq!(gate.semaphore.available_permits(), 2);
            assert_eq!(*gate.debt.lock().unwrap(), 0);
        }
    }

    #[test]
    fn set_limit_returns_the_previous_limit() {
        let gate = Gate::new(2);
        assert_eq!(gate.set_limit(5), 2);
        assert_eq!(gate.set_limit(1), 5);
    }
}
