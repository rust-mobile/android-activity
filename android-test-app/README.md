# android-activity API tests

This app runs the same Rust event loop with NativeActivity (default) or
GameActivity 4.4.0. Both builds share the same test activities. Rust draws
the input monitor with embedded-graphics into a locked RGBA native window,
using its actual dimensions and row stride. Dropping the lock posts the frame.
The app has no Java UI code, egui dependency or GPU renderer.

## Run the tests

Use Rust 1.90.0 or newer and run these commands in `android-test-app`.
The host tests check rendering, hit testing, lifecycle markers and system
dump parsing without starting Android.

```sh
cargo test
```

For the Android tests, install JDK 17 or newer, Android SDK Platform 36,
Platform Tools, an NDK, the emulator and an x86_64 AVD. Set `ANDROID_HOME`
and optionally `ANDROID_NDK_HOME`. The default AVD touch settings work.
Use an AVD without a PIN, pattern or password. The full suite needs a
non-square screen, a docked soft keyboard and support for `wm density`,
`wm user-rotation` and `cmd uimode night`.
The reference image is Android 16 (API 36.1) with Gboard. Close any writable
instance of that AVD before starting a read-only instance.

```sh
rustup target add x86_64-linux-android
cargo install cargo-ndk
export ANDROID_TEST_AVD=test
cargo test -- --ignored --nocapture
cargo test --no-default-features --features game-activity -- --ignored --nocapture
```

To exercise the optional `ConfigurationRef::screen_round` getter, add the
`api-level-30` feature on API 30 or later. The runner forwards both the
backend and API level to the APK build. These commands each run one test.

```sh
cargo test --features api-level-30 lifecycle_and_configuration -- --ignored --nocapture
cargo test --no-default-features --features game-activity,api-level-30 window_and_ime -- --ignored --nocapture
```

Without `ANDROID_TEST_AVD`, the runner picks the first available AVD. Each
test builds the APK, boots a headless read-only emulator, installs the APK
and stops that emulator afterwards. Tests within one invocation run serially.
Run one invocation at a time because the APK and native libraries are shared.

The [runner](tests/runner/mod.rs) streams logcat to the host and keeps
only markers for the current launch. Inspect `target/android-test-app/<backend>/<scenario>/` under
the android-activity workspace for `markers.log` and, on emulators,
`screenshot.png`. The backend directory is `native` or `game`.

## GitHub Actions

The [CI workflow](../.github/workflows/ci.yml) runs the host tests and all
emulator scenarios on branch pushes, pull requests and manual runs.
It creates an x86_64 Android 36.1 Google Play AVD on a KVM-enabled Linux
runner. NativeActivity runs on Rust 1.90.0 to exercise the minimum supported
toolchain, including jbindgen. GameActivity runs on stable Rust with
`api-level-30` enabled. Cargo builds and launches the APK and manages the
emulator.

To reproduce both jobs, set `ANDROID_TEST_AVD` as above and run the
following from the workspace root.

```sh
rustup toolchain install 1.90.0 --profile minimal --target x86_64-linux-android
cargo +1.90.0 test -p testapp --no-default-features --features native-activity -- --include-ignored --nocapture --test-threads=1
cargo +stable test -p testapp --no-default-features --features game-activity,api-level-30 -- --include-ignored --nocapture --test-threads=1
```

Download `emulator-native-activity` or `emulator-game-activity` from the
workflow run to inspect the scenario logs and screenshots. CI uploads
available diagnostics even when a test fails and retains them for 14 days.

## Custom activity callbacks

The default activity is
[TestActivity](app/src/main/java/io/github/rust_mobile/android_activity/testapp/TestActivity.java).
Use `device.launch_activity("RotationActivity")` to run its subclass that
lets Android recreate the activity on rotation.
Gradle selects one `BaseActivity` source directory at build time.

| Cargo backend | Gradle option | Base class |
| --- | --- | --- |
| `native-activity` (default) | Default | [NativeActivity](app/src/native/java/io/github/rust_mobile/android_activity/testapp/BaseActivity.java) |
| `game-activity` | `-PgameActivity` | [GameActivity](app/src/game/java/io/github/rust_mobile/android_activity/testapp/BaseActivity.java) |

For Android targets, [build.rs](build.rs) runs `:app:exportTestActivity`.
Gradle compiles the shared and selected Java sources with the appropriate
classpath. jbindgen reads the resulting `TestActivity.class` before Rust
builds `libmain.so`. The runner then assembles the APK with the same backend.
Host-only tests skip Gradle.

To add a callback, override the Java method in `TestActivity`, preserve the
base implementation, and forward the event to a private native method.
Implement its generated `TestActivityNativeInterface` method in
[checks.rs](src/checks.rs). The shared subclass owns no widgets, surface
or input queue.

## Finding and adding tests

Each Android scenario is an ignored Cargo test in [cases](cases/mod.rs).
Run `cargo test` to see the descriptions beside the ignored tests. To find
the full names for filtering, run

```sh
cargo test --test android_test_activity -- --ignored --list
```

When a scenario needs checks on both sides, keep its host script and
device code together, as in [cases/input](cases/input). The host drives
Android while the APK observes events through android-activity.

Keep the reason for a regression test, any issue links and the conditions
needed to reproduce it beside the assertion or gesture that exercises it.

For a new host-driven scenario, add a module in [cases/mod.rs](cases/mod.rs)
under `#[cfg(not(target_os = "android"))]`. Give it a unique scenario name
for the launch and artifact directory. The following example could live
in `cases/tap.rs`.

```rust
use crate::runner;
use anyhow::Result;

#[tokio::test]
#[ignore = "Android tap on the first pad"]
async fn tap_first_pad() -> Result<()> {
    runner::run("tap", async |device| {
        let mut run = device.launch().await?;
        let [x, y, ..] = run.layout().await?;
        run.tap(x, y).await?;
        run.expect(&["MOTION Down A 1", "MOTION Up A 1"]).await
    }).await
}
```

The [runner](tests/runner/mod.rs) serializes access to the build and device,
collects diagnostics and shuts down emulators it starts. `device.launch()`
installs the APK and waits for startup checks and a stable, focused frame.
Use `run.expect()` for successive input events and `run.wait_for()` for
other observations. Guard emulator-only operations and changes to system
settings with `device.emulator.is_some()`.

For checks that run on every activity, add a function and a `named_checks!`
entry in [startup.rs](cases/startup.rs) or [sdk.rs](cases/sdk.rs). The same
declaration supplies the APK's functions and the host's expected markers.
For operations triggered by the host, see [window.rs](cases/window.rs).
Its `commands!` entries pair function keys with Android handlers and
supply the command names used in the logs. Register the
scenario in [cases::command](cases/mod.rs) so those keys only have special
meaning during that scenario. Handlers run after `poll_events` returns.

## Connected devices and manual testing

Set `ANDROID_TEST_SERIAL` for an unlocked device. This runs the ADB tests
and skips multi-touch injection and system-wide settings changes, including
when the serial identifies an existing emulator. The default target for a
serial is ARM64. Set `ANDROID_TEST_TARGET` to override it. Selecting
`aarch64-linux-android` without a serial uses the first physical device.

```sh
rustup target add aarch64-linux-android
ANDROID_TEST_SERIAL=DEVICE_SERIAL cargo test -- --ignored --nocapture
```

For manual testing, build the matching Rust library and APK. Use the ABI
of your device and choose one pair of commands.

```sh
# NativeActivity
cargo ndk --platform 23 -t arm64-v8a -o app/src/main/jniLibs build --lib
./gradlew installDebug

# GameActivity
cargo ndk --platform 23 -t arm64-v8a -o app/src/main/jniLibs build --lib --no-default-features --features game-activity
./gradlew -PgameActivity installDebug

adb shell am start -n io.github.rust_mobile.android_activity.testapp/.TestActivity
adb logcat -v raw RustStdoutStderr:I '*:S'
```

Touch the pads, hold multiple fingers or use a hardware keyboard. The
monitor displays active contacts, the peak count, the last motion and key
events and the most recent printable characters.
