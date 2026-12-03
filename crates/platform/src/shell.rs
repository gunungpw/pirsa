//! Dedicated Start Menu scan worker.
//!
//! Start Menu enumeration is blocking shell work, so it runs on its own
//! long-lived thread. Results are returned through a one-shot channel; the UI
//! applies generation checks so a slow result cannot overwrite a newer one.

use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use tokio::sync::oneshot;

use pirsa_config::util::log;
use pirsa_core::ScanResult;

use super::apps;

static SCAN_JOBS: OnceLock<Sender<oneshot::Sender<ScanResult>>> = OnceLock::new();

/// Starts the scan worker eagerly. Safe to call more than once.
pub fn start() {
    let _ = scan_sender();
}

/// Scans the Start Menu on the scan worker.
pub async fn scan() -> ScanResult {
    let (reply, receiver) = oneshot::channel();

    if scan_sender().send(reply).is_err() {
        return failed_scan("the scan worker is not running");
    }

    match receiver.await {
        Ok(result) => result,
        Err(error) => {
            log(format!("scan reply failed: {error}"));
            failed_scan("the scan worker stopped before finishing")
        }
    }
}

fn scan_sender() -> &'static Sender<oneshot::Sender<ScanResult>> {
    SCAN_JOBS.get_or_init(|| start_worker("pirsa-scan", run_scans))
}

fn start_worker<T: Send + 'static>(
    thread_name: &'static str,
    run: impl FnOnce(Receiver<T>) + Send + 'static,
) -> Sender<T> {
    let (sender, receiver) = mpsc::channel();
    let spawn = thread::Builder::new()
        .name(thread_name.to_owned())
        .spawn(move || run(receiver));

    if let Err(error) = spawn {
        log(format!("could not start the {thread_name} worker: {error}"));
    }

    sender
}

fn run_scans(receiver: Receiver<oneshot::Sender<ScanResult>>) {
    log("scan worker started");

    while let Ok(reply) = receiver.recv() {
        let started = Instant::now();
        // A panic while talking to the shell must not kill the worker: report
        // an empty index so the UI leaves its "indexing" state.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(apps::scan))
            .unwrap_or_else(|_| {
                log("shell scan panicked; returning an empty index");
                failed_scan("the shell worker panicked")
            });
        let count = result.apps.len();

        if reply.send(result).is_err() {
            log("scan result dropped (request already cancelled)");
        }

        log(format!(
            "shell scan finished in {:?} ({count} apps)",
            started.elapsed()
        ));
    }

    log("scan worker stopped");
}

fn failed_scan(message: &str) -> ScanResult {
    ScanResult {
        apps: Vec::new(),
        warning: Some(format!("Applications could not be indexed: {message}.")),
    }
}
