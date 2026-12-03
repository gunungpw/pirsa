//! Long-lived worker that extracts icons off the UI thread.

use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use tokio::sync::oneshot;

use pirsa_config::util::log;
use pirsa_core::{AppEntry, Icon};

use crate::com::ComApartment;
use crate::extract;

struct IconRequest {
    apps: Vec<AppEntry>,
    reply: oneshot::Sender<Vec<(String, Icon)>>,
}

static ICON_JOBS: OnceLock<Sender<IconRequest>> = OnceLock::new();

/// Extracts icons on the icon worker, dropping earlier batches still queued.
pub async fn extract_icons(apps: Vec<AppEntry>) -> Vec<(String, Icon)> {
    if apps.is_empty() {
        return Vec::new();
    }

    let (reply, receiver) = oneshot::channel();

    if icon_sender().send(IconRequest { apps, reply }).is_err() {
        log("could not send the icon request to the icon worker");
        return Vec::new();
    }

    match receiver.await {
        Ok(icons) => icons,
        Err(error) => {
            log(format!("icon reply failed: {error}"));
            Vec::new()
        }
    }
}

fn icon_sender() -> &'static Sender<IconRequest> {
    ICON_JOBS.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();

        if let Err(error) = thread::Builder::new()
            .name("pirsa-icons".to_owned())
            .spawn(move || run_icons(receiver))
        {
            log(format!("could not start the pirsa-icons worker: {error}"));
        }

        sender
    })
}

fn run_icons(receiver: Receiver<IconRequest>) {
    let com = ComApartment::new();

    if com.is_initialized() {
        log("icon worker started (STA)");
    } else {
        log(format!(
            "icon worker COM initialization failed: HRESULT {:#x}",
            com.status()
        ));
    }

    while let Ok(mut request) = receiver.recv() {
        // If a rescan queued another icon batch while this one was waiting,
        // only the newest batch matters; dropping the older request cancels
        // its receiver in the UI.
        while let Ok(newer) = receiver.try_recv() {
            request = newer;
        }

        let started = Instant::now();
        let icons =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| extract(&request.apps)))
                .unwrap_or_else(|_| {
                    log("icon extraction panicked; returning no icons");
                    Vec::new()
                });
        let count = icons.len();

        if request.reply.send(icons).is_err() {
            log("icon result dropped (request already cancelled)");
        }

        log(format!(
            "shell icon extraction finished in {:?} ({count} icons)",
            started.elapsed()
        ));
    }

    log("icon worker stopped");
}
