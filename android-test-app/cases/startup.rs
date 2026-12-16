//! Device checks shared by all scenarios. STARTUP runs in android_main;
//! FIRST_START waits for Android to finish initializing the activity.

named_checks! {
    STARTUP: fn(&android_activity::AndroidApp) -> anyhow::Result<()>,
    "app-and-rect" => app_and_rect,
    "resources" => resources,
    "input-types" => input_types,
    "key-map" => key_map,
}

named_checks! {
    FIRST_START: fn(&android_activity::AndroidApp) -> anyhow::Result<()>,
    "initial-text" => initial_text,
}

#[cfg(not(target_os = "android"))]
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    STARTUP.iter().chain(FIRST_START).copied()
}

#[cfg(target_os = "android")]
mod device {
    use android_activity::{
        AndroidApp, Rect,
        input::{
            ButtonState, ImeOptions, InputType, InputTypeClass, KeyMapChar, KeyboardType, Keycode,
            MetaState, Source, TextInputAction, ToolType,
        },
        ndk::asset::AssetManager,
        ndk_sys::ARect,
    };
    use anyhow::{Context, Result, ensure};
    use std::sync::OnceLock;

    pub(super) fn app_and_rect(app: &AndroidApp) -> Result<()> {
        ensure!(app == &app.clone());
        ensure!(app.native_window().is_none());
        ensure!(Rect::empty() == Rect::default());
        let rect = Rect {
            left: 1,
            top: 2,
            right: 3,
            bottom: 4,
        };
        let raw = ARect::from(rect.clone());
        ensure!((raw.left, raw.top, raw.right, raw.bottom) == (1, 2, 3, 4));
        ensure!(Rect::from(raw) == rect);
        Ok(())
    }

    /// Regression for https://github.com/rust-mobile/android-activity/pull/252.
    ///
    /// GameActivity initializes GameTextInput during onCreate. At the first
    /// Start its text pointer can still be null with length zero. Reading it
    /// used to abort debug builds in slice::from_raw_parts. Setting text first
    /// masks the bug. Run once per activity, including after recreation, since
    /// a later Start on the same instance may legitimately retain an edit.
    /// Any GameActivity scenario should log "API initial-text" before READY.
    pub(super) fn initial_text(app: &AndroidApp) -> Result<()> {
        let state = app.text_input_state();
        ensure!(
            state.text.is_empty()
                && state.selection.start == 0
                && state.selection.end == 0
                && state
                    .compose_region
                    .is_none_or(|span| span.start == 0 && span.end == 0),
            "unexpected initial text state {state:?}"
        );
        Ok(())
    }

    pub(super) fn resources(app: &AndroidApp) -> Result<()> {
        // Reuse the original application-scoped manager after the Activity is recreated.
        static ASSETS: OnceLock<AssetManager> = OnceLock::new();
        let assets = ASSETS.get_or_init(|| app.asset_manager());
        let mut probe = assets.open(c"probe.txt").context("missing test asset")?;
        ensure!(probe.buffer()? == include_bytes!("../app/src/main/assets/probe.txt"));
        ensure!(assets.open(c"absent.txt").is_none());
        let internal = app.internal_data_path().context("no internal data path")?;
        ensure!(internal.is_absolute() && internal.is_dir(), "{internal:?}");
        // External storage and expansion files can be absent.
        for path in [app.external_data_path(), app.obb_path()]
            .into_iter()
            .flatten()
        {
            ensure!(path.is_absolute() && path != internal, "{path:?}");
        }
        Ok(())
    }

    pub(super) fn input_types(_app: &AndroidApp) -> Result<()> {
        ensure!(Source::Touchscreen.is_pointer_class() && !Source::Touchscreen.is_button_class());
        ensure!(Source::Keyboard.is_button_class() && Source::Joystick.is_joystick_class());
        ensure!(Source::Touchpad.is_position_class() && Source::Trackball.is_trackball_class());
        ensure!(u32::from(ToolType::from(0xfeed)) == 0xfeed);
        use android_activity::input::{EdgeFlags, KeyEventFlags, MotionEventFlags};
        // Check each bit both in isolation and with only that bit cleared.
        macro_rules! check_bits {
            ($ty:ident, $($method:ident => $flag:ident),+ $(,)?) => {
                $({
                    let bit = android_activity::ndk_sys::$flag;
                    ensure!($ty(bit).$method() && !$ty(!bit).$method(), stringify!($method));
                })+
            };
        }
        check_bits!(MetaState,
            shift_on => AMETA_SHIFT_ON, shift_left_on => AMETA_SHIFT_LEFT_ON, shift_right_on => AMETA_SHIFT_RIGHT_ON,
            alt_on => AMETA_ALT_ON, alt_left_on => AMETA_ALT_LEFT_ON, alt_right_on => AMETA_ALT_RIGHT_ON,
            ctrl_on => AMETA_CTRL_ON, ctrl_left_on => AMETA_CTRL_LEFT_ON, ctrl_right_on => AMETA_CTRL_RIGHT_ON,
            meta_on => AMETA_META_ON, meta_left_on => AMETA_META_LEFT_ON, meta_right_on => AMETA_META_RIGHT_ON,
            sym_on => AMETA_SYM_ON, function_on => AMETA_FUNCTION_ON, caps_lock_on => AMETA_CAPS_LOCK_ON,
            num_lock_on => AMETA_NUM_LOCK_ON, scroll_lock_on => AMETA_SCROLL_LOCK_ON,
        );
        check_bits!(ButtonState,
            primary => AMOTION_EVENT_BUTTON_PRIMARY, secondary => AMOTION_EVENT_BUTTON_SECONDARY,
            teriary => AMOTION_EVENT_BUTTON_TERTIARY, back => AMOTION_EVENT_BUTTON_BACK,
            forward => AMOTION_EVENT_BUTTON_FORWARD, stylus_primary => AMOTION_EVENT_BUTTON_STYLUS_PRIMARY,
            stylus_secondary => AMOTION_EVENT_BUTTON_STYLUS_SECONDARY,
        );
        check_bits!(EdgeFlags,
            top => AMOTION_EVENT_EDGE_FLAG_TOP, bottom => AMOTION_EVENT_EDGE_FLAG_BOTTOM,
            left => AMOTION_EVENT_EDGE_FLAG_LEFT, right => AMOTION_EVENT_EDGE_FLAG_RIGHT,
        );
        check_bits!(MotionEventFlags, window_is_obscured => AMOTION_EVENT_FLAG_WINDOW_IS_OBSCURED);
        check_bits!(KeyEventFlags,
            cancelled => AKEY_EVENT_FLAG_CANCELED, cancelled_long_press => AKEY_EVENT_FLAG_CANCELED_LONG_PRESS,
            editor_action => AKEY_EVENT_FLAG_EDITOR_ACTION, fallback => AKEY_EVENT_FLAG_FALLBACK,
            from_system => AKEY_EVENT_FLAG_FROM_SYSTEM, keep_touch_mode => AKEY_EVENT_FLAG_KEEP_TOUCH_MODE,
            long_press => AKEY_EVENT_FLAG_LONG_PRESS, soft_keyboard => AKEY_EVENT_FLAG_SOFT_KEYBOARD,
            tracking => AKEY_EVENT_FLAG_TRACKING, virtual_hard_key => AKEY_EVENT_FLAG_VIRTUAL_HARD_KEY,
            woke_here => AKEY_EVENT_FLAG_WOKE_HERE,
        );
        let mut options = ImeOptions::IME_FLAG_NO_FULLSCREEN;
        options.set_action(TextInputAction::Search);
        ensure!(options.action() == TextInputAction::Search);
        options.set_action(TextInputAction::Done);
        ensure!(
            options.action() == TextInputAction::Done
                && options.contains(ImeOptions::IME_FLAG_NO_FULLSCREEN)
        );
        let input_type = InputType::TYPE_CLASS_TEXT | InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        ensure!(input_type.class() == InputTypeClass::Text);
        Ok(())
    }

    pub(super) fn key_map(app: &AndroidApp) -> Result<()> {
        // Android's virtual keyboard has a stable mapping regardless of the hardware layout.
        ensure!(matches!(
            app.device_key_character_map(0),
            Err(android_activity::error::AppError::JavaError(_))
        ));
        let map = app.device_key_character_map(-1)?;
        let keyboard = map.get_keyboard_type()?;
        ensure!(
            keyboard == KeyboardType::Full,
            "virtual keyboard reported {keyboard:?}"
        );
        ensure!(map.get(Keycode::A, MetaState(0))? == KeyMapChar::Unicode('a'));
        ensure!(map.clone().get(Keycode::A, MetaState(1))? == KeyMapChar::Unicode('A'));
        ensure!(map.get(Keycode::ShiftLeft, MetaState(0))? == KeyMapChar::None);
        ensure!(map.get_dead_char('`', 'e')? == Some('è'));
        ensure!(map.get_dead_char('^', ' ')? == Some('^'));
        Ok(())
    }
}
