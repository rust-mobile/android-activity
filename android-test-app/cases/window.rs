//! Host and activity sides of the window and IME scenario.
pub(crate) const ID: &str = "window";
pub(crate) const FLAGS_IN_POLL: &str = "window-flags-in-poll";

#[cfg(not(target_os = "android"))]
mod host;

#[cfg(target_os = "android")]
use android_activity::{
    AndroidApp, InsetType, WindowManagerFlags as Flags,
    input::{Axis, ImeOptions, InputType, TextInputAction, TextInputState, TextSpan},
};
#[cfg(target_os = "android")]
use anyhow::ensure;

/// Regression for https://github.com/rust-mobile/android-activity/issues/260.
/// Run the same flag changes as the window test, but synchronously inside
/// the input callback. Deferring them until after poll_events returns
/// would hide the attempt to take a write lock while holding a read lock.
#[cfg(target_os = "android")]
pub(crate) fn on_tap(
    app: &android_activity::AndroidApp,
    id: &str,
    pad: &str,
) -> anyhow::Result<()> {
    let command = match pad {
        "A" => KEEP_SCREEN_ON,
        "B" => CLEAR_KEEP_SCREEN_ON,
        _ => return Ok(()),
    };
    println!("{id} CALLBACK begin {}", command.name);
    (command.run)(app)?;
    println!("{id} CALLBACK returned {}", command.name);
    Ok(())
}

// Printable shortcuts also edit the buffer while the IME is open. Use
// function keys and acknowledge each operation by name in the launch log.
commands! {
    KEEP_SCREEN_ON(F1) => |app| {
        app.set_window_flags(Flags::KEEP_SCREEN_ON, Flags::empty());
        Ok(())
    },
    CLEAR_KEEP_SCREEN_ON(F2) => |app| {
        app.set_window_flags(Flags::empty(), Flags::KEEP_SCREEN_ON);
        Ok(())
    },
    DISABLE_PRESSURE(F3) => |app| {
        app.disable_motion_axis(Axis::Pressure);
        Ok(())
    },
    ENABLE_PRESSURE(F4) => |app| {
        app.enable_motion_axis(Axis::Pressure);
        Ok(())
    },
    SHOW_IME(F5) => |app| {
        app.set_ime_editor_info(
            InputType::TYPE_CLASS_TEXT | InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS,
            TextInputAction::Done,
            ImeOptions::IME_FLAG_NO_FULLSCREEN,
        );
        app.show_soft_input(false);
        Ok(())
    },
    HIDE_IME(F6) => |app| {
        app.hide_soft_input(false);
        Ok(())
    },
    SET_TEXT(F7) => |app| {
        app.set_text_input_state(TextInputState {
            text: "abcé🦀".into(),
            selection: TextSpan { start: 1, end: 2 },
            compose_region: Some(TextSpan { start: 0, end: 3 }),
        });
        Ok(())
    },
    CHECK_TEXT(F8) => |app| {
        let state = app.text_input_state();
        if cfg!(feature = "game-activity") {
            ensure!(
                state.text == "abcé🦀"
                    && (state.selection.start, state.selection.end) == (1, 2)
                    && state.compose_region.is_some_and(|r| (r.start, r.end) == (0, 3)),
                "text state: {state:?}"
            );
        } else {
            // NativeActivity's text input state API is a stub.
            ensure!(
                state.text.is_empty()
                    && state.selection.start == 0
                    && state.selection.end == 0
                    && state.compose_region.is_none()
            );
        }
        Ok(())
    },
    CHECK_EDIT(F9) => |app| {
        let state = app.text_input_state();
        ensure!(state.text == "azcé🦀", "text changed while hiding the IME: {state:?}");
        Ok(())
    },
    CHECK_INSETS_IME_HIDDEN(F10) => |app| check_insets(app, false),
    CHECK_INSETS_IME_SHOWN(F11) => |app| check_insets(app, true),
}

// Query the cache outside the event callback, as an application whose
// event loop consumes InsetsChanged would do.
#[cfg(target_os = "android")]
fn check_insets(app: &AndroidApp, ime_shown: bool) -> anyhow::Result<()> {
    use InsetType::*;
    for kind in [
        CaptionBar,
        DisplayCutout,
        Ime,
        MandatorySystemGestures,
        NavigationBars,
        StatusBars,
        SystemBars,
        SystemGestures,
        TappableElement,
        Waterfall,
    ] {
        let insets = app.window_insets(kind);
        if cfg!(feature = "native-activity") {
            ensure!(
                insets.is_none(),
                "unexpected NativeActivity {kind:?} insets: {insets:?}"
            );
            continue;
        }
        let rect = insets.ok_or_else(|| anyhow::anyhow!("missing {kind:?} insets"))?;
        // Insets are independent distances from the edges, not coordinates.
        ensure!(
            [rect.left, rect.top, rect.right, rect.bottom]
                .into_iter()
                .all(|v| v >= 0),
            "negative {kind:?} insets: {rect:?}"
        );
        if kind == Ime {
            ensure!(
                (rect.bottom > 0) == ime_shown,
                "IME shown={ime_shown}, cached insets: {rect:?}"
            );
        }
    }
    Ok(())
}
