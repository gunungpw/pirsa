//! Guards the synchronous per-keystroke app ranking on the UI thread
//! (`rank_apps` runs inside `Launcher::update`). The budget question this
//! bench answers: does ranking ~300 apps stay cheap enough to keep on
//! the UI thread, or does it need the off-thread treatment file search
//! already has? Re-measure before quoting any numbers (they go stale).

use std::collections::HashMap;
use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use pirsa_core::search::{AppIndex, rank_apps};
use pirsa_core::{AppEntry, LaunchTarget};
use pirsa_rank::frecency::{FrecencyConfig, UsageStats};

const WORDS: [&str; 16] = [
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
    "kilo", "lima", "mike", "november", "oscar", "papa",
];

fn build_apps(count: usize) -> Vec<AppEntry> {
    (0..count)
        .map(|index| {
            AppEntry::new(
                format!("Application {} {}", WORDS[index % WORDS.len()], index),
                LaunchTarget::Shell(format!("test:app{index}")),
            )
        })
        .collect()
}

fn bench_rank_apps(criterion: &mut Criterion) {
    let apps = build_apps(300);
    let mut usage = HashMap::new();
    for app in apps.iter().step_by(3) {
        usage.insert(
            app.item_id().clone(),
            UsageStats {
                launch_count: 3,
                first_seen: 1_000_000,
                last_used: 2_000_000,
            },
        );
    }
    let config = FrecencyConfig::default();
    // The index is built once per scan in production (`apply_scan`), so
    // build it here outside the loop: this measures the per-keystroke
    // ranking path, which is the UI-thread budget question.
    let app_index = AppIndex::new(&apps);

    criterion.bench_function("rank_apps/empty_query", |bench| {
        bench.iter(|| {
            black_box(rank_apps(
                black_box(&apps),
                black_box(&app_index),
                black_box(""),
                black_box(&usage),
                black_box(&config),
                black_box(24),
            ))
        });
    });
    criterion.bench_function("rank_apps/exact_word", |bench| {
        bench.iter(|| {
            black_box(rank_apps(
                black_box(&apps),
                black_box(&app_index),
                black_box("alpha"),
                black_box(&usage),
                black_box(&config),
                black_box(24),
            ))
        });
    });
    criterion.bench_function("rank_apps/fuzzy", |bench| {
        bench.iter(|| {
            black_box(rank_apps(
                black_box(&apps),
                black_box(&app_index),
                black_box("alpah"),
                black_box(&usage),
                black_box(&config),
                black_box(24),
            ))
        });
    });
}

criterion_group!(benches, bench_rank_apps);
criterion_main!(benches);
