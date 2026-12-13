use super::*;
use pirsa_config::search_scope::SearchScope;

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

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    while tokio::time::Instant::now() < deadline && !handle.status().is_ready() {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(handle.status().is_ready(), "indexer should become ready");

    let hits = handle.search("report".to_owned(), 10).await;
    assert!(hits.iter().any(|hit| hit.name() == "annual-report.txt"));
    assert!(
        hits.iter()
            .any(|hit| hit.name() == "reports" && hit.is_dir())
    );

    let annual = hits
        .iter()
        .find(|hit| hit.name() == "annual-report.txt")
        .unwrap();
    let launched = annual.usage_key().to_owned();
    let expected_label = annual.path().to_string_lossy().into_owned();

    let labels = handle.resolve_labels(vec![launched.clone()]).await;
    assert_eq!(labels.get(&launched), Some(&expected_label));

    handle.record_launch(launched);

    let empty = handle.search(String::new(), 10).await;
    assert_eq!(empty[0].name(), "annual-report.txt");

    handle.reset_usage();
    assert!(
        handle
            .usage_map()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty(),
        "reset_usage should clear the in-memory history immediately"
    );

    handle.shutdown();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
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

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    while tokio::time::Instant::now() < deadline && !handle.status().is_ready() {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(handle.status().is_ready());

    let path = root.join("watcher-probe.txt");
    std::fs::write(&path, b"probe").unwrap();

    let mut visible = false;
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let hits = handle.search("watcher-probe".to_owned(), 10).await;
        if hits.iter().any(|hit| hit.name() == "watcher-probe.txt") {
            visible = true;
            break;
        }
    }
    assert!(visible, "a created file should become searchable");

    std::fs::remove_file(&path).unwrap();
    let mut gone = false;
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let hits = handle.search("watcher-probe".to_owned(), 10).await;
        if !hits.iter().any(|hit| hit.name() == "watcher-probe.txt") {
            gone = true;
            break;
        }
    }
    assert!(gone, "a removed file should leave the snapshot");

    handle.shutdown();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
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
        assert_eq!(receiver.try_recv(), Ok(Vec::new()));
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

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    while tokio::time::Instant::now() < deadline && !handle.status().is_ready() {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(handle.status().is_ready(), "indexer should become ready");

    for index in 0..70 {
        handle.record_launch(format!("file:c:\\bench\\{index}.txt").into());
    }
    handle.record_launch("file:c:\\bench\\final.txt".into());
    handle.shutdown();

    // The worker owns the store lock until its thread exits; reopen
    // once it has released it and verify every coalesced row landed.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let db = loop {
        if let Ok(db) = store::open(&db_path) {
            break db;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "store never reopened"
        );
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    };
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

#[tokio::test]
async fn debounce_flushes_at_a_fixed_deadline_under_continuous_events() {
    let (watch_tx, watch_rx) = mpsc::unbounded_channel();
    let (command_tx, mut command_rx) = mpsc::unbounded_channel();
    spawn_debounce(watch_rx, command_tx);

    let sender = tokio::spawn(async move {
        for index in 0..20 {
            if watch_tx
                .send(vec![PathBuf::from(format!("C:\\root\\file{index}.txt"))])
                .is_err()
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });

    let command = tokio::time::timeout(std::time::Duration::from_millis(1_200), command_rx.recv())
        .await
        .expect("a continuous event stream must still flush on the deadline")
        .expect("the debouncer should send a command");

    match command {
        Command::ApplyPaths(paths) => assert!(!paths.is_empty()),
        _ => panic!("expected ApplyPaths from the debouncer"),
    }

    sender.abort();
}
