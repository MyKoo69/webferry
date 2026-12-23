//! Engine-neutral IndexedDB key representation shared between Gecko and Blink codecs.

/// Decoded IndexedDB key (primary key or index key).
#[derive(Debug, Clone, PartialEq)]
pub enum IdbKey {
    Number(f64),
    Date(f64),
    String(String),
    Binary(Vec<u8>),
    Array(Vec<IdbKey>),
}

impl IdbKey {
    /// Compact human-readable preview for logs and the X-Ray inspector.
    pub fn short_display(&self) -> String {
        match self {
            IdbKey::Number(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            IdbKey::Date(ms) => format!("Date({ms:.0})"),
            IdbKey::String(s) => {
                if s.chars().count() > 28 {
                    let head: String = s.chars().take(25).collect();
                    format!("\"{head}…\"")
                } else {
                    format!("\"{s}\"")
                }
            }
            IdbKey::Binary(b) => format!("Bin({}B)", b.len()),
            IdbKey::Array(items) => {
                let parts: Vec<String> = items.iter().take(3).map(IdbKey::short_display).collect();
                if items.len() > 3 {
                    format!("[{}, …]", parts.join(", "))
                } else {
                    format!("[{}]", parts.join(", "))
                }
            }
        }
    }
}
