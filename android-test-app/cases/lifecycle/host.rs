//! Background the activity, verify that new intents reach the same instance,
//! and exercise the replacement surface and input queue. Only change
//! display settings on a disposable emulator.
use crate::runner::{self, Device, JAVA_RESUME, PACKAGE, Run, ready, targets};
use anyhow::{Result, ensure};

#[tokio::test]
#[ignore = "Android resume and new intents, plus density, rotation and recreation on the emulator"]
async fn lifecycle_and_configuration() -> Result<()> {
    runner::run("lifecycle", exercise).await
}

fn stopped(logs: &str) -> bool {
    // Ignore earlier pauses, including any Activity recreation during launch.
    let Some((_, logs)) = logs.rsplit_once("JAVA pause\n") else {
        return false;
    };
    if logs.lines().any(|line| line == JAVA_RESUME) {
        return false;
    }
    // SaveState may precede or follow Stop, depending on the Android version.
    ["pause", "blur", "term", "released", "stop", "save"]
        .iter()
        .all(|name| logs.lines().any(|l| l == format!("LIFE {name}")))
}

fn delivered(log: &str, probe: &str) -> Result<bool> {
    let marker = format!("INTENT {probe}");
    let mut lines = log.lines();
    if !lines.any(|line| line == marker) {
        return Ok(false);
    }
    // onResume calls super first, but the native event can still be queued
    // when the Java callback runs. Accept either order.
    let mut java = false;
    let mut native = false;
    for line in lines {
        ensure!(line != marker, "Duplicate {marker}");
        java |= line == JAVA_RESUME;
        native |= line == "LIFE resume";
    }
    Ok(java && native)
}

async fn new_intent(run: &Run<'_>, probe: &str) -> Result<()> {
    // Only the original intent has the launch ID. Receiving the probe on
    // that ID proves singleTop delivered it to the existing TestActivity.
    let activity = format!("{PACKAGE}/.TestActivity");
    let result = run
        .adb(&[
            "shell", "am", "start", "-W", "-n", &activity, "--es", "probe", probe,
        ])
        .await?;
    ensure!(result.contains("Status: ok"), "New intent failed: {result}");
    run.wait_for("onNewIntent and resume", |logs| {
        Ok(delivered(logs, probe)?.then_some(()))
    })
    .await
}

#[test]
fn new_intent_requires_a_single_callback_and_a_fresh_resume() {
    let before = format!("LIFE resume\n{JAVA_RESUME}\nINTENT background\n");
    assert!(!delivered(&before, "background").unwrap());
    assert!(!delivered(&before, "recreated").unwrap());
    for order in [
        format!("{JAVA_RESUME}\nLIFE resume"),
        format!("LIFE resume\n{JAVA_RESUME}"),
    ] {
        assert!(delivered(&format!("{before}{order}"), "background").unwrap());
    }
    assert!(delivered(&format!("{before}{before}"), "background").is_err());
}

/// Regression for https://github.com/rust-mobile/android-activity/pull/259.
/// The AssetManager retained at launch can still report the previous DPI.
/// Handle density and smallestScreenSize in place so the original
/// ConfigurationRef must see the requested DPI during ConfigChanged.
async fn change_density(run: &Run<'_>) -> Result<()> {
    let (initial, offset) = run
        .wait_for("initial display density", |log| {
            let Some(dpi) = log
                .lines()
                .rev()
                .find_map(|l| l.strip_prefix("INITIAL_DPI "))
            else {
                return Ok(None);
            };
            Ok(Some((dpi.parse::<u32>()?, log.len())))
        })
        .await?;
    let target = initial + initial / 4;
    run.adb(&["shell", "wm", "density", &target.to_string()])
        .await?;
    let marker = format!("API density-changed {target}");
    run.wait_for(&marker, |log| {
        let updates = &log[offset..];
        ensure!(
            !updates.contains("CREATE "),
            "density change recreated the activity"
        );
        Ok(updates.lines().any(|line| line == marker).then_some(()))
    })
    .await
}

async fn exercise(device: Device<'_>) -> Result<()> {
    let disposable = device.emulator.is_some();
    if disposable {
        device
            .adb(&["shell", "wm", "user-rotation", "lock", "0"])
            .await?;
    }
    let mut run = device.launch().await?;
    run.adb(&["shell", "input", "keyevent", "KEYCODE_HOME"])
        .await?;
    run.wait_for("background and save", |log| Ok(stopped(log).then_some(())))
        .await?;
    new_intent(&run, "background").await?;
    let layout = run
        .wait_for("new window on resume", |log| {
            let Some((_, resumed)) = log.rsplit_once("INTENT background\n") else {
                return Ok(None);
            };
            if !resumed.contains("LIFE resume") || !resumed.contains("LIFE init") {
                return Ok(None);
            }
            targets(resumed)
        })
        .await?;
    // Verify the replacement input queue is live.
    run.tap(layout[0], layout[1]).await?;
    run.expect(&["MOTION Down A 1", "MOTION Up A 1"]).await?;
    if !disposable {
        return Ok(());
    }

    // System-wide settings are only changed on the read-only test AVD.
    change_density(&run).await?;
    run.adb(&["shell", "wm", "user-rotation", "lock", "1"])
        .await?;
    run.wait_for("live configuration and resized window", |log| {
        if log.contains("API orientation-changed") && targets(log)?.is_some_and(|new| new != layout)
        {
            Ok(Some(()))
        } else {
            Ok(None)
        }
    })
    .await?;
    let mode = run.adb(&["shell", "cmd", "uimode", "night"]).await?;
    let next = if mode.contains("yes") { "no" } else { "yes" };
    run.adb(&["shell", "cmd", "uimode", "night", next]).await?;
    run.wait_for("destroy, recreate and restore", |log| {
        let Some((_, after)) = log
            .split_once("API orientation-changed\n")
            .and_then(|(_, rotated)| rotated.split_once("LIFE destroy\n"))
        else {
            return Ok(None);
        };
        ready(after, true)
    })
    .await?;
    new_intent(&run, "recreated").await
}

#[test]
fn requires_save_and_window_release_in_either_stop_order() {
    let start = "JAVA pause\nLIFE pause\nLIFE blur\nLIFE term\nLIFE released\n";
    for end in ["LIFE stop\nLIFE save", "LIFE save\nLIFE stop"] {
        let log = format!("{start}{end}");
        assert!(stopped(&log));
        assert!(!stopped(&log.replace("LIFE released", "")));
        assert!(!stopped(&log.replace("LIFE save", "")));
    }
}
