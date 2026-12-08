//! The extractors: each standard-route value read from an injected env lookup,
//! so tests pass a map instead of mutating the process env.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use jiff::Timestamp;
use log::{debug, warn};

/// The literal the base image bakes into every `GIT_*` it was not given.
const UNSET_SENTINEL: &str = "unknown";

/// Keys already reported as unusable. A degraded deploy warns once per key, so
/// the gap is loud without logging on every request.
static REPORTED: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

/// Log that `key` is unusable: WARN the first time in this process, DEBUG after.
pub(crate) fn report_unusable(key: &'static str, message: std::fmt::Arguments) {
    if REPORTED.lock().unwrap_or_else(PoisonError::into_inner).insert(key) {
        warn!("{message}");
    } else {
        debug!("{message}");
    }
}

/// `name`'s value, or `None` when it is missing, empty or the base image's
/// `unknown` default.
pub(crate) fn usable(lookup: &impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    lookup(name)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && value != UNSET_SENTINEL)
}

/// `tatari_environments.get_environment()`: `ENV` lowercased, else `ci` when
/// `CI` is set, else `local`.
pub(crate) fn environment(lookup: &impl Fn(&str) -> Option<String>) -> String {
    match usable(lookup, "ENV") {
        Some(env) => env.to_lowercase(),
        None if usable(lookup, "CI").is_some() => "ci".to_string(),
        None => "local".to_string(),
    }
}

/// `DEPLOY_DATETIME` as RFC 3339 UTC at its own precision, else `start`.
///
/// Accepts RFC 3339 and the comma-fraction form
/// (`1970-01-01T01:00:00,000000000+00:00`) Python's `fromisoformat` takes. A
/// value that parses as neither logs a warning and falls back, as the Python
/// lib does.
pub(crate) fn deployed_at(lookup: &impl Fn(&str) -> Option<String>, start: SystemTime) -> String {
    let parsed = match usable(lookup, "DEPLOY_DATETIME") {
        None => {
            report_unusable(
                "DEPLOY_DATETIME",
                format_args!("deployed_at: DEPLOY_DATETIME unset; using the process start"),
            );
            None
        }
        Some(raw) => match clamp_fraction(&raw.replacen(',', ".", 1)).parse::<Timestamp>() {
            Ok(ts) => Some(ts),
            Err(err) => {
                report_unusable(
                    "DEPLOY_DATETIME",
                    format_args!("unable to parse DEPLOY_DATETIME={raw:?} ({err}); using the process start"),
                );
                None
            }
        },
    };
    let ts = parsed.unwrap_or_else(|| {
        Timestamp::try_from(start).unwrap_or_else(|err| {
            report_unusable(
                "PROCESS_START",
                format_args!("process start is out of range ({err}); using the Unix epoch"),
            );
            Timestamp::UNIX_EPOCH
        })
    });
    rfc3339_utc(ts)
}

/// Drops fractional-second digits past the ninth, as chrono did, since jiff
/// rejects RFC 3339 fractions longer than nanosecond precision.
fn clamp_fraction(raw: &str) -> String {
    let Some((head, rest)) = raw.split_once('.') else {
        return raw.to_string();
    };
    let kept: String = rest.chars().take_while(char::is_ascii_digit).take(9).collect();
    let tail = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    format!("{head}.{kept}{tail}")
}

/// `ts` as RFC 3339 UTC with a `Z` suffix and 0, 3, 6 or 9 fractional digits,
/// whichever is the shortest that holds the value exactly.
fn rfc3339_utc(ts: Timestamp) -> String {
    let nanos = ts.subsec_nanosecond();
    if nanos == 0 {
        format!("{ts:.0}")
    } else if nanos % 1_000_000 == 0 {
        format!("{ts:.3}")
    } else if nanos % 1_000 == 0 {
        format!("{ts:.6}")
    } else {
        format!("{ts:.9}")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
