use super::*;
use pirsa_config::search_scope::SearchScope;

const WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Waits for the index build to settle via the status watch channel and
/// asserts the outcome is ready (no fixed-sleep polling).
async fn wait_until_ready(handle: &IndexHandle) -> IndexStatus {
    let status = handle
        .wait_until_settled(WAIT)
        .await
        .expect("indexer should settle before the timeout");
    assert!(status.is_ready(), "indexer should become ready: {status:?}");
    status
}

async fn stop_worker(handle: &IndexHandle) {
    assert!(
        handle.shutdown_and_wait(WAIT).await,
        "worker should stop before the timeout"
    );
}

#[tokio::test]
async fn service_scans_searches_and_ranks_launches() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    std::fs::create_dir_all(root.join("reports")).unwrap();
    std::fs::write(root.join("reports").join("annual-report.txt"), b"hello").unwrap();
    std::fs::write(root.join("notes.md"), b"notes").unwrap();

    let scope = SearchScope {
        exclude: Vec::new(),
        skip_dotfiles: false,
        depth: 8,
        ..SearchScope::default()
    };
    let config = IndexConfig {
        roots: vec![root],
        compiled: Arc::new(CompiledScope::new(&scope)),
        fingerprint: 1,
        frecency: FrecencyConfig::default(),
    };
    let handle = start(directory.path().join("index"), config);
    wait_until_ready(&handle).await;

    let hits = handle.search("report".to_owned(), 10).await;
    assert!(hits.iter().any(|hit| hit.name == "annual-report.txt"));
    assert!(hits.iter().any(|hit| hit.name == "reports" && hit.is_dir));

    let annual = hits
        .iter()
        .find(|hit| hit.name == "annual-report.txt")
        .unwrap();
    let launched = annual.item_id.clone();
    let expected_label = annual.display.clone();

    let labels = handle.resolve_labels(vec![launched.clone()]).await;
    assert_eq!(labels.get(&launched), Some(&expected_label));

    handle.record_launch(launched);

    let empty = handle.search(String::new(), 10).await;
    assert_eq!(empty[0].name, "annual-report.txt");

    handle.reset_usage();
    assert!(
        handle
            .usage_map()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty(),
        "reset_usage should clear the in-memory history immediately"
    );

    stop_worker(&handle).await;
}

/// Polls the search for the watcher's effect, but waits on the status watch
/// channel between polls instead of sleeping a fixed interval.
async fn wait_for_search(
    handle: &IndexHandle,
    status_rx: &mut watch::Receiver<IndexStatus>,
    term: &str,
    expected_present: bool,
) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let hits = handle.search(term.to_owned(), 10).await;
        let present = hits.iter().any(|hit| hit.name == "watcher-probe.txt");
        if present == expected_present {
            return true;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return false;
        }
        if tokio::time::timeout(remaining, status_rx.changed())
            .await
            .is_err()
        {
            return false;
        }
    }
}

#[tokio::test]
async fn watcher_updates_the_live_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    std::fs::create_dir_all(&root).unwrap();

    let scope = SearchScope {
        exclude: Vec::new(),
        skip_dotfiles: false,
        depth: 8,
        ..SearchScope::default()
    };
    let config = IndexConfig {
        roots: vec![root.clone()],
        compiled: Arc::new(CompiledScope::new(&scope)),
        fingerprint: 2,
        frecency: FrecencyConfig::default(),
    };
    let handle = start(directory.path().join("index"), config);
    wait_until_ready(&handle).await;

    let mut status_rx = handle.subscribe_status();
    let _ = *status_rx.borrow_and_update();

    let path = root.join("watcher-probe.txt");
    std::fs::write(&path, b"probe").unwrap();
    assert!(
        wait_for_search(&handle, &mut status_rx, "watcher-probe", true).await,
        "a created file should become searchable"
    );

    std::fs::remove_file(&path).unwrap();
    assert!(
        wait_for_search(&handle, &mut status_rx, "watcher-probe", false).await,
        "a removed file should leave the snapshot"
    );

    stop_worker(&handle).await;
}

/// Bounded poll until `name` appears in (or leaves) search results.
async fn wait_for_name(handle: &IndexHandle, name: &str, present: bool) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let hits = handle.search(name.to_owned(), 10).await;
        if hits.iter().any(|hit| hit.name == name) == present {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

#[tokio::test]
async fn update_scope_rescans_under_the_new_roots_without_restart() {
    let directory = tempfile::tempdir().unwrap();
    let root_a = directory.path().join("root-a");
    let root_b = directory.path().join("root-b");
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&root_b).unwrap();
    std::fs::write(root_a.join("alpha-probe.txt"), b"a").unwrap();
    std::fs::write(root_b.join("beta-probe.txt"), b"b").unwrap();

    let scope_a = SearchScope {
        include: vec![root_a.clone()],
        exclude: Vec::new(),
        skip_dotfiles: false,
        depth: 8,
        ..SearchScope::default()
    };
    let handle = start(
        directory.path().join("index"),
        IndexConfig::from_scope(&scope_a),
    );
    wait_until_ready(&handle).await;
    assert!(
        wait_for_name(&handle, "alpha-probe.txt", true).await,
        "the initial scope indexes root-a"
    );

    let scope_b = SearchScope {
        include: vec![root_b.clone()],
        exclude: Vec::new(),
        skip_dotfiles: false,
        depth: 8,
        ..SearchScope::default()
    };
    assert!(
        handle.update_scope(&scope_b),
        "the worker accepts the scope"
    );

    assert!(
        wait_for_name(&handle, "beta-probe.txt", true).await,
        "the live rescan indexes root-b"
    );
    assert!(
        wait_for_name(&handle, "alpha-probe.txt", false).await,
        "the old root leaves the snapshot"
    );

    // Re-applying the running scope is a no-op, not a rebuild.
    assert!(handle.update_scope(&scope_b));
    assert!(handle.status().is_ready());

    // The watcher was restarted on the new roots.
    std::fs::write(root_b.join("gamma-probe.txt"), b"g").unwrap();
    assert!(
        wait_for_name(&handle, "gamma-probe.txt", true).await,
        "the restarted watcher sees new files under root-b"
    );

    stop_worker(&handle).await;
}

#[tokio::test]
async fn worker_channel_closes_after_shutdown() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    std::fs::create_dir_all(&root).unwrap();

    let scope = SearchScope {
        exclude: Vec::new(),
        skip_dotfiles: false,
        depth: 8,
        ..SearchScope::default()
    };
    let config = IndexConfig {
        roots: vec![root],
        compiled: Arc::new(CompiledScope::new(&scope)),
        fingerprint: 4,
        frecency: FrecencyConfig::default(),
    };
    let handle = start(directory.path().join("index"), config);
    assert!(handle.is_worker_alive());

    assert!(
        handle.shutdown_and_wait(WAIT).await,
        "shutdown_and_wait should report the worker exited"
    );
    assert!(
        !handle.is_worker_alive(),
        "the worker channel closes once the worker thread exits"
    );
}

#[test]
fn mailbox_coalesces_queued_searches_to_the_latest() {
    let (tx, mut rx) = mpsc::unbounded_channel::<Command>();
    let mut receivers = Vec::new();
    for term in ["one", "two", "three"] {
        let (reply, receiver) = oneshot::channel();
        receivers.push(receiver);
        tx.send(Command::Search {
            term: term.to_owned(),
            limit: 10,
            cancel: Arc::new(AtomicBool::new(false)),
            reply,
        })
        .unwrap();
    }
    tx.send(Command::Usage(vec![(
        "file:c:\\work\\x.txt".into(),
        UsageStats::default(),
    )]))
    .unwrap();

    let first = match rx.try_recv().unwrap() {
        Command::Search {
            term,
            limit,
            cancel,
            reply,
        } => PendingSearch {
            term,
            limit,
            cancel,
            reply,
        },
        _ => panic!("expected a search command"),
    };
    let mut deferred = VecDeque::new();
    let latest = drain_latest_search(&mut rx, first, &mut deferred);

    assert_eq!(latest.term, "three");
    // Superseded searches are answered immediately with no hits; the
    // newest search's receiver stays open (owned by `latest`).
    for mut receiver in receivers.into_iter().take(2) {
        assert_eq!(receiver.try_recv(), Ok(Vec::<Arc<EntryMeta>>::new()));
    }
    assert!(matches!(deferred.front(), Some(Command::Usage(_))));
}

#[tokio::test]
async fn coalesced_usage_flushes_on_shutdown() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("notes.md"), b"notes").unwrap();
    let db_path = directory.path().join("index");

    let scope = SearchScope {
        exclude: Vec::new(),
        skip_dotfiles: false,
        depth: 8,
        ..SearchScope::default()
    };
    let config = IndexConfig {
        roots: vec![root],
        compiled: Arc::new(CompiledScope::new(&scope)),
        fingerprint: 3,
        frecency: FrecencyConfig::default(),
    };
    let handle = start(db_path.clone(), config);
    wait_until_ready(&handle).await;

    for index in 0..70 {
        handle.record_launch(format!("file:c:\\bench\\{index}.txt").into());
    }
    handle.record_launch("file:c:\\bench\\final.txt".into());
    stop_worker(&handle).await;

    // The worker owns the store lock until its thread exits; once
    // `stop_worker` returns, reopening must succeed deterministically.
    let db = store::open(&db_path).expect("store lock released after shutdown");
    let usage = store::load_usage(&db).unwrap();
    assert_eq!(usage.len(), 71);
    assert!(usage.contains_key("file:c:\\bench\\final.txt"));
}

#[test]
fn scan_with_an_offline_root_is_marked_incomplete() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("notes.md"), b"notes").unwrap();
    let missing = directory.path().join("offline-drive");

    let scope = SearchScope {
        exclude: Vec::new(),
        skip_dotfiles: false,
        depth: 8,
        ..SearchScope::default()
    };
    let config = IndexConfig {
        roots: vec![root, missing],
        compiled: Arc::new(CompiledScope::new(&scope)),
        fingerprint: 1,
        frecency: FrecencyConfig::default(),
    };
    let db_path = directory.path().join("index");

    crate::reindex(db_path.clone(), config).unwrap();

    let db = crate::open_database(&db_path).unwrap();
    assert_eq!(
        store::get_meta(&db, store::META_INDEX_COMPLETE)
            .unwrap()
            .as_deref(),
        Some("0"),
        "a partial scan must stay incomplete so the next launch rescans"
    );
    assert!(!crate::load_entries(&db).unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn debounce_flushes_at_a_fixed_deadline_under_continuous_events() {
    let (watch_tx, watch_rx) = mpsc::unbounded_channel();
    let (command_tx, mut command_rx) = mpsc::unbounded_channel();
    spawn_debounce(watch_rx, command_tx);

    // First event starts the 500 ms deadline.
    watch_tx
        .send(vec![PathBuf::from(r"C:\root\file0.txt")])
        .unwrap();
    tokio::task::yield_now().await;

    tokio::time::advance(std::time::Duration::from_millis(499)).await;
    tokio::task::yield_now().await;
    assert!(
        command_rx.try_recv().is_err(),
        "nothing may flush before the deadline"
    );

    // A continuous stream keeps arriving, but the deadline is measured from
    // the first pending event and must not be postponed.
    watch_tx
        .send(vec![PathBuf::from(r"C:\root\file1.txt")])
        .unwrap();
    tokio::task::yield_now().await;
    tokio::time::advance(std::time::Duration::from_millis(1)).await;
    tokio::task::yield_now().await;

    match command_rx
        .try_recv()
        .expect("the debouncer flushes at the original deadline")
    {
        Command::ApplyPaths(paths) => assert_eq!(paths.len(), 2),
        _ => panic!("expected ApplyPaths from the debouncer"),
    }
}
