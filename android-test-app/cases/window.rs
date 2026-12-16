//! Host and activity sides of the window and IME scenario.
pub(crate) const ID: &str = "window";

#[cfg(not(target_os = "android"))]
mod host;

#[cfg(target_os = "android")]
use android_activity::{
    WindowManagerFlags as Flags,
    input::{Axis, ImeOptions, InputType, TextInputAction, TextInputState, TextSpan},
};
#[cfg(target_os = "android")]
use anyhow::ensure;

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
}
