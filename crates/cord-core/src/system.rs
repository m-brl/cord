//! Host settings the web client would report: locale and IANA time zone.
//!
//! Each setting has a pure parser (tested) and a detector reading the environment.

use std::path::Path;

pub const DEFAULT_LOCALE: &str = "en-US";
pub const DEFAULT_TIMEZONE: &str = "UTC";

/// Browser-style locale (`navigator.language`) from `LC_ALL` / `LC_MESSAGES` / `LANG`.
pub fn detect_locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|var| std::env::var(var).ok())
        .find_map(|value| locale_from_posix(&value))
        .unwrap_or_else(|| DEFAULT_LOCALE.to_owned())
}

/// `fr_FR.UTF-8@euro` → `fr-FR`. `C`, `POSIX` and empty values give `None`.
pub fn locale_from_posix(value: &str) -> Option<String> {
    let tag = value.split(['.', '@']).next()?.trim();
    if tag.is_empty() || tag == "C" || tag == "POSIX" {
        return None;
    }
    let mut parts = tag.split(['_', '-']);
    let language = parts.next()?.to_ascii_lowercase();
    if !(2..=3).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    Some(match parts.next() {
        Some(region) if !region.is_empty() => format!("{language}-{}", region.to_ascii_uppercase()),
        _ => language,
    })
}

/// IANA time zone from `TZ`, `/etc/timezone`, or the `/etc/localtime` symlink.
pub fn detect_timezone() -> String {
    std::env::var("TZ")
        .ok()
        .and_then(|tz| timezone_from_tz_var(&tz))
        .or_else(|| {
            std::fs::read_to_string("/etc/timezone")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| is_iana_name(s))
        })
        .or_else(|| {
            std::fs::read_link("/etc/localtime")
                .ok()
                .and_then(|target| timezone_from_zoneinfo_path(&target))
        })
        .unwrap_or_else(|| DEFAULT_TIMEZONE.to_owned())
}

/// `:Europe/Paris` or `Europe/Paris` → `Europe/Paris`. POSIX rules (`CET-1CEST`) give `None`.
pub fn timezone_from_tz_var(value: &str) -> Option<String> {
    let name = value.trim().trim_start_matches(':');
    if let Some(zone) = timezone_from_zoneinfo_path(Path::new(name)) {
        return Some(zone);
    }
    is_iana_name(name).then(|| name.to_owned())
}

/// `/usr/share/zoneinfo/Europe/Paris` (or a Nix store equivalent) → `Europe/Paris`.
pub fn timezone_from_zoneinfo_path(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    let (_, zone) = path.rsplit_once("zoneinfo/")?;
    let zone = zone
        .trim_start_matches("posix/")
        .trim_start_matches("right/");
    is_iana_name(zone).then(|| zone.to_owned())
}

fn is_iana_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c))
        && (name.contains('/') || name == "UTC")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_posix_locales() {
        assert_eq!(locale_from_posix("fr_FR.UTF-8").as_deref(), Some("fr-FR"));
        assert_eq!(locale_from_posix("de_DE@euro").as_deref(), Some("de-DE"));
        assert_eq!(locale_from_posix("en").as_deref(), Some("en"));
        assert_eq!(locale_from_posix("C.UTF-8"), None);
        assert_eq!(locale_from_posix("POSIX"), None);
        assert_eq!(locale_from_posix(""), None);
    }

    #[test]
    fn parses_tz_variable() {
        assert_eq!(
            timezone_from_tz_var(":Europe/Paris").as_deref(),
            Some("Europe/Paris")
        );
        assert_eq!(
            timezone_from_tz_var("America/New_York").as_deref(),
            Some("America/New_York")
        );
        assert_eq!(timezone_from_tz_var("UTC").as_deref(), Some("UTC"));
        assert_eq!(
            timezone_from_tz_var("/usr/share/zoneinfo/Asia/Tokyo").as_deref(),
            Some("Asia/Tokyo")
        );
        assert_eq!(timezone_from_tz_var("CET-1CEST,M3.5.0,M10.5.0/3"), None);
    }

    #[test]
    fn parses_localtime_targets() {
        let nix = Path::new("/etc/zoneinfo/Europe/Paris");
        assert_eq!(
            timezone_from_zoneinfo_path(nix).as_deref(),
            Some("Europe/Paris")
        );
        let debian = Path::new("../usr/share/zoneinfo/posix/America/Sao_Paulo");
        assert_eq!(
            timezone_from_zoneinfo_path(debian).as_deref(),
            Some("America/Sao_Paulo")
        );
        assert_eq!(
            timezone_from_zoneinfo_path(Path::new("/etc/localtime")),
            None
        );
    }
}
