//! How much a plugin may use, and which limit stopped it.
//!
//! Every limit has a default meant to be far beyond what an honest
//! publisher needs and small enough that a broken or hostile one cannot
//! hang a backup or wear the computer out. The app uses the defaults;
//! tests shrink them.

use std::fmt;
use std::time::Duration;

/// Every limit the sandbox applies, with its default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// The biggest the plugin's memory may grow, in bytes. 64 MB.
    pub memory_bytes: usize,
    /// Work a plugin may do in one call, in Wasmtime's fuel (roughly one
    /// unit per instruction). 5 billion, a few seconds of steady work.
    pub fuel: u64,
    /// The longest one call may take, counting the time Keevoro spends
    /// waiting on the network for it. 5 minutes.
    pub call_time: Duration,
    /// Parts a component may be built from. 16 instances, 4 tables of at
    /// most 20,000 entries, 2 memories.
    pub instances: usize,
    pub tables: usize,
    pub table_entries: usize,
    pub memories: usize,
    /// The biggest `.wasm` file Keevoro will load. 32 MB.
    pub component_bytes: u64,
    /// Requests one call may make. 500.
    pub requests: u32,
    /// The biggest request, body and headers together. 16 MB.
    pub request_bytes: usize,
    /// The biggest answer, body and headers together. 4 MB.
    pub response_bytes: usize,
    /// The longest one request may take. 60 seconds, or less if the call
    /// has less time left.
    pub request_time: Duration,
    /// How many keys the plugin's own storage may hold. 64.
    pub state_keys: usize,
    /// How much it may hold, keys and values together. 64 KB.
    pub state_bytes: usize,
    /// The biggest template file the plugin may read. 8 MB.
    pub template_file_bytes: usize,
    /// The longest log line or progress words, in characters. 500.
    pub log_chars: usize,
    /// How many log lines one call may write. 1,000; after that one line
    /// says the rest were left out.
    pub log_lines: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            memory_bytes: 64 << 20,
            fuel: 5_000_000_000,
            call_time: Duration::from_secs(5 * 60),
            instances: 16,
            tables: 4,
            table_entries: 20_000,
            memories: 2,
            component_bytes: 32 << 20,
            requests: 500,
            request_bytes: 16 << 20,
            response_bytes: 4 << 20,
            request_time: Duration::from_secs(60),
            state_keys: 64,
            state_bytes: 64 << 10,
            template_file_bytes: 8 << 20,
            log_chars: 500,
            log_lines: 1000,
        }
    }
}

/// The limit that stopped a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Limit {
    /// It wanted more memory than it may have.
    Memory { most_bytes: usize },
    /// It worked for too long without finishing.
    Work,
    /// It took longer than a call may, waiting included.
    Time { most: Duration },
    /// It is built from more parts than a plugin may be.
    Parts,
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Limit::Memory { most_bytes } => write!(
                f,
                "wanted more memory than a plugin may use ({})",
                megabytes(*most_bytes as u64)
            ),
            Limit::Work => f.write_str("kept working for too long without finishing"),
            Limit::Time { most } => write!(f, "took longer than the {} a plugin may take", seconds(*most)),
            Limit::Parts => f.write_str("is built from more parts than a plugin may be"),
        }
    }
}

pub(crate) fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1.0 {
        format!("{} MB", (mb * 10.0).round() / 10.0)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

fn seconds(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s >= 120.0 {
        format!("{} minutes", (s / 60.0).round())
    } else if (s - 1.0).abs() < f64::EPSILON {
        "1 second".to_string()
    } else {
        format!("{} seconds", (s * 10.0).round() / 10.0)
    }
}

/// Keeps a store inside [`Limits`], and remembers which one it hit so the
/// trap that follows can be named.
pub(crate) struct Limiter {
    pub(crate) memory_bytes: usize,
    pub(crate) table_entries: usize,
    pub(crate) instances: usize,
    pub(crate) tables: usize,
    pub(crate) memories: usize,
    pub(crate) hit: Option<Limit>,
}

impl Limiter {
    pub(crate) fn new(limits: &Limits) -> Limiter {
        Limiter {
            memory_bytes: limits.memory_bytes,
            table_entries: limits.table_entries,
            instances: limits.instances,
            tables: limits.tables,
            memories: limits.memories,
            hit: None,
        }
    }
}

impl wasmtime::ResourceLimiter for Limiter {
    fn memory_growing(&mut self, _current: usize, desired: usize, _maximum: Option<usize>) -> wasmtime::Result<bool> {
        if desired > self.memory_bytes {
            self.hit = Some(Limit::Memory {
                most_bytes: self.memory_bytes,
            });
            return Ok(false);
        }
        Ok(true)
    }

    fn table_growing(&mut self, _current: usize, desired: usize, _maximum: Option<usize>) -> wasmtime::Result<bool> {
        if desired > self.table_entries {
            self.hit = Some(Limit::Parts);
            return Ok(false);
        }
        Ok(true)
    }

    fn instances(&self) -> usize {
        self.instances
    }

    fn tables(&self) -> usize {
        self.tables
    }

    fn memories(&self) -> usize {
        self.memories
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_limit_says_what_happened_in_plain_words() {
        assert_eq!(
            Limit::Memory { most_bytes: 64 << 20 }.to_string(),
            "wanted more memory than a plugin may use (64 MB)"
        );
        assert_eq!(
            Limit::Time {
                most: Duration::from_secs(300)
            }
            .to_string(),
            "took longer than the 5 minutes a plugin may take"
        );
        assert_eq!(
            Limit::Time {
                most: Duration::from_millis(1500)
            }
            .to_string(),
            "took longer than the 1.5 seconds a plugin may take"
        );
        assert_eq!(megabytes(512), "1 KB");
    }

    #[test]
    fn the_defaults_are_the_documented_ones() {
        let l = Limits::default();
        assert_eq!(l.memory_bytes, 64 << 20);
        assert_eq!(l.call_time, Duration::from_secs(300));
        assert_eq!(l.requests, 500);
        assert_eq!(l.state_keys, 64);
    }
}
