//! Tests shared between the host runner and the APK. Host-only scenarios
//! need only a module here and an ignored async test calling runner::run.

// Compile a single declaration into executable checks in the APK and
// expected names on the host. The host never links the Android-only APIs.
macro_rules! named_checks {
    ($list:ident: $signature:ty, $($label:literal => $function:ident),+ $(,)?) => {
        #[cfg(target_os = "android")]
        pub(crate) const $list: &[(&str, $signature)] = &[$(($label, device::$function)),+];

        #[cfg(not(target_os = "android"))]
        pub(crate) const $list: &[&str] = &[$($label),+];
    };
}

#[derive(Clone, Copy)]
pub(crate) struct Command {
    pub(crate) name: &'static str,
    #[cfg(not(target_os = "android"))]
    pub(crate) key: &'static str,
    #[cfg(target_os = "android")]
    pub(crate) run: fn(&android_activity::AndroidApp) -> anyhow::Result<()>,
}

macro_rules! commands {
    ($($name:ident($key:ident) => $action:expr),+ $(,)?) => {
        $(const $name: $crate::cases::Command = $crate::cases::Command {
            name: stringify!($name),
            #[cfg(not(target_os = "android"))]
            key: stringify!($key),
            #[cfg(target_os = "android")]
            run: $action,
        };)+

        #[cfg(target_os = "android")]
        pub(super) fn command(key: android_activity::input::Keycode) -> Option<$crate::cases::Command> {
            match key {
                $(android_activity::input::Keycode::$key => Some($name),)+
                _ => None,
            }
        }
    };
}

// Only opt into commands for launches of the corresponding scenario.
// Ordinary keyboard events and manual launches stay untouched.
#[cfg(target_os = "android")]
pub(crate) fn command(scenario: &str, key: android_activity::input::Keycode) -> Option<Command> {
    match scenario {
        window::ID => window::command(key),
        _ => None,
    }
}

pub(crate) mod input {
    #[cfg(target_os = "android")]
    pub(crate) mod device;
    #[cfg(not(target_os = "android"))]
    mod host;
}

pub(crate) mod lifecycle {
    #[cfg(target_os = "android")]
    pub(crate) mod device;
    #[cfg(not(target_os = "android"))]
    mod host;
}

pub(crate) mod sdk;
pub(crate) mod startup;
pub(crate) mod window;
