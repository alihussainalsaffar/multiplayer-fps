//! Connection history: remembers the servers we joined under short aliases so
//! the next session is one click (or one keystroke) away.
//!
//! Stored as a tiny tab separated file so it stays readable and needs no
//! dependency: one `alias<TAB>address<TAB>last_used` line per host, most
//! recently used first.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::protocol::DEFAULT_PORT;

/// How many hosts we keep; older ones fall off the end.
const MAX_ENTRIES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub alias: String,
    pub address: String,
    /// Unix seconds of the last successful connection.
    pub last_used: u64,
}

#[derive(Debug, Clone)]
pub struct History {
    entries: Vec<Host>,
    path: PathBuf,
}

impl History {
    /// Load the history from the user's home directory. Never fails: a missing
    /// or corrupt file simply means "no hosts yet".
    pub fn load() -> History {
        History::load_from(&History::path())
    }

    /// Load from an explicit path (used by the tests).
    pub fn load_from(path: &Path) -> History {
        let mut entries = Vec::new();
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines() {
                // A half written or hand edited line must not sink the rest.
                if let Some(host) = parse_line(line) {
                    entries.push(host);
                }
            }
        }
        // The file should already be in order, but do not trust it.
        entries.sort_by_key(|h| std::cmp::Reverse(h.last_used));
        entries.truncate(MAX_ENTRIES);
        History {
            entries,
            path: path.to_path_buf(),
        }
    }

    /// Write back to the path we were loaded from. Best effort: losing the
    /// history is never a reason to interrupt a game.
    pub fn save(&self) {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() && fs::create_dir_all(parent).is_err() {
                return;
            }
        }
        let mut text = String::new();
        for host in &self.entries {
            text.push_str(&format!(
                "{}\t{}\t{}\n",
                host.alias, host.address, host.last_used
            ));
        }
        let _ = fs::write(&self.path, text);
    }

    /// Most recently used first.
    pub fn entries(&self) -> &[Host] {
        &self.entries
    }

    /// Turn user input (an alias or a raw address) into a `host:port` string.
    /// An alias wins over treating the text as a hostname, so a saved `lan`
    /// never gets resolved as a DNS name.
    pub fn resolve(&self, input: &str) -> Option<String> {
        let input = input.trim();
        if input.is_empty() {
            return None;
        }
        if let Some(host) = self.find(input) {
            return normalise(&host.address);
        }
        normalise(input)
    }

    /// Record a successful connection. A blank alias is fine: the address then
    /// stands in as its own name.
    pub fn remember(&mut self, alias: &str, address: &str) {
        let address = clean(address);
        if address.is_empty() {
            return;
        }
        let alias = clean(alias);
        let alias = if alias.is_empty() {
            address.clone()
        } else {
            alias
        };

        self.entries
            .retain(|host| !host.alias.eq_ignore_ascii_case(&alias));
        // Front insertion keeps the list most recently used first even when
        // several entries share the same one second timestamp.
        self.entries.insert(
            0,
            Host {
                alias,
                address,
                last_used: now(),
            },
        );
        self.entries.truncate(MAX_ENTRIES);
    }

    pub fn forget(&mut self, alias: &str) {
        let alias = clean(alias);
        self.entries
            .retain(|host| !host.alias.eq_ignore_ascii_case(&alias));
    }

    /// `~/.maze-wars/hosts.tsv`, or the current directory when the home
    /// directory is unknown.
    pub fn path() -> PathBuf {
        let home = std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .or_else(|| std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()));
        match home {
            Some(home) => PathBuf::from(home).join(".maze-wars").join("hosts.tsv"),
            None => PathBuf::from(".maze-wars").join("hosts.tsv"),
        }
    }

    fn find(&self, alias: &str) -> Option<&Host> {
        self.entries
            .iter()
            .find(|host| host.alias.eq_ignore_ascii_case(alias))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// Strip the separators our file format reserves, then trim.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse_line(line: &str) -> Option<Host> {
    let mut fields = line.split('\t');
    let alias = fields.next()?.trim();
    let address = fields.next()?.trim();
    let last_used: u64 = fields.next()?.trim().parse().ok()?;
    if alias.is_empty() || address.is_empty() {
        return None;
    }
    Some(Host {
        alias: alias.to_string(),
        address: address.to_string(),
        last_used,
    })
}

/// Append the default port when the text carries none, and reject anything
/// that is plainly not a host (spaces, empty parts, a non numeric port).
fn normalise(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    match text.rsplit_once(':') {
        Some((host, port)) => {
            let port: u16 = port.parse().ok()?;
            if port == 0 || !is_host(host) {
                return None;
            }
            Some(format!("{host}:{port}"))
        }
        None => {
            if !is_host(text) {
                return None;
            }
            Some(format!("{text}:{DEFAULT_PORT}"))
        }
    }
}

fn is_host(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unique scratch file per test; the tests run in parallel threads.
    fn temp_path(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir()
            .join("mfps-hosts-tests")
            .join(format!("{tag}-{}-{stamp}.tsv", std::process::id()))
    }

    fn cleanup(path: &Path) {
        let _ = fs::remove_file(path);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let path = temp_path("roundtrip");
        let mut history = History::load_from(&path);
        assert!(history.entries().is_empty());
        history.remember("lan", "192.168.1.5:34254");
        history.remember("home", "10.0.0.2:5000");
        history.save();

        let reloaded = History::load_from(&path);
        assert_eq!(reloaded.entries().len(), 2);
        // Most recently used first.
        assert_eq!(reloaded.entries()[0].alias, "home");
        assert_eq!(reloaded.entries()[0].address, "10.0.0.2:5000");
        assert_eq!(reloaded.entries()[1].alias, "lan");
        cleanup(&path);
    }

    #[test]
    fn resolves_alias_ignoring_case() {
        let path = temp_path("alias-case");
        let mut history = History::load_from(&path);
        history.remember("LAN", "192.168.1.5:34254");
        assert_eq!(history.resolve("lan").as_deref(), Some("192.168.1.5:34254"));
        assert_eq!(
            history.resolve("  LaN  ").as_deref(),
            Some("192.168.1.5:34254")
        );
        // An alias replaces the entry with the same name instead of doubling it.
        history.remember("lan", "192.168.1.9");
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.resolve("LAN").as_deref(), Some("192.168.1.9:34254"));
        cleanup(&path);
    }

    #[test]
    fn appends_the_default_port() {
        let path = temp_path("default-port");
        let history = History::load_from(&path);
        assert_eq!(
            history.resolve("192.168.1.5"),
            Some(format!("192.168.1.5:{DEFAULT_PORT}"))
        );
        assert_eq!(
            history.resolve("localhost"),
            Some(format!("localhost:{DEFAULT_PORT}"))
        );
        assert_eq!(
            history.resolve("192.168.1.5:5000").as_deref(),
            Some("192.168.1.5:5000")
        );
        cleanup(&path);
    }

    #[test]
    fn rejects_junk_input() {
        let path = temp_path("junk");
        let history = History::load_from(&path);
        assert!(history.resolve("").is_none());
        assert!(history.resolve("   ").is_none());
        assert!(history.resolve("not an address").is_none());
        assert!(history.resolve("192.168.1.5:port").is_none());
        assert!(history.resolve("192.168.1.5:99999").is_none());
        assert!(history.resolve(":34254").is_none());
        cleanup(&path);
    }

    #[test]
    fn caps_the_history_and_drops_the_oldest() {
        let path = temp_path("cap");
        let mut history = History::load_from(&path);
        for index in 0..(MAX_ENTRIES + 3) {
            history.remember(&format!("host{index}"), &format!("10.0.0.{index}:34254"));
        }
        assert_eq!(history.entries().len(), MAX_ENTRIES);
        assert_eq!(
            history.entries()[0].alias,
            format!("host{}", MAX_ENTRIES + 2)
        );
        // The three least recently used are gone (checked on the entries: a
        // bare `host0` would otherwise still resolve as a plain hostname).
        let aliases: Vec<&str> = history
            .entries()
            .iter()
            .map(|host| host.alias.as_str())
            .collect();
        assert!(!aliases.contains(&"host0"));
        assert!(!aliases.contains(&"host2"));
        assert!(aliases.contains(&"host3"));
        cleanup(&path);
    }

    #[test]
    fn skips_corrupt_lines() {
        let path = temp_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "good\t10.0.0.1:34254\t120\n\
             missing-fields\n\
             bad\t10.0.0.2:34254\tnot-a-number\n\
             \t10.0.0.3:34254\t99\n\
             older\t10.0.0.4:34254\t100\n",
        )
        .unwrap();

        let history = History::load_from(&path);
        assert_eq!(history.entries().len(), 2);
        assert_eq!(history.entries()[0].alias, "good");
        assert_eq!(history.entries()[1].alias, "older");
        cleanup(&path);
    }

    #[test]
    fn blank_alias_stores_the_address_as_its_own_name() {
        let path = temp_path("blank-alias");
        let mut history = History::load_from(&path);
        history.remember("", "10.0.0.7:34254");
        assert_eq!(history.entries()[0].alias, "10.0.0.7:34254");
        assert_eq!(
            history.resolve("10.0.0.7:34254").as_deref(),
            Some("10.0.0.7:34254")
        );
        cleanup(&path);
    }

    #[test]
    fn forget_removes_an_entry_and_tabs_are_sanitised() {
        let path = temp_path("forget");
        let mut history = History::load_from(&path);
        history.remember("my\tlan\n", "10.0.0.8:34254");
        assert_eq!(history.entries()[0].alias, "mylan");
        history.save();

        // The sanitised alias survives a round trip, so the file stays parsable.
        assert_eq!(History::load_from(&path).entries().len(), 1);
        history.forget("MYLAN");
        assert!(history.entries().is_empty());
        history.save();
        assert!(History::load_from(&path).entries().is_empty());
        cleanup(&path);
    }

    #[test]
    fn path_lives_under_the_home_directory() {
        let path = History::path();
        assert!(path.ends_with(Path::new(".maze-wars").join("hosts.tsv")));
    }
}
