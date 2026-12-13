//! Guards the synchronous per-keystroke app ranking on the UI thread
//! (`rank_apps` runs inside `Launcher::update`). The budget question this
//! bench answers: does ranking ~300 apps stay cheap enough to keep on
//! the UI thread, or does it need the off-thread treatment file search
//! already has? Re-measure before quoting numbers from PERFORMANCE.md.

use std::cell::Cell;
use std::collections::HashMap;
use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use pirsa_core::search::rank_apps;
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
                "Start Menu".to_owned(),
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
    // rank_apps caches by (generation, slice); bump the generation every
    // iteration so the bench measures the cold ranking path a keystroke
    // pays on a cache miss, not the cached fast path.
    let generation = Cell::new(0_u64);

    criterion.bench_function("rank_apps/empty_query", |bench| {
        bench.iter(|| {
            generation.set(generation.get() + 1);
            black_box(rank_apps(
                black_box(&apps),
                black_box(""),
                black_box(&usage),
                black_box(&config),
                generation.get(),
                black_box(24),
            ))
        });
    });
    criterion.bench_function("rank_apps/exact_word", |bench| {
        bench.iter(|| {
            generation.set(generation.get() + 1);
            black_box(rank_apps(
                black_box(&apps),
                black_box("alpha"),
                black_box(&usage),
                black_box(&config),
                generation.get(),
                black_box(24),
            ))
        });
    });
    criterion.bench_function("rank_apps/fuzzy", |bench| {
        bench.iter(|| {
            generation.set(generation.get() + 1);
            black_box(rank_apps(
                black_box(&apps),
                black_box("alpah"),
                black_box(&usage),
                black_box(&config),
                generation.get(),
                black_box(24),
            ))
        });
    });
}

criterion_group!(benches, bench_rank_apps);
criterion_main!(benches);
