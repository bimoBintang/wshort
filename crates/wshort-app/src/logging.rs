//! Logging: rotating file writer + path redaction.
//!
//! Rotation is by size with a UTC epoch-day in the file name (daily bucket, no chrono
//! dependency). Redaction runs on the way out, so a path can never reach the log even
//! if a caller forgets to scrub it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use tracing_subscriber::fmt::MakeWriter;

#[derive(Debug, Clone)]
pub struct Redactor {
    home: Option<String>,
}

impl Redactor {
    #[must_use]
    pub fn new(home: Option<PathBuf>) -> Self {
        Self {
            home: home.map(|p| p.to_string_lossy().into_owned()),
        }
    }

    #[must_use]
    pub fn redact(&self, input: &str) -> String {
        let Some(home) = &self.home else {
            return input.to_string();
        };
        if home.is_empty() {
            return input.to_string();
        }
        let mut out = input.replace(home.as_str(), "~");
        if home.contains('\\') {
            out = out.replace(&home.replace('\\', "/"), "~");
        } else {
            out = out.replace(&home.replace('/', "\\"), "~");
        }
        out
    }
}

struct State {
    file: Option<File>,
    day: u64,
    seq: u32,
    bytes: u64,
}

pub struct RotatingWriter {
    dir: PathBuf,
    max_bytes: u64,
    max_files: u32,
    redactor: Redactor,
    state: Mutex<State>,
}

impl RotatingWriter {
    pub fn new(dir: PathBuf, max_bytes: u64, max_files: u32, redactor: Redactor) -> Self {
        Self {
            dir,
            max_bytes: max_bytes.max(1024),
            max_files: max_files.max(1),
            redactor,
            state: Mutex::new(State {
                file: None,
                day: 0,
                seq: 0,
                bytes: 0,
            }),
        }
    }

    fn open_next(&self, state: &mut State) -> io::Result<()> {
        let day = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() / 86_400);
        if state.day != day {
            state.day = day;
            state.seq = 0;
        } else if state.file.is_some() {
            state.seq += 1;
        }

        fs::create_dir_all(&self.dir)?;
        let path = self.path_for(state.day, state.seq);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        state.bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
        state.file = Some(file);
        self.prune(state.day);
        Ok(())
    }

    fn path_for(&self, day: u64, seq: u32) -> PathBuf {
        self.dir.join(format!("wshort-{day}-{seq:03}.log"))
    }

    fn prune(&self, day: u64) {
        let mut files: Vec<(u64, u32, PathBuf)> = Vec::new();
        if let Ok(read) = fs::read_dir(&self.dir) {
            for entry in read.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(rest) = name
                    .strip_prefix("wshort-")
                    .and_then(|r| r.strip_suffix(".log"))
                {
                    let mut parts = rest.split('-');
                    if let (Some(d), Some(s)) = (parts.next(), parts.next()) {
                        if let (Ok(d), Ok(s)) = (d.parse::<u64>(), s.parse::<u32>()) {
                            files.push((d, s, entry.path()));
                        }
                    }
                }
            }
        }
        files.sort();
        let excess = files.len().saturating_sub(self.max_files as usize);
        for (_, _, path) in files.into_iter().take(excess) {
            let _ = fs::remove_file(path);
        }
        let _ = day;
    }

    fn write_bytes(&self, buf: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        let redacted = self.redactor.redact(&text);
        let bytes = redacted.as_bytes();

        let mut state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("log writer poisoned"))?;

        if state.file.is_none() || state.bytes + bytes.len() as u64 > self.max_bytes {
            self.open_next(&mut state)?;
        }

        if let Some(file) = state.file.as_mut() {
            file.write_all(bytes)?;
            state.bytes += bytes.len() as u64;
        }
        Ok(buf.len())
    }
}

impl Write for RotatingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_bytes(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Ok(mut state) = self.state.lock() {
            if let Some(file) = state.file.as_mut() {
                file.flush()?;
            }
        }
        Ok(())
    }
}

pub struct WriterRef<'a>(&'a RotatingWriter);

impl Write for WriterRef<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write_bytes(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Ok(mut state) = self.0.state.lock() {
            if let Some(file) = state.file.as_mut() {
                file.flush()?;
            }
        }
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for RotatingWriter {
    type Writer = WriterRef<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        WriterRef(self)
    }
}

#[must_use]
pub fn level_of(name: wshort_config::LogLevel) -> tracing::Level {
    match name {
        wshort_config::LogLevel::Error => tracing::Level::ERROR,
        wshort_config::LogLevel::Warn => tracing::Level::WARN,
        wshort_config::LogLevel::Info => tracing::Level::INFO,
        wshort_config::LogLevel::Debug => tracing::Level::DEBUG,
        wshort_config::LogLevel::Trace => tracing::Level::TRACE,
    }
}

/// Install the global subscriber. Returns an error only if called twice.
pub fn init(dir: &Path, cfg: &wshort_config::LoggingConfig) -> Result<(), String> {
    let redactor = Redactor::new(
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from),
    );
    let writer = RotatingWriter::new(
        dir.to_path_buf(),
        cfg.max_file_size_mb.saturating_mul(1024 * 1024),
        cfg.max_files,
        if cfg.redact_paths {
            redactor
        } else {
            Redactor::new(None)
        },
    );

    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .with_max_level(level_of(cfg.level))
        .try_init()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn redacts_home_prefix() {
        let r = Redactor::new(Some(PathBuf::from("/Users/apple")));
        assert_eq!(
            r.redact("/Users/apple/wshort/config.toml"),
            "~/wshort/config.toml"
        );
        assert_eq!(r.redact("no path here"), "no path here");
    }

    #[test]
    fn redaction_is_noop_without_home() {
        let r = Redactor::new(None);
        assert_eq!(r.redact("/Users/apple/x"), "/Users/apple/x");
    }

    #[test]
    fn writer_rotates_and_prunes() {
        let dir = tempfile::tempdir().unwrap();
        let writer = RotatingWriter::new(dir.path().to_path_buf(), 1024, 2, Redactor::new(None));

        for _ in 0..6 {
            let mut w = WriterRef(&writer);
            w.write_all(&vec![b'x'; 600]).unwrap();
        }

        let files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            files.len() <= 2,
            "expected pruning to 2 files, got {files:?}"
        );
    }

    #[test]
    fn writer_creates_directory() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a/b/c");
        let writer = RotatingWriter::new(nested.clone(), 4096, 3, Redactor::new(None));
        let mut w = WriterRef(&writer);
        w.write_all(b"hello").unwrap();
        assert!(nested.exists());
    }
}
