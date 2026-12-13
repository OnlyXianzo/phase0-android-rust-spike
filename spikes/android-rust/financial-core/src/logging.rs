use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use once_cell::sync::OnceCell;
use parking_lot::RwLock;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::{Event, Subscriber};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;

/// Foreign-implemented logging callback so Rust logs reach Kotlin and JS in order.
#[uniffi::export(foreign)]
pub trait LogSink: Send + Sync {
    fn on_log(&self, line: String);
}

static LOG_SINK: RwLock<Option<Arc<dyn LogSink>>> = RwLock::new(None);
static TRACING_INIT: OnceCell<()> = OnceCell::new();

thread_local! {
    static THREAD_CORR_ID: RefCell<String> = const { RefCell::new(String::new()) };
    static IN_LOG_CALLBACK: Cell<bool> = const { Cell::new(false) };
    static BENCHMARK_QUIET: Cell<bool> = const { Cell::new(false) };
}

/// Sets the correlation ID for the current worker thread so spans/events carry JS action context.
#[uniffi::export]
pub fn set_correlation_id(corr_id: String) {
    THREAD_CORR_ID.with(|cell| {
        *cell.borrow_mut() = corr_id;
    });
}

/// Returns the current thread's correlation ID (or `"rust"` if unset).
pub fn current_corr_id() -> String {
    THREAD_CORR_ID.with(|cell| {
        let s = cell.borrow();
        if s.is_empty() {
            "rust".to_string()
        } else {
            s.clone()
        }
    })
}

/// RAII guard for propagating a correlation ID inside spawned Rust threads.
#[allow(dead_code)]
pub struct CorrScope {
    prev: String,
}

#[allow(dead_code)]
impl CorrScope {
    pub fn enter(corr_id: impl Into<String>) -> Self {
        let prev = THREAD_CORR_ID.with(|cell| {
            let old = cell.borrow().clone();
            *cell.borrow_mut() = corr_id.into();
            old
        });
        Self { prev }
    }
}

impl Drop for CorrScope {
    fn drop(&mut self) {
        let prev = std::mem::take(&mut self.prev);
        THREAD_CORR_ID.with(|cell| {
            *cell.borrow_mut() = prev;
        });
    }
}

/// Suppresses verbose per-op logs inside tight benchmark loops to avoid distorting timings.
#[allow(dead_code)]
pub struct QuietBenchScope {
    prev: bool,
}

#[allow(dead_code)]
impl QuietBenchScope {
    pub fn enter() -> Self {
        let prev = BENCHMARK_QUIET.with(|c| {
            let old = c.get();
            c.set(true);
            old
        });
        Self { prev }
    }
}

impl Drop for QuietBenchScope {
    fn drop(&mut self) {
        BENCHMARK_QUIET.with(|c| c.set(self.prev));
    }
}

pub fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn current_thread_tag() -> String {
    format!("{:?}", std::thread::current().id())
}

fn dispatch_line(line: String) {
    let is_reentrant = IN_LOG_CALLBACK.with(|flag| {
        if flag.get() {
            true
        } else {
            flag.set(true);
            false
        }
    });
    if is_reentrant {
        return;
    }

    let sink = { LOG_SINK.read().clone() };
    if let Some(cb) = sink {
        cb.on_log(line);
    } else if cfg!(test) {
        eprintln!("{line}");
    }

    IN_LOG_CALLBACK.with(|flag| flag.set(false));
}

#[derive(Default)]
struct FieldCollector {
    fn_target: Option<String>,
    event_kind: Option<String>,
    corr_override: Option<String>,
    details: Vec<(String, String)>,
}

impl Visit for FieldCollector {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let name = field.name();
        let val = format!("{value:?}");
        match name {
            "fn_target" => self.fn_target = Some(val.trim_matches('"').to_string()),
            "event_kind" => self.event_kind = Some(val.trim_matches('"').to_string()),
            "corr" => self.corr_override = Some(val.trim_matches('"').to_string()),
            _ => self.details.push((name.to_string(), val)),
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        let name = field.name();
        match name {
            "fn_target" => self.fn_target = Some(value.to_string()),
            "event_kind" => self.event_kind = Some(value.to_string()),
            "corr" => self.corr_override = Some(value.to_string()),
            _ => self.details.push((name.to_string(), value.to_string())),
        }
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.details
            .push((field.name().to_string(), value.to_string()));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.details
            .push((field.name().to_string(), value.to_string()));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.details
            .push((field.name().to_string(), value.to_string()));
    }
}

struct SpanMeta {
    name: String,
}

struct Phase0Layer;

impl<S> Layer<S> for Phase0Layer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id) {
            let mut collector = FieldCollector::default();
            attrs.record(&mut collector);
            let name = collector
                .fn_target
                .unwrap_or_else(|| attrs.metadata().name().to_string());
            span.extensions_mut().insert(SpanMeta { name });
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let level_str = match *event.metadata().level() {
            tracing::Level::TRACE => "TRACE",
            tracing::Level::DEBUG => "DEBUG",
            tracing::Level::INFO => "INFO",
            tracing::Level::WARN => "WARN",
            tracing::Level::ERROR => "ERROR",
        };
        if BENCHMARK_QUIET.with(|c| c.get()) && !matches!(level_str, "WARN" | "ERROR") {
            return;
        }

        let mut collector = FieldCollector::default();
        event.record(&mut collector);

        let corr = collector.corr_override.unwrap_or_else(current_corr_id);
        let span_target = ctx
            .lookup_current()
            .and_then(|span| span.extensions().get::<SpanMeta>().map(|m| m.name.clone()));

        let target = collector
            .fn_target
            .or(span_target)
            .unwrap_or_else(|| event.metadata().target().to_string());
        let kind = collector.event_kind.unwrap_or_else(|| "STEP".to_string());

        let mut details_buf = String::new();
        for (idx, (k, v)) in collector.details.iter().enumerate() {
            if idx > 0 {
                details_buf.push(' ');
            }
            let _ = write!(details_buf, "{k}={v}");
        }
        if !details_buf.is_empty() {
            details_buf.push(' ');
        }
        let _ = write!(details_buf, "thread={}", current_thread_tag());

        let line = format!(
            "[{}] [{}] [LAYER:RUST] [corr={}] {} {} {{{}}}",
            now_millis(),
            level_str,
            corr,
            target,
            kind,
            details_buf
        );
        dispatch_line(line);
    }
}

/// Initializes the global Rust tracing subscriber and stores the Kotlin `LogSink` callback.
#[uniffi::export]
pub fn init_logging(callback: Arc<dyn LogSink>) -> Result<(), crate::FinancialError> {
    {
        let mut slot = LOG_SINK.write();
        *slot = Some(callback);
    }
    ensure_tracing_initialized();
    tracing::info!(
        fn_target = "financial_core::init_logging",
        event_kind = "EXIT",
        status = "log_sink_attached"
    );
    Ok(())
}

/// Ensures host tests and pre-init Rust calls still emit tracing events cleanly.
pub fn ensure_tracing_initialized() {
    TRACING_INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::registry()
            .with(LevelFilter::DEBUG)
            .with(Phase0Layer);
        let _ = tracing::subscriber::set_global_default(subscriber);
    });
}

/// Structured RAII trace span for exported Rust functions (`ENTER` + `EXIT` / `ERROR` + `duration_us`).
pub struct FnTrace {
    fn_target: &'static str,
    start: Instant,
    completed: bool,
    _span: tracing::span::EnteredSpan,
}

impl FnTrace {
    pub fn enter(fn_target: &'static str, args_redacted: &str) -> Self {
        ensure_tracing_initialized();
        let span = tracing::debug_span!("rust_fn", fn_target = fn_target).entered();
        tracing::debug!(
            fn_target = fn_target,
            event_kind = "ENTER",
            args = args_redacted
        );
        Self {
            fn_target,
            start: Instant::now(),
            completed: false,
            _span: span,
        }
    }

    #[allow(dead_code)]
    pub fn step(&self, details: &str) {
        tracing::debug!(
            fn_target = self.fn_target,
            event_kind = "STEP",
            details = details
        );
    }

    pub fn finish<T, E: std::fmt::Display>(
        mut self,
        res: Result<T, E>,
        summary: &str,
    ) -> Result<T, E> {
        self.completed = true;
        let duration_us = self.start.elapsed().as_micros() as u64;
        match &res {
            Ok(_) => {
                tracing::debug!(
                    fn_target = self.fn_target,
                    event_kind = "EXIT",
                    result = summary,
                    duration_us = duration_us
                );
            }
            Err(err) => {
                tracing::error!(
                    fn_target = self.fn_target,
                    event_kind = "ERROR",
                    error = %err,
                    duration_us = duration_us
                );
            }
        }
        res
    }
}

impl Drop for FnTrace {
    fn drop(&mut self) {
        if !self.completed {
            let duration_us = self.start.elapsed().as_micros() as u64;
            tracing::warn!(
                fn_target = self.fn_target,
                event_kind = "EXIT",
                result = "aborted_early",
                duration_us = duration_us
            );
        }
    }
}

/// Small bounded helper kept purely for unit tests verifying log ring behavior if needed.
#[allow(dead_code)]
pub fn push_bounded(buf: &mut VecDeque<String>, item: String, max_len: usize) {
    if buf.len() >= max_len {
        buf.pop_front();
    }
    buf.push_back(item);
}
