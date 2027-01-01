//! Shared bounded log writer and escape helper for external compat adapters.
//!
//! Pure std I/O with private mode-0600 append files; included by path in the
//! standalone `pikes-compat-hypr` and `pikes-compat-lua` binaries.
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub fn log_escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push('?'),
            c => out.push(c),
        }
        if out.len() >= 640 {
            out.push('…');
            break;
        }
    }
    out
}

pub struct Logger {
    file: Option<File>,
    written: usize,
    max_bytes: usize,
    escape: bool,
}

impl Logger {
    pub fn new(path: Option<&Path>, max_bytes: usize, escape: bool) -> Self {
        let file = path.and_then(|path| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(path)
                .ok()
        });
        let written = file
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .map(|meta| meta.len() as usize)
            .unwrap_or(0)
            .min(max_bytes);
        Self {
            file,
            written,
            max_bytes,
            escape,
        }
    }

    pub fn log(&mut self, line: &str) {
        if self.written >= self.max_bytes {
            return;
        }
        let text = if self.escape {
            format!("{}\n", log_escape(line))
        } else {
            let clean: String = line
                .chars()
                .filter(|ch| !ch.is_control())
                .take(240)
                .collect();
            format!("{clean}\n")
        };
        let allowed = (self.max_bytes - self.written).min(text.len());
        let mut cut = allowed;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        if cut == 0 {
            return;
        }
        if let Some(file) = self.file.as_mut() {
            if file.write_all(&text.as_bytes()[..cut]).is_ok() {
                let _ = file.flush();
                self.written += cut;
            }
        } else {
            let _ = std::io::stderr().write_all(&text.as_bytes()[..cut]);
        }
    }
}
