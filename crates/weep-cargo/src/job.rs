//! Work done off the UI thread: a closure on a worker thread whose result
//! arrives through a channel. `wake` runs on the worker once the result is
//! there, so the owner knows to [`Job::poll`] (the way `weep-run`'s `Run`
//! and `weep-lsp`'s client deliver theirs). Dropping the job leaves the
//! worker to finish and its result to be thrown away.

use std::sync::mpsc::{channel, Receiver, TryRecvError};

pub struct Job<T> {
    rx: Receiver<T>,
    /// A result [`Job::failed`] received before [`Job::poll`] asked.
    pending: Option<T>,
    done: bool,
}

impl<T: Send + 'static> Job<T> {
    pub fn spawn(
        work: impl FnOnce() -> T + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Job<T> {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // A receiver gone means nobody waits; the result is dropped.
            if tx.send(work()).is_ok() {
                wake();
            }
        });
        Job {
            rx,
            pending: None,
            done: false,
        }
    }

    /// The result, once: `None` while the work goes on and after the result
    /// was taken. A worker that panicked never answers; see [`Job::failed`].
    pub fn poll(&mut self) -> Option<T> {
        if self.done {
            return None;
        }
        if let Some(value) = self.pending.take() {
            self.done = true;
            return Some(value);
        }
        match self.rx.try_recv() {
            Ok(value) => {
                self.done = true;
                Some(value)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.done = true;
                None
            }
        }
    }

    /// Waits for the result (tests, and work already on a worker).
    pub fn wait(mut self) -> Option<T> {
        if self.done {
            return None;
        }
        self.done = true;
        self.pending.take().or_else(|| self.rx.recv().ok())
    }

    /// Whether the result was taken or will never come.
    pub fn finished(&self) -> bool {
        self.done
    }

    /// Whether the worker ended without a result (it panicked).
    pub fn failed(&mut self) -> bool {
        if self.done || self.pending.is_some() {
            return false;
        }
        match self.rx.try_recv() {
            Ok(value) => {
                self.pending = Some(value);
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn the_result_arrives_once_and_wakes_the_owner() {
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let (go, wait) = channel::<()>();
        let mut job = Job::spawn(
            move || {
                wait.recv().unwrap();
                7
            },
            move || {
                w.fetch_add(1, Ordering::SeqCst);
            },
        );
        assert_eq!(job.poll(), None);
        assert!(!job.finished());
        go.send(()).unwrap();
        while !job.finished() {
            if let Some(v) = job.poll() {
                assert_eq!(v, 7);
            }
            std::thread::yield_now();
        }
        assert_eq!(job.poll(), None);
        // The worker wakes after it has sent, so the result may be here
        // before the wake has run.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while woken.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_worker_that_panics_is_noticed() {
        let mut job: Job<u8> = Job::spawn(|| panic!("on purpose"), || {});
        while !job.failed() {
            std::thread::yield_now();
        }
        assert_eq!(job.poll(), None);
        assert!(job.finished());
    }
}
