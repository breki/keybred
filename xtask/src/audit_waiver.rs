//! Cargo Audit ignores an advisory across every version of its crate.
//! Keep the temporary exception tied to the reviewed lockfile versions.

use std::{fs, path::Path};

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use toml::Value;

pub fn check(root: &Path) -> Result<(), String> {
    let config = match fs::read_to_string(root.join(".cargo/audit.toml")) {
        Ok(config) => config,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(());
        }
        Err(error) => return Err(format!("Read .cargo/audit.toml: {error}")),
    };
    let lock = fs::read_to_string(root.join("Cargo.lock"))
        .map_err(|error| format!("Read Cargo.lock: {error}"))?;
    let today = Timestamp::now().to_zoned_datetime(TimeZone::UTC).date();
    check_at(&config, &lock, today)
}

fn check_at(config: &str, lock: &str, today: Date) -> Result<(), String> {
    let config = config.parse::<Value>().map_err(|error| error.to_string())?;
    let Some(ignored) = config
        .get("advisories")
        .and_then(|section| section.get("ignore"))
    else {
        return Ok(());
    };
    let ignored = ignored.as_array().ok_or("Expected an advisory list")?;
    if ignored.is_empty() {
        return Ok(());
    }
    if ignored.len() != 1 || ignored[0].as_str() != Some("RUSTSEC-2026-0724") {
        return Err("Unexpected Cargo Audit exception".into());
    }
    if today > Date::constant(2027, 1, 11) {
        return Err("RUSTSEC-2026-0724 exception expired. Remove it from .cargo/audit.toml and rerun the audit.".into());
    }
    let lock = lock.parse::<Value>().map_err(|error| error.to_string())?;
    let mut versions: Vec<_> = lock
        .get("package")
        .and_then(Value::as_array)
        .ok_or("Missing Cargo.lock packages")?
        .iter()
        .filter(|pkg| pkg.get("name").and_then(Value::as_str) == Some("zbus"))
        .map(|pkg| {
            pkg.get("version")
                .and_then(Value::as_str)
                .ok_or("Missing zbus version")
        })
        .collect::<Result<_, _>>()?;
    versions.sort_unstable();
    if versions != ["5.19.0", "6.9.0"] {
        return Err("zbus versions changed. Remove the RUSTSEC-2026-0724 exception and rerun the audit.".into());
    }
    eprintln!(
        "RUSTSEC-2026-0724 waived for zbus 5.19.0 through 2027-01-11 UTC"
    );
    Ok(())
}

#[test]
fn waiver_only_covers_the_remaining_zbus_5_finding_through_january_11() {
    let lock = r#"
        [[package]]
        name = "zbus"
        version = "5.19.0"
        [[package]]
        name = "zbus"
        version = "6.9.0"
    "#;
    let config = "[advisories]\nignore = [\"RUSTSEC-2026-0724\"]";
    let date = |day| Date::new(2027, 1, day).unwrap();
    assert!(check_at(config, lock, date(11)).is_ok());
    assert!(check_at(config, lock, date(12)).is_err());
    assert!(
        check_at(config, &lock.replace("6.9.0", "6.6.0"), date(11)).is_err()
    );
    assert!(
        check_at(config, &lock.replace("5.19.0", "5.18.0"), date(11)).is_err()
    );
    assert!(
        check_at(config, &lock.replace("5.19.0", "6.9.0"), date(11)).is_err()
    );
    assert!(check_at(&config.replace("0724", "0001"), lock, date(11)).is_err());
}
