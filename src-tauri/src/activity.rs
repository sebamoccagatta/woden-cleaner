//! Mutual exclusion between long file-system operations. A scan and a cleanup
//! execution never run at the same time: a cleanup must not act while the
//! scanner is producing the data it relies on, and a scan must not report
//! files a cleanup is removing. Holding a [`Token`] is the right to run; it is
//! released when dropped, also on early returns and unwinding.

use std::sync::{Arc, Mutex, PoisonError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Scan,
    Cleanup,
}

/// Shared by the scan and cleanup managers.
#[derive(Debug, Default)]
pub struct Gate {
    current: Mutex<Option<Activity>>,
}

/// Proof that `activity` holds the gate.
#[derive(Debug)]
pub struct Token {
    gate: Arc<Gate>,
}

impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Takes the gate for `activity`, or returns what is running instead.
    pub fn begin(self: &Arc<Self>, activity: Activity) -> Result<Token, Activity> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(running) = *current {
            return Err(running);
        }
        *current = Some(activity);
        Ok(Token {
            gate: Arc::clone(self),
        })
    }

    pub fn current(&self) -> Option<Activity> {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        *self
            .gate
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_activity_holds_the_gate_and_dropping_releases_it() {
        let gate = Gate::new();
        let scan = gate.begin(Activity::Scan).expect("free");
        assert_eq!(gate.begin(Activity::Cleanup).err(), Some(Activity::Scan));
        assert_eq!(gate.begin(Activity::Scan).err(), Some(Activity::Scan));
        drop(scan);
        assert_eq!(gate.current(), None);
        let cleanup = gate.begin(Activity::Cleanup).expect("free again");
        assert_eq!(gate.begin(Activity::Scan).err(), Some(Activity::Cleanup));
        drop(cleanup);
    }

    #[test]
    fn concurrent_attempts_grant_exactly_one_token() {
        let gate = Gate::new();
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let gate = Arc::clone(&gate);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    let activity = if i % 2 == 0 {
                        Activity::Scan
                    } else {
                        Activity::Cleanup
                    };
                    let token = gate.begin(activity).ok();
                    // Hold it until every thread tried.
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    token.is_some()
                })
            })
            .collect();
        let granted = handles
            .into_iter()
            .map(|handle| handle.join().expect("thread"))
            .filter(|won| *won)
            .count();
        assert_eq!(granted, 1);
    }
}
