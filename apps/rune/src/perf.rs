//! `MDOW_PERF=1` logs how long opening and switching documents take, from the request to the
//! frame that shows the result. `frames` logs each draw and available presentation feedback;
//! `stages` also traces Rune's frame stages. Times are ms from main, `MDOWSTART` in Unix ns.

use crate::app::Shown;
use std::cell::RefCell;
use std::time::Instant;

pub fn observe(app: rune::App<crate::App>, start: Option<Instant>) -> rune::App<crate::App> {
    let Some(start) = start else {
        return app.on_frame_drawn(|_| bench_frame());
    };
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    eprintln!("MDOWSTART {}", now.saturating_sub(start.elapsed()).as_nanos());
    let mode = std::env::var("MDOW_PERF").unwrap_or_default();
    let frames = matches!(mode.as_str(), "frames" | "stages");
    let ms = move |at: Instant| at.saturating_duration_since(start).as_secs_f64() * 1000.0;
    let mut first = true;
    let mut first_present = true;
    let app = app
        .on_frame_drawn(move |rt| {
            if first || frames {
                first = false;
                let pane = rt.state.tab().pane();
                let kind = match &pane.doc {
                    Shown::Nothing => "welcome",
                    Shown::Unread { .. } => "unread",
                    Shown::Read(d) if d.error.is_some() => "error",
                    Shown::Read(_) => "document",
                };
                eprintln!(
                    "MDOWDRAW {:.3} {kind} {} {} {}",
                    ms(Instant::now()),
                    rt.state.media.loading(),
                    pane.visible.start,
                    pane.visible.end
                );
            }
            frame_drawn();
            bench_frame();
        })
        .on_frame_presented(move |p| {
            if (first_present || frames)
                && let Some(at) = p.presented_at()
            {
                first_present = false;
                eprintln!("MDOWPRESENT {} {:.3}", p.seq(), ms(at));
            }
        });
    let app = if frames {
        app.on_frame_encoded(|e| {
            if e.outcome() == rune::FrameOutcome::Drawn {
                eprintln!(
                    "MDOWFRAME {} {:.3} {:.3}",
                    e.seq(),
                    e.update_ms().unwrap_or_default(),
                    e.encode_ms().unwrap_or_default()
                );
            }
        })
    } else {
        app
    };
    if mode == "stages" {
        app.on_frame_stage(move |e| {
            eprintln!("MDOWSTAGE {:.3} {:?} {:?}", ms(e.at()), e.stage(), e.boundary());
        })
    } else {
        app
    }
}

thread_local! {
    static PENDING: RefCell<Option<(String, Instant)>> = const { RefCell::new(None) };
}

pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MDOW_PERF").is_some())
}

/// Starts timing `label` until the next frame is drawn.
pub fn mark(label: impl Into<String>) {
    if enabled() {
        PENDING.with_borrow_mut(|p| *p = Some((label.into(), Instant::now())));
    }
}

/// Logs a step that finished now.
pub fn note(label: &str, since: Instant) {
    if enabled() {
        eprintln!("MDOWPERF {label} {:.1}ms", since.elapsed().as_secs_f64() * 1000.0);
    }
}

/// Called after each drawn frame.
pub fn frame_drawn() {
    if let Some((label, at)) = PENDING.with_borrow_mut(|p| p.take()) {
        eprintln!("MDOWPERF {label} on screen {:.1}ms", at.elapsed().as_secs_f64() * 1000.0);
    }
}

thread_local! {
    static BENCH: RefCell<Option<(Instant, f64, Vec<Instant>)>> = const { RefCell::new(None) };
}

/// Records the frames drawn over the next `seconds`, then logs their pacing: hitches are
/// frames that took over one and a half refresh intervals.
pub fn bench(seconds: f64) {
    BENCH.with_borrow_mut(|b| *b = Some((Instant::now(), seconds, Vec::new())));
}

pub fn bench_frame() {
    let done = BENCH.with_borrow_mut(|b| {
        let (start, seconds, stamps) = b.as_mut()?;
        stamps.push(Instant::now());
        (start.elapsed().as_secs_f64() > *seconds).then(|| b.take()).flatten()
    });
    let Some((_, _, stamps)) = done else { return };
    let mut gaps: Vec<f64> =
        stamps.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0).collect();
    if gaps.is_empty() {
        return;
    }
    let budget = {
        let mut sorted = gaps.clone();
        sorted.sort_by(f64::total_cmp);
        sorted[sorted.len() / 2]
    };
    let hitches = gaps.iter().filter(|g| **g > budget * 1.5).count();
    let lost: f64 = gaps.iter().filter(|g| **g > budget * 1.5).map(|g| g - budget).sum();
    let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
    gaps.sort_by(f64::total_cmp);
    let pct = |p: f64| gaps[((gaps.len() as f64 - 1.0) * p) as usize];
    eprintln!(
        "MDOWBENCH frames={} budget={budget:.1}ms mean={mean:.2}ms p50={:.2} p95={:.2} p99={:.2} max={:.2} hitches={hitches} lost={lost:.0}ms",
        gaps.len() + 1,
        pct(0.5),
        pct(0.95),
        pct(0.99),
        gaps[gaps.len() - 1],
    );
}
