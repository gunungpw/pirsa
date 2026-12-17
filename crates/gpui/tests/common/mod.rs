//! Fixtures using the production GPUI Kit window entry point.
#![allow(dead_code)]

use gpui_kit::{
    App, Bounds, Entity, Pixels, Point, Render, Size, TestAppContext, Window, WindowBounds,
    WindowHandle, WindowOptions,
};
use pirsa_gpui::{Root, open_window as open_root_window};

pub fn open_window<V: Render>(
    cx: &mut TestAppContext,
    size: Option<Size<Pixels>>,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> (WindowHandle<Root>, Entity<V>) {
    use std::cell::RefCell;
    use std::rc::Rc;

    // gpui-kit 0.13 opens windows asynchronously; collect the task result
    // through the test scheduler and hand back the opened window.
    type Opened<V> = Result<(gpui_kit::AnyWindowHandle, Entity<V>), String>;
    let collected: Rc<RefCell<Option<Opened<V>>>> = Rc::new(RefCell::new(None));

    cx.update(|cx| {
        let bounds = size.map_or_else(
            || Bounds::maximized(None, cx),
            |size| Bounds {
                origin: Point::default(),
                size,
            },
        );
        let task = open_root_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            cx,
            build,
        );
        let collected = Rc::clone(&collected);
        cx.spawn(async move |_cx| {
            let result = task.await.map_err(|error| error.to_string());
            *collected.borrow_mut() = Some(result);
        })
        .detach();
    });

    cx.run_until_parked();
    let (window, content) = collected
        .borrow_mut()
        .take()
        .expect("test window task completed the open")
        .expect("open test window");
    (window.downcast::<Root>().expect("Pirsa Root"), content)
}

/// Redirects the shared `settings.toml` to a unique temporary file for the
/// lifetime of the guard, so a test can never overwrite the installed
/// launcher's settings. Serialises tests because the path override is
/// process-wide.
#[derive(Debug)]
#[must_use = "the guard resets the config path when dropped"]
pub struct ConfigTestGuard {
    path: std::path::PathBuf,
    _lock: std::sync::MutexGuard<'static, ()>,
}

static CONFIG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static CONFIG_TEST_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl ConfigTestGuard {
    pub fn new() -> Self {
        let lock = CONFIG_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let unique = CONFIG_TEST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "pirsa-test-settings-{}-{unique}.toml",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        pirsa_config::config::set_test_config_path(Some(path.clone()));

        Self { path, _lock: lock }
    }
}

impl Drop for ConfigTestGuard {
    fn drop(&mut self) {
        pirsa_config::config::set_test_config_path(None);
        let _ = std::fs::remove_file(&self.path);
    }
}
