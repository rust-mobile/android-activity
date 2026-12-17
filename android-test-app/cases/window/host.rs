//! Verify window flags through Android, switch pressure reporting, then
//! exercise the IME and selection using the commands defined in this case.
use super::*;
use crate::runner::{self, Device, PACKAGE, Run};
use anyhow::{Result, ensure};
use tokio::time::{Duration, sleep, timeout};

#[tokio::test]
#[ignore = "Android window flags, pressure, text state and soft keyboard insets"]
async fn window_and_ime() -> Result<()> {
    runner::run(ID, exercise).await
}

#[tokio::test]
#[ignore = "Android set_window_flags from a tap handler inside poll_events"]
async fn set_window_flags_in_poll_events() -> Result<()> {
    runner::run(FLAGS_IN_POLL, async |device| {
        let run = device.launch().await?;
        let [ax, ay, bx, by] = run.layout().await?;
        for (x, y, command, enabled) in [
            (ax, ay, KEEP_SCREEN_ON, true),
            (bx, by, CLEAR_KEEP_SCREEN_ON, false),
        ] {
            // Keep collecting markers even if input dispatch itself stalls.
            let returned = format!("CALLBACK returned {}", command.name);
            tokio::try_join!(run.tap(x, y), run.marker(&returned))?;
            wait_for_system(&run, "window", "KEEP_SCREEN_ON change", |dump| {
                keep_screen_on(dump) == Some(enabled)
            })
            .await?;
        }
        Ok(())
    })
    .await
}

fn keep_screen_on(dump: &str) -> Option<bool> {
    let component = format!("{PACKAGE}/");
    let window = dump.split("Window #").find(|w| {
        w.lines().next().is_some_and(|title| {
            title.contains(" Window{")
                && title.contains(&component)
                && !title.contains("Splash Screen")
        })
    })?;
    let flags = window
        .lines()
        .find_map(|l| l.trim().strip_prefix("fl="))?
        .trim();

    // Samsung prints LayoutParams.flags in hex, even when the mask contains
    // only digits. The emulator prints symbolic names. An unreadable mask
    // must not count as confirmation that the flag was cleared.
    const FLAG_KEEP_SCREEN_ON: u32 = 0x80;
    let mask = flags
        .strip_prefix("0x")
        .or_else(|| flags.strip_prefix("0X"))
        .unwrap_or(flags);
    if mask.bytes().all(|b| b.is_ascii_hexdigit()) {
        return u32::from_str_radix(mask, 16)
            .ok()
            .map(|bits| bits & FLAG_KEEP_SCREEN_ON != 0);
    }
    if !flags.starts_with(|c: char| c.is_ascii_uppercase()) {
        return None;
    }
    Some(
        flags
            .split_whitespace()
            .any(|flag| flag == "KEEP_SCREEN_ON"),
    )
}

async fn wait_for_system(
    run: &Run<'_>,
    service: &str,
    what: &str,
    check: impl Fn(&str) -> bool,
) -> Result<()> {
    timeout(Duration::from_secs(12), async {
        loop {
            let dump = run.adb(&["shell", "dumpsys", service]).await?;
            if check(&dump) {
                return Ok(());
            }
            sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!("Timed out waiting for {what} in dumpsys {service}"))?
}

// Only consider notifications following this command. In particular, the
// zero inset reported at startup cannot satisfy the hide check.
fn ime_bottom_after(log: &str, command: crate::cases::Command) -> Result<Option<i32>> {
    let Some((_, after)) = log.rsplit_once(&format!("COMMAND {}\n", command.name)) else {
        return Ok(None);
    };
    after
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("IME_BOTTOM "))
        .map(|value| Ok(value.parse()?))
        .transpose()
}

#[test]
fn ime_insets_require_a_fresh_notification() {
    let shown = "IME_BOTTOM 0\nCOMMAND SHOW_IME\nIME_BOTTOM 235\n";
    assert_eq!(ime_bottom_after(shown, SHOW_IME).unwrap(), Some(235));
    let hiding = format!("{shown}COMMAND HIDE_IME\n");
    assert_eq!(ime_bottom_after(&hiding, HIDE_IME).unwrap(), None);
    let hidden = format!("{hiding}IME_BOTTOM 100\nIME_BOTTOM 0\n");
    assert_eq!(ime_bottom_after(&hidden, HIDE_IME).unwrap(), Some(0));
}

async fn exercise(device: Device<'_>) -> Result<()> {
    // The emulator uses a docked keyboard. A floating keyboard on a
    // connected device can be visible without affecting the bottom inset.
    let docked_ime = device.emulator.is_some();
    let mut run = device.launch().await?;
    for (command, enabled) in [(KEEP_SCREEN_ON, true), (CLEAR_KEEP_SCREEN_ON, false)] {
        run.command(command).await?;
        wait_for_system(&run, "window", "KEEP_SCREEN_ON change", |dump| {
            keep_screen_on(dump) == Some(enabled)
        })
        .await?;
    }

    // NativeActivity always supplies all axes. GameActivity copies only enabled ones.
    let [x, y, ..] = run.layout().await?;
    for (command, enabled) in [(DISABLE_PRESSURE, false), (ENABLE_PRESSURE, true)] {
        run.command(command).await?;
        run.tap(x, y).await?;
        run.wait_for("pressure sample", |log| {
            let Some((_, after)) = log.rsplit_once(&format!("COMMAND {}\n", command.name)) else {
                return Ok(None);
            };
            if !after.contains("MOTION Up ") {
                return Ok(None);
            }
            let pressure = after
                .split_once("pressure=")
                .ok_or_else(|| anyhow::anyhow!("no pressure sample"))?
                .1
                .split_whitespace()
                .next()
                .unwrap()
                .parse::<f32>()?;
            ensure!(
                (pressure > 0.) == (enabled || cfg!(feature = "native-activity")),
                "pressure={pressure} after {}",
                command.name
            );
            Ok(Some(()))
        })
        .await?;
    }

    if docked_ime {
        run.command(CHECK_INSETS_IME_HIDDEN).await?;
    }
    run.command(SET_TEXT).await?;
    if cfg!(feature = "game-activity") {
        run.marker("TEXT abcé🦀").await?;
    }
    run.command(CHECK_TEXT).await?;
    run.command(SHOW_IME).await?;
    wait_for_system(&run, "input_method", "visible IME", |dump| {
        dump.contains("mInputShown=true")
            && (!cfg!(feature = "game-activity")
                || dump.contains("inputType=0x80001 imeOptions=0x2000000"))
    })
    .await?;
    if docked_ime {
        if cfg!(feature = "game-activity") {
            run.wait_for("positive IME bottom inset", |log| {
                Ok(ime_bottom_after(log, SHOW_IME)?.filter(|bottom| *bottom > 0))
            })
            .await?;
        }
        run.command(CHECK_INSETS_IME_SHOWN).await?;
    }
    if cfg!(feature = "game-activity") {
        // Replace the selection with a key delivered through GameTextInput.
        run.adb(&["shell", "input", "text", "z"]).await?;
        run.marker("TEXT azcé🦀").await?;
    }
    run.command(HIDE_IME).await?;
    wait_for_system(&run, "input_method", "hidden IME", |dump| {
        dump.contains("mInputShown=false")
    })
    .await?;
    if docked_ime {
        if cfg!(feature = "game-activity") {
            run.wait_for("zero IME bottom inset", |log| {
                Ok(ime_bottom_after(log, HIDE_IME)?.filter(|bottom| *bottom == 0))
            })
            .await?;
        }
        run.command(CHECK_INSETS_IME_HIDDEN).await?;
    }
    if cfg!(feature = "game-activity") {
        run.command(CHECK_EDIT).await?;
    }
    Ok(())
}

#[test]
fn reads_symbolic_and_hex_window_flags() {
    for (flags, expected) in [
        ("LAYOUT_IN_SCREEN KEEP_SCREEN_ON FULLSCREEN", Some(true)),
        ("LAYOUT_IN_SCREEN FULLSCREEN", Some(false)),
        ("81810580", Some(true)),
        ("81810500", Some(false)),
        ("1810500", Some(false)),
        ("0x00000080", Some(true)),
        ("0XFFFFFF7F", Some(false)),
        ("0", Some(false)),
        ("", None),
        ("0xinvalid", None),
        ("100000080", None),
    ] {
        let dump = format!(
            "Window #10 Window{{u0 {PACKAGE}/.TestActivity}}:\n  fl={flags}\n  pfl=KEEP_SCREEN_ON"
        );
        assert_eq!(keep_screen_on(&dump), expected, "fl={flags}");
    }
}

#[test]
fn matches_only_the_activity_window_flags() {
    let dump = format!(
        "Window #0: WindowStateAnimator{{{PACKAGE}}}\n\
         Window #1 Window{{Splash Screen {PACKAGE}/.TestActivity}}:\n fl=KEEP_SCREEN_ON\n\
         Window #2 Window{{u0 {PACKAGE}.other/.TestActivity}}:\n fl=81810580\n\
         Window #3 Window{{u0 {PACKAGE}/.TestActivity}}:\n fl=FULLSCREEN\n"
    );
    assert_eq!(keep_screen_on(&dump), Some(false));
    assert_eq!(
        keep_screen_on(&dump.replace("FULLSCREEN", "FULLSCREEN KEEP_SCREEN_ON")),
        Some(true)
    );
    assert_eq!(
        keep_screen_on("Window #0 Window{other}:\n fl=KEEP_SCREEN_ON"),
        None
    );
}
