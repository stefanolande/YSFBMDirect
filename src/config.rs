//! Reads `YSFBMDirect.conf` (the INI format of Python `configparser`).

use log::LevelFilter;
use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;
use ysf::Callsign;

/// The gateway configuration.
#[derive(Debug, Clone)]
pub struct Config {
    pub callsign: Callsign,
    pub bm_password: String,
    /// `server_ip` (an IP address or a host name) and `bm_port`.
    pub server: (String, u16),
    pub ysf_port: u16,
    pub default_tg: u32,
    /// The DG-ID that maps to `default_tg`.
    pub default_dg_id: u8,
    /// Zero means off.
    pub back_to_default: Duration,
    pub show_dgid_callsign: bool,
    /// Zero means off.
    pub silence_period: Duration,
    pub dgid_to_tg: BTreeMap<u8, u32>,
    pub log_level: LevelFilter,
}

/// Section name to its `(key, value)` pairs, in file order.
type Ini = BTreeMap<String, Vec<(String, String)>>;

fn read_ini(text: &str) -> Ini {
    let mut ini = Ini::new();
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_string();
            ini.entry(section.clone()).or_default();
            continue;
        }
        if let Some(at) = line.find([':', '=']) {
            let key = line[..at].trim().to_lowercase();
            let value = line[at + 1..].trim().replace("%%", "%");
            ini.entry(section.clone()).or_default().push((key, value));
        }
    }
    ini
}

fn get<'a>(ini: &'a Ini, section: &str, key: &str) -> Option<&'a str> {
    ini.get(section)?
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn req<'a>(ini: &'a Ini, section: &str, key: &str) -> Result<&'a str, String> {
    get(ini, section, key).ok_or_else(|| format!("[{section}] {key}: missing"))
}

fn num<T: FromStr>(ini: &Ini, section: &str, key: &str) -> Result<T, String> {
    req(ini, section, key)?
        .parse()
        .map_err(|_| format!("[{section}] {key}: invalid number"))
}

fn level(s: &str) -> Result<LevelFilter, String> {
    match s.to_lowercase().as_str() {
        "warning" => Ok(LevelFilter::Warn),
        "critical" => Ok(LevelFilter::Error),
        other => other
            .parse()
            .map_err(|_| format!("[LOG] loglevel: unknown level {s}")),
    }
}

/// Parses and validates the config text.
pub fn parse(text: &str) -> Result<Config, String> {
    let ini = read_ini(text);
    let callsign = Callsign::new(req(&ini, "CONNECTION", "callsign")?)
        .map_err(|e| format!("[CONNECTION] callsign: {e}"))?;

    let mut dgid_to_tg = BTreeMap::new();
    for (k, v) in ini.get("DGID-TO-TG").into_iter().flatten() {
        let dg: u8 = k
            .parse()
            .ok()
            .filter(|d| *d <= 127)
            .ok_or_else(|| format!("[DGID-TO-TG] {k}: DG-ID must be 0..=127"))?;
        let tg: u32 = v
            .parse()
            .map_err(|_| format!("[DGID-TO-TG] {k}: invalid TG {v}"))?;
        if dgid_to_tg.values().any(|t| *t == tg) {
            return Err(format!("[DGID-TO-TG] TG {tg} is on more than one DG-ID"));
        }
        dgid_to_tg.insert(dg, tg);
    }
    if dgid_to_tg.is_empty() {
        return Err("[DGID-TO-TG]: no DG-ID mapping".into());
    }

    let default_tg: u32 = num(&ini, "TG", "default_tg")?;
    let default_dg_id = *dgid_to_tg
        .iter()
        .find(|(_, tg)| **tg == default_tg)
        .ok_or_else(|| format!("[TG] default_tg: TG {default_tg} is not in [DGID-TO-TG]"))?
        .0;
    let opt = |key, default: &'static str| get(&ini, "TG", key).unwrap_or(default);

    Ok(Config {
        callsign,
        bm_password: req(&ini, "CONNECTION", "bm_password")?.to_string(),
        server: (
            req(&ini, "CONNECTION", "server_ip")?.to_string(),
            num(&ini, "CONNECTION", "bm_port")?,
        ),
        ysf_port: num(&ini, "CONNECTION", "ysf_port")?,
        default_tg,
        default_dg_id,
        back_to_default: Duration::from_secs(60 * num::<u64>(&ini, "TG", "back_to_default_time")?),
        show_dgid_callsign: opt("show_dgid_callsign", "false").eq_ignore_ascii_case("true"),
        silence_period: Duration::from_secs(
            opt("tg_change_silence_period", "0")
                .parse()
                .map_err(|_| "[TG] tg_change_silence_period: invalid number".to_string())?,
        ),
        dgid_to_tg,
        log_level: level(req(&ini, "LOG", "loglevel")?)?,
    })
}

/// Reads and parses the config file.
pub fn load(path: &Path) -> Result<Config, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::LevelFilter;
    use std::time::Duration;

    const EXAMPLE: &str = include_str!("../YSFBMDirect.conf.example");
    const ITALY: &str = include_str!("../YSFBMDirect.conf.example-italy");

    fn assert_example(c: &Config) {
        assert_eq!(c.callsign, ysf::Callsign::new("CALLSIGN").unwrap());
        assert_eq!(c.bm_password, "PASSWORD");
        assert_eq!(c.server, ("80.211.95.98".to_string(), 42001));
        assert_eq!(c.ysf_port, 42002);
        assert_eq!((c.default_tg, c.default_dg_id), (91, 91));
        assert_eq!(c.back_to_default, Duration::from_secs(600));
        assert!(c.show_dgid_callsign);
        assert_eq!(c.silence_period, Duration::from_secs(30));
        assert_eq!(c.dgid_to_tg.len(), 2);
        assert_eq!(c.log_level, LevelFilter::Info);
    }

    #[test]
    fn example_parses() {
        assert_example(&parse(EXAMPLE).unwrap());
    }

    #[test]
    fn hostname_server_accepted() {
        let t = EXAMPLE.replace("80.211.95.98", "2222.master.brandmeister.network");
        let c = parse(&t).unwrap();
        assert_eq!(
            c.server,
            ("2222.master.brandmeister.network".to_string(), 42001)
        );
    }

    #[test]
    fn italy_parses() {
        let c = parse(ITALY).unwrap();
        assert_eq!(c.dgid_to_tg.len(), 58);
        assert_eq!(c.dgid_to_tg[&1], 22201);
        assert_eq!((c.default_tg, c.default_dg_id), (2231, 31));
    }

    #[test]
    fn crlf_and_trailing_spaces() {
        assert_example(&parse(&EXAMPLE.replace('\n', "  \r\n")).unwrap());
    }

    #[test]
    fn equals_separator_and_semicolon_comment() {
        let t = EXAMPLE
            .replace("bm_port: 42001", "; a comment\nbm_port = 42001")
            .replace("91: 91", "91 = 91");
        assert_example(&parse(&t).unwrap());
    }

    #[test]
    fn optional_keys_default() {
        let t = EXAMPLE
            .replace("show_dgid_callsign: true", "")
            .replace("tg_change_silence_period: 30", "");
        let c = parse(&t).unwrap();
        assert!(!c.show_dgid_callsign);
        assert_eq!(c.silence_period, Duration::ZERO);
    }

    #[test]
    fn percent_percent_becomes_percent() {
        let c = parse(&EXAMPLE.replace("PASSWORD", "a%%b")).unwrap();
        assert_eq!(c.bm_password, "a%b");
        let c = parse(&EXAMPLE.replace("PASSWORD", "a%b")).unwrap();
        assert_eq!(c.bm_password, "a%b");
    }

    #[test]
    fn duplicate_tg_is_error() {
        let e = parse(&EXAMPLE.replace("92: 92", "92: 91")).unwrap_err();
        assert!(e.contains("DGID-TO-TG"), "{e}");
    }

    #[test]
    fn default_tg_not_mapped_is_error() {
        let e = parse(&EXAMPLE.replace("default_tg: 91", "default_tg: 5")).unwrap_err();
        assert!(e.contains("default_tg"), "{e}");
    }

    #[test]
    fn missing_key_is_error() {
        let e = parse(&EXAMPLE.replace("bm_port: 42001", "")).unwrap_err();
        assert!(e.contains("[CONNECTION] bm_port"), "{e}");
    }

    #[test]
    fn bad_number_is_error() {
        let e = parse(&EXAMPLE.replace("bm_port: 42001", "bm_port: abc")).unwrap_err();
        assert!(e.contains("[CONNECTION] bm_port"), "{e}");
    }

    #[test]
    fn dgid_above_127_is_error() {
        assert!(parse(&EXAMPLE.replace("92: 92", "128: 92")).is_err());
    }

    #[test]
    fn long_callsign_is_error() {
        let e = parse(&EXAMPLE.replace("CALLSIGN", "ABCDEFGHIJK")).unwrap_err();
        assert!(e.contains("callsign"), "{e}");
    }

    #[test]
    fn log_levels() {
        for (s, l) in [
            ("WARNING", LevelFilter::Warn),
            ("warn", LevelFilter::Warn),
            ("CRITICAL", LevelFilter::Error),
            ("debug", LevelFilter::Debug),
        ] {
            let c = parse(&EXAMPLE.replace("loglevel: INFO", &format!("loglevel: {s}"))).unwrap();
            assert_eq!(c.log_level, l, "{s}");
        }
    }
}
