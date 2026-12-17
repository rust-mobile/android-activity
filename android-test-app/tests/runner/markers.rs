//! Interpret one launch log, including activity recreation under the same token.
use super::JAVA_RESUME;
use crate::cases::{sdk::CHECKS, startup};
use anyhow::{Result, bail, ensure};
use std::time::{Duration, Instant};

pub(super) fn complete(logs: &str) -> Result<bool> {
    let lines: Vec<_> = logs.lines().collect();
    ensure!(
        !lines.iter().any(|line| line.starts_with("FAIL ")),
        "Activity check failed:\n{logs}"
    );
    // Recreating the activity starts a new series of SDK checks with
    // the same launch token. A failure in either instance is fatal.
    let start = lines
        .iter()
        .rposition(|l| l.starts_with("CREATE "))
        .unwrap_or(0);
    let lines = &lines[start..];
    let Some(count) = lines.iter().find_map(|line| line.strip_prefix("COMPLETE ")) else {
        return Ok(false);
    };
    let passed: Vec<_> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("PASS "))
        .collect();
    ensure!(
        count.parse::<usize>()? == CHECKS.len() && passed.len() == CHECKS.len(),
        "Unexpected check count:\n{logs}"
    );
    for (name, actual) in CHECKS.iter().zip(passed) {
        ensure!(
            actual == *name
                || actual
                    .strip_prefix(name)
                    .is_some_and(|s| s.starts_with(' ')),
            "Expected {name}, got {actual}"
        );
    }
    Ok(true)
}

#[test]
fn check_names_are_unique_and_fit_one_log_line() {
    for names in [CHECKS.to_vec(), startup::names().collect()] {
        let mut seen = std::collections::HashSet::new();
        for name in names {
            assert!(!name.is_empty() && name == name.trim() && !name.contains(['\n', '\r']));
            assert!(seen.insert(name), "duplicate check name {name:?}");
        }
    }
}

#[test]
fn completion_requires_every_check() {
    assert!(!complete("PASS pending").unwrap());
    assert!(complete("COMPLETE 0").is_err());
    assert!(complete("FAIL 1 bad JNI call").is_err());
    let mut output = CHECKS
        .iter()
        .map(|name| format!("PASS {name}\n"))
        .collect::<String>();
    output.push_str(&format!("COMPLETE {}", CHECKS.len()));
    assert!(complete(&output).unwrap());
    for name in CHECKS {
        let bad = output.replace(&format!("PASS {name}\n"), "PASS unknown\n");
        assert!(complete(&bad).is_err(), "accepted missing {name}");
    }
}

pub(crate) fn targets(logs: &str) -> Result<Option<[i32; 4]>> {
    let Some(line) = logs.lines().rev().find_map(|l| l.strip_prefix("READY ")) else {
        return Ok(None);
    };
    let coords = line
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()?;
    let [ax, ay, bx, by] = coords[..] else {
        bail!("Invalid layout: {line}")
    };
    ensure!(
        ax > 0 && ax < bx && ay > 0 && ay == by,
        "Invalid layout: {line}"
    );
    Ok(Some([ax, ay, bx, by]))
}

// Moves can be coalesced. Require one during a drag, but allow more.
pub(super) fn match_events(
    logs: &str,
    consumed: usize,
    expected: &[impl AsRef<str>],
) -> Result<Option<usize>> {
    let events = logs
        .lines()
        .filter(|l| l.starts_with("MOTION ") || l.starts_with("KEY "));
    let mut next = 0;
    let mut total = consumed;
    for line in events.skip(consumed) {
        total += 1;
        let want = expected.get(next).map(AsRef::as_ref);
        if line.starts_with("MOTION Move ") && want != Some("MOTION Move") {
            continue;
        }
        ensure!(
            want.is_some_and(|prefix| line == prefix
                || line
                    .strip_prefix(prefix)
                    .is_some_and(|s| s.starts_with(' '))),
            "Expected {want:?}, got {line}\n{logs}"
        );
        next += 1;
    }
    Ok((next == expected.len()).then_some(total))
}

#[test]
fn checks_order_and_waits_for_fresh_events() {
    let expected = ["MOTION Down A 1", "MOTION Move", "MOTION Up B 1"];
    let drag = "MOTION Down A 1 Finger\nMOTION Move - 1\nMOTION Move B 1\nMOTION Up B 1 Finger";
    assert_eq!(match_events(drag, 0, &expected).unwrap(), Some(4));
    assert_eq!(match_events(drag, 4, &expected).unwrap(), None);
    assert!(match_events("MOTION Down A 1\nMOTION Up B 1", 0, &expected).is_err());
    assert!(match_events("MOTION Down A 10", 0, &expected).is_err());
}

#[test]
fn uses_latest_posted_layout() {
    assert_eq!(targets("no frame").unwrap(), None);
    assert_eq!(
        targets("READY 2 4 6 4\nREADY 3 5 7 5").unwrap(),
        Some([3, 5, 7, 5])
    );
    assert!(targets("READY 1 2 3").is_err());
}

// Android can recreate the activity during a cold launch or briefly take
// focus back after rotation. Wait for a stable frame before sending input.
// Never replay a gesture that may already have reached the app.
const SETTLE_TIME: Duration = Duration::from_secs(5);

pub(crate) fn stable_layout(
    logs: &str,
    restored: bool,
    focused: &mut Option<(usize, Instant)>,
    now: Instant,
) -> Result<Option<[i32; 4]>> {
    let Some(layout) = ready(logs, restored)? else {
        *focused = None;
        return Ok(None);
    };
    // A blur and refocus can happen between polls with identical coordinates.
    let frames = logs
        .lines()
        .filter(|line| line.starts_with("READY "))
        .count();
    if let Some((previous, since)) = *focused
        && frames == previous
    {
        return Ok((now.duration_since(since) >= SETTLE_TIME).then_some(layout));
    }
    *focused = Some((frames, now));
    Ok(None)
}

pub(crate) fn ready(logs: &str, restored: bool) -> Result<Option<[i32; 4]>> {
    // Android can recreate the activity during a cold launch. Require the
    // expected creation and take all readiness markers from the latest one.
    let creation = format!("CREATE restored={restored} pid=");
    if !logs.lines().any(|line| line.starts_with(&creation)) {
        return Ok(None);
    }
    let Some((_, instance)) = logs.rsplit_once("CREATE restored=") else {
        return Ok(None);
    };
    let Some((_, after_frame)) = instance.rsplit_once("READY ") else {
        return Ok(None);
    };
    if after_frame.lines().any(|line| {
        matches!(
            line,
            "LIFE pause" | "LIFE blur" | "LIFE term" | "LIFE destroy"
        )
    }) {
        return Ok(None);
    }
    if [
        "API startup",
        "LIFE start",
        "LIFE resume",
        JAVA_RESUME,
        "LIFE init",
        "LIFE focus",
        "API timeout",
        "API callback",
    ]
    .iter()
    .all(|m| instance.lines().any(|l| l == *m))
        && startup::names().all(|name| {
            instance
                .lines()
                .any(|line| line.strip_prefix("API ") == Some(name))
        })
        && instance
            .split_once("API timeout\n")
            .is_some_and(|(_, after)| after.lines().any(|line| line == "WAKE"))
    {
        targets(instance)
    } else {
        Ok(None)
    }
}

#[test]
fn recreation_requires_fresh_checks_frame_and_wakeup() {
    let sdk = CHECKS
        .iter()
        .map(|name| format!("PASS {name}\n"))
        .collect::<String>()
        + &format!("COMPLETE {}\n", CHECKS.len());
    let checks = startup::names()
        .map(|name| format!("API {name}\n"))
        .collect::<String>();
    let started = format!(
        "API startup\n{sdk}{checks}LIFE start\nLIFE resume\n{JAVA_RESUME}\nLIFE init\nLIFE focus\nREADY 3 4 5 4\n"
    );
    let callback = "API timeout\nWAKE\nAPI callback\n";
    let first = format!("CREATE restored=false pid=42\n{started}{callback}");
    let mut focused = None;
    let now = Instant::now();
    assert_eq!(
        stable_layout(&first, false, &mut focused, now).unwrap(),
        None
    );
    assert_eq!(
        stable_layout(&first, false, &mut focused, now + Duration::from_secs(2)).unwrap(),
        None
    );
    let first = format!("{first}LIFE pause\nLIFE destroy\n");
    assert_eq!(ready(&first, false).unwrap(), None);
    let second = format!("{first}CREATE restored=true pid=42\n");
    assert!(!complete(&second).unwrap());
    assert_eq!(ready(&second, false).unwrap(), None);
    let waiting = format!("{second}{started}WAKE\nAPI timeout\nAPI callback\n");
    assert!(complete(&waiting).unwrap());
    assert_eq!(ready(&waiting, true).unwrap(), None);
    let both = format!("{second}{started}{callback}");
    assert_eq!(ready(&both, true).unwrap(), Some([3, 4, 5, 4]));
    // The replacement reports identical coordinates but starts a new interval.
    let later = now + SETTLE_TIME;
    assert_eq!(
        stable_layout(&both, false, &mut focused, later).unwrap(),
        None
    );
    assert_eq!(
        stable_layout(&both, false, &mut focused, later + SETTLE_TIME).unwrap(),
        Some([3, 4, 5, 4])
    );
    let missing = format!(
        "{first}CREATE restored=true pid=42\n{}{callback}",
        started.replace(JAVA_RESUME, "")
    );
    assert_eq!(ready(&missing, true).unwrap(), None);
    for name in startup::names() {
        let missing_check = format!(
            "{first}CREATE restored=true pid=42\n{}{callback}",
            started.replace(&format!("API {name}\n"), "")
        );
        assert_eq!(ready(&missing_check, true).unwrap(), None);
    }
    assert!(complete(&format!("FAIL first launch\n{both}")).is_err());
}

#[test]
fn rotation_waits_for_focus_to_settle_even_when_the_layout_is_unchanged() {
    let checks = startup::names()
        .map(|name| format!("API {name}\n"))
        .collect::<String>();
    let restored = format!(
        "CREATE restored=true pid=42\nAPI startup\n{checks}LIFE start\nLIFE resume\n{JAVA_RESUME}\n\
         LIFE init\nLIFE focus\nREADY 88 311 230 311\nAPI timeout\nWAKE\nAPI callback\n"
    );
    let mut focused = None;
    let now = Instant::now();
    assert_eq!(
        stable_layout(&restored, true, &mut focused, now).unwrap(),
        None
    );
    // The CI trace showed a second READY after the callback, before any tap arrived.
    let refocused = format!("{restored}LIFE blur\nLIFE focus\nREADY 88 311 230 311\n");
    let later = now + SETTLE_TIME;
    assert_eq!(
        stable_layout(&refocused, true, &mut focused, later).unwrap(),
        None
    );
    assert_eq!(
        stable_layout(&refocused, true, &mut focused, later + SETTLE_TIME).unwrap(),
        Some([88, 311, 230, 311])
    );
}
