//! A callback may have to reacquire the interpreter lock before a reader
//! can stop. Join while Python still runs, even when globals, cycles or a
//! daemon thread keep a batch alive past the end of the program.
use super::exception;
use doctwill::{Batch, BatchItem, Result};
use pyo3::{exceptions::PyRuntimeError, prelude::*};
use std::process;
use std::{
    sync::{Arc, Condvar, Mutex, PoisonError, Weak},
    time::Duration,
};

trait Close: Send + Sync {
    fn close(&self);
}

type Reader<T> = Mutex<Option<Batch<T>>>;

// A reader may already be waiting to enter Python. Update its permission
// while we still hold the GIL. Never block on a concurrent shutdown join.
fn update<T>(reader: &Reader<T>, f: impl FnOnce(&Batch<T>)) {
    if let Ok(guard) = reader.try_lock()
        && let Some(batch) = guard.as_ref()
    {
        f(batch);
    }
}

impl<T: Send> Close for Reader<T> {
    fn close(&self) {
        // Keep this lock until the join ends so that a concurrent shutdown
        // also waits for it. Every caller is detached from Python.
        let mut reader = self.lock().unwrap_or_else(PoisonError::into_inner);
        *reader = None;
    }
}

// Weak registrations do not extend the life of a generator. None after exit
// prevents a daemon from creating a new batch while the others are closing.
struct Registry {
    open: Option<Vec<Weak<dyn Close>>>,
    detached: usize,
}

// Python owns one registry per process. A child must never access a lock
// inherited from a vanished thread, even to clear the list.
#[pyclass(frozen)]
struct Shutdown {
    registry: Mutex<Registry>,
    joined: Condvar,
}

#[cfg(unix)]
#[pyfunction]
fn reset(py: Python<'_>) -> PyResult<()> {
    py.import("doctwill._native")?
        .setattr("_shutdown", Shutdown::new())
}

impl Shutdown {
    fn new() -> Self {
        Self {
            registry: Mutex::new(Registry {
                open: Some(Vec::new()),
                detached: 0,
            }),
            joined: Condvar::new(),
        }
    }

    fn current(py: Python<'_>) -> PyResult<Py<Self>> {
        Ok(py
            .import("doctwill._native")?
            .getattr("_shutdown")?
            .extract()?)
    }
}

// A daemon consumer can still be returning from py.detach when the last
// worker has exited. Wait for it to reacquire Python too. CPython 3.10–3.12
// otherwise calls pthread_exit inside the Rust frame during finalization.
struct Attached<'a>(&'a Shutdown);

impl<'a> Attached<'a> {
    fn enter(shutdown: &'a Shutdown) -> Option<Self> {
        let mut registry = shutdown
            .registry
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        registry.open.as_ref()?;
        registry.detached += 1;
        Some(Self(shutdown))
    }
}

impl Drop for Attached<'_> {
    fn drop(&mut self) {
        let mut registry = self
            .0
            .registry
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        registry.detached -= 1;
        if registry.detached == 0 {
            self.0.joined.notify_one();
        }
    }
}

#[pyfunction]
fn close_batches(py: Python<'_>) -> PyResult<()> {
    let shutdown = Shutdown::current(py)?;
    let shutdown = shutdown.get();
    let open: Vec<_> = shutdown
        .registry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .open
        .take()
        .into_iter()
        .flatten()
        .filter_map(|weak| weak.upgrade())
        .collect();
    py.detach(move || {
        for reader in open {
            reader.close();
        }
        let registry = shutdown
            .registry
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        drop(
            shutdown
                .joined
                .wait_while(registry, |state| state.detached != 0)
                .unwrap_or_else(PoisonError::into_inner),
        );
    });
    Ok(())
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add("_shutdown", Shutdown::new())?;
    #[cfg(unix)]
    {
        let kwargs = pyo3::types::PyDict::new(module.py());
        kwargs.set_item("after_in_child", wrap_pyfunction!(reset, module)?)?;
        module
            .py()
            .import("os")?
            .call_method("register_at_fork", (), Some(&kwargs))?;
    }
    let close = wrap_pyfunction!(close_batches, module)?;
    module
        .py()
        .import("atexit")?
        .call_method1("register", (close,))?;
    Ok(())
}

pub(super) struct Stream<T: Send> {
    reader: Option<Arc<Reader<T>>>,
    shutdown: Py<Shutdown>,
    owner: u32,
}

impl<T: Send + 'static> Stream<T> {
    pub(super) fn start(
        py: Python<'_>,
        make: impl FnOnce() -> Result<Batch<T>> + Send,
    ) -> PyResult<Self> {
        let shutdown = Shutdown::current(py)?;
        let state = shutdown.get();
        let _active =
            Attached::enter(state).ok_or_else(|| PyRuntimeError::new_err("Python is exiting"))?;
        let reader = py.detach(move || {
            // Publish atomically with starting the threads. No reader can
            // appear between taking the exit list and the final join.
            let mut registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let list = registry
                .open
                .as_mut()
                .ok_or_else(|| PyRuntimeError::new_err("Python is exiting"))?;
            let reader = Arc::new(Mutex::new(Some(make().map_err(exception)?)));
            list.retain(|weak| weak.strong_count() != 0);
            list.push(Arc::downgrade(&(reader.clone() as Arc<dyn Close>)));
            Ok::<_, PyErr>(reader)
        })?;
        drop(_active);
        Ok(Self {
            reader: Some(reader),
            shutdown,
            owner: process::id(),
        })
    }

    pub(super) fn close(&self, py: Python<'_>) {
        if self.owner == process::id()
            && let Some(_active) = Attached::enter(self.shutdown.get())
        {
            let reader = self.reader.as_ref().unwrap();
            update(reader, Batch::cancel);
            py.detach(|| reader.close());
        }
    }

    pub(super) fn next(&self, py: Python<'_>) -> PyResult<Option<BatchItem<T>>> {
        if self.owner != process::id() {
            return Err(PyRuntimeError::new_err(
                "cannot read a batch inherited across fork",
            ));
        }
        let reader = self.reader.as_ref().unwrap();
        update(reader, |batch| batch.outside(false));
        loop {
            let Some(_active) = Attached::enter(self.shutdown.get()) else {
                return Ok(None);
            };
            let item = py.detach(|| {
                let mut reader = reader.lock().unwrap_or_else(PoisonError::into_inner);
                match reader.as_mut() {
                    Some(batch) => batch.next_timeout(Duration::from_millis(50)),
                    None => Ok(None),
                }
            });
            if let Err(error) = py.check_signals() {
                self.close(py);
                return Err(error);
            }
            if let Ok(item) = item {
                if !matches!(item, Some(Ok(_))) {
                    self.close(py);
                } else {
                    update(reader, |batch| batch.outside(true));
                }
                return item.transpose().map_err(exception);
            }
        }
    }
}

impl<T: Send> Drop for Stream<T> {
    fn drop(&mut self) {
        let Some(reader) = self.reader.take() else {
            return;
        };
        if self.owner != process::id() {
            // No worker or OS thread handle from the parent is valid here.
            std::mem::forget(reader);
            return;
        }
        // Both explicit close and the exit hook have already joined in
        // the common case. An early break may leave a callback running.
        if !reader.try_lock().is_ok_and(|reader| reader.is_none())
            && let Some(_active) = Attached::enter(self.shutdown.get())
        {
            update(&reader, Batch::cancel);
            Python::try_attach(|py| py.detach(|| reader.close()));
        }
    }
}
