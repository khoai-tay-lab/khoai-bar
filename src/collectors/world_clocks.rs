use chrono::Local;
use std::collections::{HashMap, HashSet};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::Duration;

const LOCATIONS_XML: [&str; 2] = [
    "/usr/share/libgweather-4/Locations.xml",
    "/usr/share/libgweather/Locations.xml",
];
const ZONE_TAB: &str = "/usr/share/zoneinfo/zone.tab";
const ZONEINFO: &str = "/usr/share/zoneinfo";

#[derive(Debug, PartialEq, Eq)]
struct SavedLocation {
    city: String,
    code: String,
    timezone: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    pub city: String,
    pub time: String,
    pub offset: String,
}

pub enum Request {
    Open,
}

pub fn spawn() -> (Receiver<Vec<Clock>>, SyncSender<Request>) {
    let (snapshots, receiver) = mpsc::channel();
    let (commands, requests) = mpsc::sync_channel(4);
    std::thread::spawn(move || {
        let zones = load_zones();
        let mut previous = None;
        let mut logged_failures = HashSet::new();
        loop {
            let clocks = read_clocks(&zones, &mut logged_failures);
            if previous.as_ref() != Some(&clocks) {
                previous = Some(clocks.clone());
                if snapshots.send(clocks).is_err() {
                    break;
                }
            }
            match requests.recv_timeout(Duration::from_secs(15)) {
                Ok(Request::Open) => launch_clocks(),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    (receiver, commands)
}

fn read_clocks(
    zones: &HashMap<String, String>,
    logged_failures: &mut HashSet<String>,
) -> Vec<Clock> {
    let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.clocks", "world-clocks"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let saved = String::from_utf8_lossy(&output.stdout);
    let local_offset = Local::now().offset().local_minus_utc();
    clocks_from_saved(&saved, zones, local_offset, logged_failures)
}

fn clocks_from_saved(
    saved: &str,
    zones: &HashMap<String, String>,
    local_offset: i32,
    logged_failures: &mut HashSet<String>,
) -> Vec<Clock> {
    parse_locations(saved)
        .into_iter()
        .map(|location| {
            let zone = location
                .timezone
                .as_deref()
                .filter(|zone| valid_zone(zone))
                .or_else(|| valid_zone(&location.code).then_some(location.code.as_str()))
                .or_else(|| zones.get(&location.code).map(String::as_str))
                .or_else(|| zones.get(&location.city).map(String::as_str));
            if zone.is_none()
                && logged_failures.insert(format!("{} ({})", location.city, location.code))
            {
                eprintln!(
                    "khoai-bar: unresolved world clock timezone: {} ({})",
                    location.city, location.code
                );
            }
            let formatted = zone.and_then(|zone| {
                let formatted = time_in_zone(zone, local_offset);
                if formatted.is_none() && logged_failures.insert(format!("time:{zone}")) {
                    eprintln!("khoai-bar: unavailable world clock time zone: {zone}");
                }
                formatted
            });
            let (time, offset) = formatted.unwrap_or_else(|| ("--:--".into(), "--".into()));
            Clock {
                city: location.city,
                time,
                offset,
            }
        })
        .collect()
}

fn parse_locations(input: &str) -> Vec<SavedLocation> {
    let mut locations = Vec::new();
    let mut rest = input;
    while let Some(open) = rest.find('{') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('}') else { break };
        let entry = &rest[..close];
        rest = &rest[close + 1..];
        let Some(key) = entry.find("'location'") else {
            continue;
        };
        let Some(start) = entry[key..].find("<('").map(|start| key + start) else {
            continue;
        };
        let Some((city, after_city)) = parse_quoted(&entry[start + 2..]) else {
            continue;
        };
        let Some(after_comma) = after_city.trim_start().strip_prefix(',') else {
            continue;
        };
        let Some((code, _after_code)) = parse_quoted(after_comma.trim_start()) else {
            continue;
        };
        if !city.is_empty() {
            let timezone = ["'timezone'", "'tzid'"].into_iter().find_map(|key| {
                let value = entry.find(key)?;
                let value = entry[value + key.len()..].find("<'")? + value + key.len() + 1;
                parse_quoted(&entry[value..]).map(|(zone, _)| zone)
            });
            locations.push(SavedLocation {
                city,
                code,
                timezone,
            });
        }
    }
    locations
}

fn parse_quoted(input: &str) -> Option<(String, &str)> {
    let input = input.strip_prefix('\'')?;
    let mut result = String::new();
    let mut escaped = false;
    for (index, character) in input.char_indices() {
        if escaped {
            result.push(character);
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character == '\'' {
            return Some((result, &input[index + 1..]));
        } else {
            result.push(character);
        }
    }
    None
}

fn load_zones() -> HashMap<String, String> {
    let Some(xml) = LOCATIONS_XML
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
    else {
        return HashMap::new();
    };
    let Ok(document) = roxmltree::Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    ) else {
        return HashMap::new();
    };
    let centers = load_zone_centers();
    let mut zones = HashMap::new();
    for node in document.descendants() {
        if !node.has_tag_name("code") && !node.has_tag_name("_name") {
            continue;
        }
        let Some(key) = node.text() else { continue };
        let hinted = node.ancestors().find_map(|ancestor| {
            ancestor
                .children()
                .find(|child| child.has_tag_name("tz-hint"))
                .and_then(|hint| hint.text())
        });
        let nearest = || {
            let parent = node.parent_element()?;
            let country = node
                .ancestors()
                .find(|ancestor| ancestor.has_tag_name("country"))?;
            let country_code = country
                .children()
                .find(|child| child.has_tag_name("iso-code"))?
                .text()?;
            let coordinates = parent
                .children()
                .find(|child| child.has_tag_name("coordinates"))?
                .text()?;
            let (latitude, longitude) = coordinates.split_once(' ')?;
            let latitude: f64 = latitude.parse().ok()?;
            let longitude: f64 = longitude.parse().ok()?;
            centers
                .get(country_code)?
                .iter()
                .min_by(|left, right| {
                    zone_distance(latitude, longitude, left.0, left.1)
                        .total_cmp(&zone_distance(latitude, longitude, right.0, right.1))
                })
                .map(|center| center.2.as_str())
        };
        let Some(zone) = hinted.or_else(nearest) else {
            continue;
        };
        zones.insert(key.to_owned(), zone.to_owned());
    }
    zones
}

fn load_zone_centers() -> HashMap<String, Vec<(f64, f64, String)>> {
    let mut centers: HashMap<String, Vec<(f64, f64, String)>> = HashMap::new();
    let Ok(table) = std::fs::read_to_string(ZONE_TAB) else {
        return centers;
    };
    for line in table.lines().filter(|line| !line.starts_with('#')) {
        let mut columns = line.split('\t');
        let (Some(country), Some(coordinates), Some(zone)) =
            (columns.next(), columns.next(), columns.next())
        else {
            continue;
        };
        let Some(split) = coordinates
            .get(1..)
            .unwrap_or_default()
            .find(['+', '-'])
            .map(|position| position + 1)
        else {
            continue;
        };
        let (Some(latitude), Some(longitude)) = (
            parse_zone_coordinate(&coordinates[..split], 2),
            parse_zone_coordinate(&coordinates[split..], 3),
        ) else {
            continue;
        };
        centers
            .entry(country.to_owned())
            .or_default()
            .push((latitude, longitude, zone.to_owned()));
    }
    centers
}

fn parse_zone_coordinate(value: &str, degrees_len: usize) -> Option<f64> {
    let sign = if value.starts_with('-') { -1.0 } else { 1.0 };
    let digits = value.get(1..)?;
    let degrees: f64 = digits.get(..degrees_len)?.parse().ok()?;
    let minutes: f64 = digits.get(degrees_len..degrees_len + 2)?.parse().ok()?;
    let seconds: f64 = digits
        .get(degrees_len + 2..)
        .filter(|value| !value.is_empty())
        .map(str::parse)
        .transpose()
        .ok()?
        .unwrap_or(0.0);
    Some(sign * (degrees + minutes / 60.0 + seconds / 3600.0))
}

fn zone_distance(latitude: f64, longitude: f64, other_lat: f64, other_lon: f64) -> f64 {
    let longitude_gap = (longitude - other_lon + 540.0).rem_euclid(360.0) - 180.0;
    (latitude - other_lat).powi(2) + (longitude_gap * latitude.to_radians().cos()).powi(2)
}

fn time_in_zone(zone: &str, local_offset: i32) -> Option<(String, String)> {
    if !valid_zone(zone) {
        return None;
    }
    let output = Command::new("date")
        .arg("+%H:%M %z")
        .env("TZ", zone)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let result = String::from_utf8(output.stdout).ok()?;
    let (time, offset) = result.trim().split_once(' ')?;
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    let digits = offset.get(1..)?;
    let hours: i32 = digits.get(..2)?.parse().ok()?;
    let minutes: i32 = digits.get(2..4)?.parse().ok()?;
    let delta_minutes = sign * (hours * 60 + minutes) - local_offset / 60;
    let direction = if delta_minutes < 0 { '-' } else { '+' };
    let absolute = delta_minutes.abs();
    let difference = if absolute % 60 == 0 {
        format!("{direction}{}", absolute / 60)
    } else {
        format!("{direction}{}:{:02}", absolute / 60, absolute % 60)
    };
    Some((time.to_owned(), difference))
}

fn valid_zone(zone: &str) -> bool {
    !zone.starts_with('/')
        && !zone.contains("..")
        && zone
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_' | b'-' | b'+'))
        && std::path::Path::new(ZONEINFO).join(zone).is_file()
}

fn launch_clocks() {
    let mut command = Command::new("gnome-clocks");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    if let Err(error) = command.spawn() {
        eprintln!("khoai-bar: could not launch GNOME Clocks: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_saved_gnome_locations() {
        let input = "[{'location': <(uint32 2, <('Al Ghardaqah', 'HEGN', true, [])>)>}, {'location': <(uint32 2, <('St. John\\'s', 'CYYT', true, [])>)>}]";
        assert_eq!(
            parse_locations(input),
            [
                SavedLocation {
                    city: "Al Ghardaqah".into(),
                    code: "HEGN".into(),
                    timezone: None
                },
                SavedLocation {
                    city: "St. John's".into(),
                    code: "CYYT".into(),
                    timezone: None
                },
            ]
        );
        assert!(parse_locations("@aa{sv} []").is_empty());
        assert_eq!(
            parse_locations("[{'timezone': <'Africa/Cairo'>, 'location': <(uint32 2, <('Al Ghardaqah', 'HEGN', true, [])>)>}]")[0].timezone.as_deref(),
            Some("Africa/Cairo")
        );
    }

    #[test]
    fn resolves_saved_station_timezone() {
        let zones = load_zones();
        assert_eq!(zones.get("HEGN").map(String::as_str), Some("Africa/Cairo"));
        assert_eq!(
            zones.get("USSS").map(String::as_str),
            Some("Asia/Yekaterinburg")
        );
    }

    #[test]
    fn al_ghardaqah_has_current_time_and_signed_local_offset() {
        let saved = "[{'location': <(uint32 2, <('Al Ghardaqah', 'HEGN', true, [(0.47385689191646041, 0.588466851948519)], [(0.47540829763526565, 0.59055154302027113)])>)>}]";
        let clocks = clocks_from_saved(saved, &load_zones(), 7 * 3600, &mut HashSet::new());
        assert_eq!(clocks.len(), 1);
        let clock = &clocks[0];
        let (hours, minutes) = clock.time.split_once(':').unwrap();
        assert!(hours.parse::<u8>().is_ok_and(|value| value < 24));
        assert!(minutes.parse::<u8>().is_ok_and(|value| value < 60));
        assert!(matches!(clock.offset.as_str(), "-5" | "-4"));
    }
}
