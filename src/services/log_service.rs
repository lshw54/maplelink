//! Log file management — structured logging with size-based rotation.
//!
//! Uses `tracing` + `tracing-subscriber` for structured output and
//! `rolling-file` for size-based file rotation (10 MB max, 5 retained files).
//! Both a console (stdout) layer and a file layer are composed together
//! so that development output is preserved alongside persistent log files.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use regex::Regex;
use rolling_file::{BasicRollingFileAppender, RollingConditionBasic};
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use crate::runtime::{AppEvent, AppRuntime, LogEntry};

/// Background writer guard kept alive until explicit shutdown (e.g., Café Mode wipe),
/// so Windows releases the `maplelink.log` handle cleanly before deleting `log_dir`.
static LOG_GUARD: LazyLock<Mutex<Option<tracing_appender::non_blocking::WorkerGuard>>> =
    LazyLock::new(|| Mutex::new(None));

/// Flush and close the background file log writer so `maplelink.log` can be
/// deleted cleanly on Windows (e.g., during Café Mode wipe).
pub fn shutdown_logging() {
    if let Ok(mut guard) = LOG_GUARD.lock() {
        let _ = guard.take();
    }
}

static RE_SECRET_KV: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(\b(?:bfWebToken|WebToken|web_token|SecretCode|skey|pSKey|akey|otp|password|passwd|auth_key)\s*[=:]\s*)([^\s;,&\x22'\r\n]+)",
    )
    .unwrap()
});
static RE_BEANFUN_ARGS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(\bBeanFun\s+)(\S+)(\s+)(\S+)").unwrap());
static RE_GAME_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(T9|HK)[a-zA-Z0-9]{6,}\b").unwrap());
static RE_LONG_HEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9a-fA-F]{24,}\b").unwrap());
static RE_EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[\w.+-]+@[\w-]+\.[\w.-]+\b").unwrap());

/// Scrub sensitive credentials (OTPs, session tokens, SecretCode, BeanFun launch args,
/// emails, game IDs) using UTF-8 char-boundary-safe slicing so disk logs and the
/// in-memory ring buffer never persist raw secrets.
pub fn redact_secrets(input: &str) -> String {
    let s = RE_SECRET_KV.replace_all(input, |caps: &regex::Captures| {
        format!("{}[REDACTED]", &caps[1])
    });
    let s = RE_BEANFUN_ARGS.replace_all(&s, |caps: &regex::Captures| {
        format!("{}[REDACTED]{}[REDACTED]", &caps[1], &caps[3])
    });
    let s = RE_GAME_ID.replace_all(&s, |caps: &regex::Captures| {
        let m = &caps[0];
        let chars: Vec<char> = m.chars().collect();
        if chars.len() >= 6 {
            let head: String = chars[..4].iter().collect();
            let tail: String = chars[chars.len() - 2..].iter().collect();
            format!("{head}***{tail}")
        } else {
            "***".to_string()
        }
    });
    let s = RE_LONG_HEX.replace_all(&s, |caps: &regex::Captures| {
        let m = &caps[0];
        let chars: Vec<char> = m.chars().collect();
        if chars.len() >= 12 {
            let head: String = chars[..6].iter().collect();
            let tail: String = chars[chars.len() - 4..].iter().collect();
            format!("{head}***{tail}")
        } else {
            "***".to_string()
        }
    });
    let s = RE_EMAIL.replace_all(&s, |caps: &regex::Captures| {
        let m = &caps[0];
        if let Some((local, domain)) = m.split_once('@') {
            let prefix: String = local.chars().take(2).collect();
            format!("{prefix}***@{domain}")
        } else {
            "***".to_string()
        }
    });
    s.into_owned()
}

/// Wrapper writer that redacts secrets before handing formatted log lines to the
/// underlying rolling file writer.
struct RedactingWriter<W> {
    inner: W,
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        let scrubbed = redact_secrets(&text);
        self.inner.write_all(scrubbed.as_bytes())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// In-memory ring buffer holding the most recent log entries for instant
/// zero-I/O rendering in the native GPUI Debug Console.
const RING_CAP: usize = 1000;
static RECENT_LOGS: LazyLock<Mutex<VecDeque<LogEntry>>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(RING_CAP)));

/// Return a snapshot of the in-memory recent log entries.
pub fn snapshot_recent_logs() -> Vec<LogEntry> {
    RECENT_LOGS
        .lock()
        .map(|q| q.iter().cloned().collect())
        .unwrap_or_default()
}

/// Clear the in-memory log buffer (used by the Debug Console's Clear button).
pub fn clear_recent_logs() {
    if let Ok(mut q) = RECENT_LOGS.lock() {
        q.clear();
    }
}

struct RingBufferLayer;

struct MessageVisitor {
    message: String,
    fields: Vec<String>,
}

impl tracing::field::Visit for MessageVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            self.fields.push(format!("{}={value:?}", field.name()));
        }
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_string();
        } else {
            self.fields.push(format!("{}={value}", field.name()));
        }
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for RingBufferLayer {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let meta = event.metadata();
        let mut visitor = MessageVisitor {
            message: String::new(),
            fields: Vec::new(),
        };
        event.record(&mut visitor);

        let full_msg = if visitor.fields.is_empty() {
            visitor.message
        } else if visitor.message.is_empty() {
            visitor.fields.join(" ")
        } else {
            format!("{} ({})", visitor.message, visitor.fields.join(", "))
        };

        let entry = LogEntry {
            timestamp: chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
            level: meta.level().as_str().to_string(),
            target: meta.target().to_string(),
            message: redact_secrets(&full_msg),
        };

        if let Ok(mut q) = RECENT_LOGS.lock() {
            if q.len() >= RING_CAP {
                q.pop_front();
            }
            q.push_back(entry.clone());
        }

        if let Some(rt) = AppRuntime::global() {
            rt.emit(AppEvent::Log(entry));
        }
    }
}

/// Maximum log file size in bytes (10 MB).
const MAX_FILE_SIZE_BYTES: u64 = 10 * 1024 * 1024;

/// Number of historical log files to retain.
const MAX_RETAINED_FILES: usize = 5;

/// Log file name inside the log directory.
const LOG_FILE_NAME: &str = "maplelink.log";

/// Custom timer that formats timestamps in local time using chrono.
///
/// `tracing-subscriber`'s default timer uses UTC. This timer uses
/// `chrono::Local::now()` so log timestamps match the user's system clock.
struct LocalTimer;

impl tracing_subscriber::fmt::time::FormatTime for LocalTimer {
    fn format_time(&self, w: &mut tracing_subscriber::fmt::format::Writer<'_>) -> std::fmt::Result {
        let now = chrono::Local::now();
        write!(w, "{}", now.format("%Y-%m-%dT%H:%M:%S%.6f%:z"))
    }
}

/// Initialise the global tracing subscriber with both console and file layers.
///
/// The file layer writes structured log entries (timestamp, level, module,
/// message) to `<log_dir>/maplelink.log` with size-based rotation.
/// The console layer writes to stdout for development convenience.
///
/// # Errors
///
/// Returns an error if the log directory cannot be created or the file
/// appender fails to initialise.
pub fn init_logging(log_dir: &Path) -> Result<(), String> {
    // Ensure the log directory exists.
    std::fs::create_dir_all(log_dir).map_err(|e| e.to_string())?;

    let log_file_path = log_dir.join(LOG_FILE_NAME);

    // Size-based rolling file appender: rotates at 10 MB, keeps 5 old files.
    let rolling_condition = RollingConditionBasic::new().max_size(MAX_FILE_SIZE_BYTES);
    let file_appender =
        BasicRollingFileAppender::new(log_file_path, rolling_condition, MAX_RETAINED_FILES)
            .map_err(|e| e.to_string())?;

    // Wrap in redacting + non-blocking writer so secrets are scrubbed on disk
    // and logging never blocks the caller.
    let (non_blocking, guard) = tracing_appender::non_blocking(RedactingWriter {
        inner: file_appender,
    });

    // Store the guard so shutdown_logging() can flush & close `maplelink.log`
    // before Café Mode deletes `log_dir`.
    if let Ok(mut slot) = LOG_GUARD.lock() {
        *slot = Some(guard);
    }

    // Environment-based filter: honours RUST_LOG, defaults to "info".
    let env_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    // File layer — structured format with local timestamp, level, module, message.
    let file_layer = fmt::layer()
        .with_writer(non_blocking)
        .with_ansi(false)
        .with_timer(LocalTimer)
        .with_target(true)
        .with_level(true)
        .with_thread_ids(false)
        .with_thread_names(false);

    // Console layer — coloured output for development.
    let console_layer = fmt::layer()
        .with_writer(std::io::stdout)
        .with_timer(LocalTimer)
        .with_target(true)
        .with_level(true);

    tracing_subscriber::registry()
        .with(env_filter)
        .with(file_layer)
        .with(console_layer)
        .with(RingBufferLayer)
        .init();

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use proptest::prelude::*;
    use tracing::Level;
    use tracing_subscriber::fmt::MakeWriter;
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::{fmt, layer::SubscriberExt};

    /// Helper macro to emit a tracing event at a given level with a literal target.
    /// Since `tracing::event!` requires a literal target, we use a fixed target
    /// and embed the dynamic module name inside the message for verification.
    macro_rules! emit_at_level {
        ($level:expr, $msg:expr) => {
            match $level {
                Level::TRACE => tracing::trace!(target: "test_module", "{}", $msg),
                Level::DEBUG => tracing::debug!(target: "test_module", "{}", $msg),
                Level::INFO  => tracing::info!(target: "test_module", "{}", $msg),
                Level::WARN  => tracing::warn!(target: "test_module", "{}", $msg),
                Level::ERROR => tracing::error!(target: "test_module", "{}", $msg),
            }
        };
    }

    /// Shared buffer writer for capturing tracing output in tests.
    #[derive(Clone)]
    struct BufWriter {
        buf: Arc<Mutex<Vec<u8>>>,
    }

    impl BufWriter {
        fn new() -> Self {
            Self {
                buf: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn contents(&self) -> String {
            let lock = self.buf.lock().unwrap();
            String::from_utf8_lossy(&lock).to_string()
        }
    }

    impl io::Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.buf.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for BufWriter {
        type Writer = BufWriter;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// Emit a log event at the given level with a fixed target and message,
    /// capturing the formatted output into the provided buffer writer.
    ///
    /// The target is fixed to `"test_module"` because `tracing::event!` requires
    /// a string literal for the `target:` parameter. The property test verifies
    /// that the formatter includes the target in the output.
    fn emit_and_capture(level: Level, message: &str, writer: &BufWriter) -> String {
        let layer = fmt::layer()
            .with_writer(writer.clone())
            .with_ansi(false)
            .with_target(true)
            .with_level(true)
            .with_thread_ids(false)
            .with_thread_names(false);

        let subscriber = tracing_subscriber::registry()
            .with(layer.with_filter(tracing_subscriber::filter::LevelFilter::TRACE));

        tracing::subscriber::with_default(subscriber, || {
            emit_at_level!(level, message);
        });

        writer.contents()
    }

    /// Strategy that produces one of the five tracing levels.
    fn arb_level() -> impl Strategy<Value = Level> {
        prop_oneof![
            Just(Level::TRACE),
            Just(Level::DEBUG),
            Just(Level::INFO),
            Just(Level::WARN),
            Just(Level::ERROR),
        ]
    }

    /// Strategy for non-empty log messages (printable ASCII, 1–200 chars).
    fn arb_message() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9 _.,:;!?()\\-]{1,200}"
    }

    // Feature: maplelink-rewrite, Property 10: Structured log entry format
    //
    // For any log entry produced by the Logger, the formatted output shall
    // contain a timestamp, a log level (one of trace/debug/info/warn/error),
    // the originating module name, and the message body.
    //
    // **Validates: Requirements 7.1, 7.6**
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn prop_structured_log_contains_all_fields(
            level in arb_level(),
            message in arb_message(),
        ) {
            let writer = BufWriter::new();
            let output = emit_and_capture(level, &message, &writer);

            // 1. Timestamp — tracing_subscriber::fmt with LocalTimer includes a
            //    local-time timestamp, e.g. "2024-01-15T18:30:00.123456+08:00".
            //    We check for a date-like pattern with 'T' separator.
            prop_assert!(
                output.contains('T'),
                "log output must contain a timestamp (T separator), got: {}",
                output
            );

            // 2. Level — the output must contain the level string (TRACE/DEBUG/INFO/WARN/ERROR).
            let level_str = match level {
                Level::TRACE => "TRACE",
                Level::DEBUG => "DEBUG",
                Level::INFO  => "INFO",
                Level::WARN  => "WARN",
                Level::ERROR => "ERROR",
            };
            prop_assert!(
                output.contains(level_str),
                "log output must contain level '{}', got: {}",
                level_str,
                output
            );

            // 3. Module / target — the output must contain the target string.
            //    We use a fixed target "test_module" because tracing macros
            //    require literal targets. This verifies the formatter includes
            //    the originating module name in the output.
            prop_assert!(
                output.contains("test_module"),
                "log output must contain target 'test_module', got: {}",
                output
            );

            // 4. Message — the output must contain the message body.
            prop_assert!(
                output.contains(&message),
                "log output must contain message '{}', got: {}",
                message,
                output
            );
        }
    }
}
