//! The single API worker thread.
//!
//! Jobs run strictly one at a time, in submission order, so an action taken
//! while another request is in flight is queued — never dropped. A job that
//! panics is reported as [`JobResult::Crashed`] and the worker keeps going.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::app::{Job, JobResult, execute};
use crate::calendar::CalendarBackend;

/// Name of the worker thread (the panic hook stays quiet for it: its panics
/// are reported in the status bar instead of garbling the terminal).
pub const WORKER_THREAD: &str = "tcali-worker";

/// Start the worker. `make` builds the backend on the worker thread and gets
/// a sender for progress messages.
pub fn spawn<F, B>(make: F) -> (Sender<Job>, Receiver<JobResult>)
where
    F: FnOnce(Sender<JobResult>) -> B + Send + 'static,
    B: CalendarBackend + 'static,
{
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let (res_tx, res_rx) = mpsc::channel::<JobResult>();
    thread::Builder::new()
        .name(WORKER_THREAD.into())
        .spawn(move || {
            let mut backend = make(res_tx.clone());
            for job in job_rx {
                let result = catch_unwind(AssertUnwindSafe(|| execute(&mut backend, job)))
                    .unwrap_or_else(|p| JobResult::Crashed(panic_message(p.as_ref())));
                if res_tx.send(result).is_err() {
                    break;
                }
            }
        })
        .expect("spawn worker thread");
    (job_tx, res_rx)
}

fn panic_message(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "worker crashed".into())
}
