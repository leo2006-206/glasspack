//! The user's settings: `~/.config/glasspack/config.toml` (or under `$XDG_CONFIG_HOME`). Options on the command line come first.
//!
//! ```text
//! threads = 8
//! memory = "2G"
//! backend = "xz:6"
//! [commands]                      # programs glasspack may run as a backend: how to pack = how to unpack
//! "brotli -q 9" = "brotli -d"
//! ```
//!
//! An archive only names its command. What runs is what stands here, and nothing runs that does not stand here word for word.
use crate::{backend::Cmd, plan, util::*};
use std::{collections::BTreeMap, path::PathBuf, sync::{Arc, OnceLock}};

#[derive(Default, Debug)]
pub struct Config { pub threads: Option<usize>, pub memory: Option<usize>, pub backend: Option<String>, /** Names that this version does not know: a later one may. */ pub unknown: Vec<String>, commands: BTreeMap<String, Arc<Cmd>> }

pub fn path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?; Some(dir.join("glasspack/config.toml"))
}
fn shown() -> String { path().map_or("~/.config/glasspack/config.toml".into(), |p| p.display().to_string()) }

/// A setting that is not known stops nothing: a later glasspack that uses the same file may know it.
pub fn note() -> Option<String> {
    let u = &get().ok()?.unknown; if u.is_empty() { return None } let names = u.iter().map(|n| format!("'{n}'")).collect::<Vec<_>>().join(", ");
    Some(format!("{}: {names} {} that this glasspack does not know, and {} left out", shown(), if u.len() == 1 { "is a setting" } else { "are settings" }, if u.len() == 1 { "was" } else { "were" }))
}
pub fn get() -> Result<&'static Config> {
    static C: OnceLock<std::result::Result<Config, String>> = OnceLock::new();
    C.get_or_init(|| match path().map(std::fs::read_to_string) {
        None => Ok(Config::default()), Some(Ok(s)) => parse(&s),
        Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()), Some(Err(e)) => Err(e.to_string()),
    }).as_ref().map_err(|e| Error::new("config", format!("{}: {e}", shown())).fix("it may hold: threads = 8, memory = \"2G\", backend = \"zstd:9\" (or \"small\"), and [commands] with lines like \"brotli -q 9\" = \"brotli -d\""))
}

fn parse(s: &str) -> std::result::Result<Config, String> {
    let words = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let mut c = Config::default(); let t: toml::Table = s.parse().map_err(|e: toml::de::Error| e.to_string().trim_end().to_string())?;
    for (k, v) in &t {
        let want = |what: &str| format!("{k} must be {what}");
        match k.as_str() {
            "threads" => c.threads = Some(v.as_integer().filter(|n| *n > 0).ok_or_else(|| want("a number from 1"))? as usize),
            "memory" => c.memory = Some(plan::parse_size(v.as_str().ok_or_else(|| want("a size like \"2G\""))?)?),
            "backend" => c.backend = Some(v.as_str().ok_or_else(|| want("a name like \"zstd:9\""))?.into()),
            "commands" => for (k, v) in v.as_table().ok_or_else(|| want("a section"))? {
                let (pack, unpack) = (words(k), words(v.as_str().unwrap_or("")));
                if pack.is_empty() || unpack.is_empty() { return Err(format!("the command \"{k}\" needs the command that unpacks, e.g. \"brotli -q 9\" = \"brotli -d\"")) }
                c.commands.insert(k.clone(), Arc::new(Cmd { text: k.clone(), pack, unpack }));
            },
            _ => c.unknown.push(k.clone()),
        }
    }
    Ok(c)
}

/// The command with this text, if the user allows it.
pub fn command(text: &str) -> Result<Arc<Cmd>> {
    if let Some(c) = get()?.commands.get(text) { return Ok(c.clone()) }
    Err(Error::new("command-not-allowed", format!("the backend is the command '{}', which your config does not name", text.escape_debug()))
        .fix(format!("if you trust it, name it in {} under [commands], with the command that unpacks, e.g. \"brotli -q 9\" = \"brotli -d\"", shown())))
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn settings() {
        let c = parse("threads = 3\nmemory = \"1.5G\"\nbackend = \"xz:2\"\n[commands]\n\"gzip -9\" = \"gzip -d\"\n").unwrap();
        assert_eq!((c.threads, c.memory, c.backend.as_deref()), (Some(3), Some(3 << 29), Some("xz:2"))); assert_eq!(c.commands["gzip -9"].unpack, ["gzip", "-d"]);
        for bad in ["threads = 0", "threads = \"x\"", "memory = 5", "[commands]\n\"a\" = \"\"", "[commands]\n\"\" = \"a\"", "x"] { assert!(parse(bad).is_err(), "{bad}") }
        let c = parse("threads = 2\nspeed = 1\n[colours]\na = 1\n").unwrap(); assert_eq!((c.threads, c.unknown), (Some(2), vec!["colours".to_string(), "speed".into()]));
    }
}
