//! Host support shared by the Android scenarios. Keep test-specific ADB
//! commands, observations and assertions in the scenario modules.
use std::{
    env,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use android_emulator::{
    EmulatorClient, EmulatorConfig,
    proto::{ImageFormat, image_format::ImgFormat},
};
use anyhow::{Context, Result, bail, ensure};
use tokio::time::sleep;

pub(crate) const PACKAGE: &str = "io.github.rust_mobile.android_activity.testapp";
pub(crate) const JAVA_RESUME: &str = if cfg!(feature = "game-activity") {
    "JAVA resume com.google.androidgamesdk.GameActivity"
} else {
    "JAVA resume android.app.NativeActivity"
};
mod android;
mod markers;
use android::{Logcat, adb, build};
use markers::{complete, match_events};
pub(crate) use markers::{ready, stable_layout, targets};

pub(crate) struct Device<'a> {
    serial: &'a str,
    apk: &'a Path,
    scenario: &'a str,
    pub(crate) emulator: Option<&'a mut EmulatorClient>,
}

impl<'a> Device<'a> {
    pub(crate) async fn adb(&self, args: &[&str]) -> Result<String> {
        adb(self.serial, args).await
    }

    pub(crate) async fn launch(&self) -> Result<Run<'a>> {
        self.launch_activity("TestActivity").await
    }

    pub(crate) async fn launch_activity(&self, class: &str) -> Result<Run<'a>> {
        launch(self.serial, self.apk, self.scenario, class).await
    }
}

pub(crate) struct Run<'a> {
    serial: &'a str,
    out: PathBuf,
    logcat: Logcat,
    consumed: usize,
    commands: usize,
}

impl Run<'_> {
    pub(crate) async fn adb(&self, args: &[&str]) -> Result<String> {
        adb(self.serial, args).await
    }

    pub(crate) async fn layout(&self) -> Result<[i32; 4]> {
        self.wait_for("focused frame", targets).await
    }

    pub(crate) async fn tap(&self, x: i32, y: i32) -> Result<()> {
        self.adb(&["shell", "input", "tap", &x.to_string(), &y.to_string()])
            .await?;
        Ok(())
    }

    // Wait for each gesture before injecting the next one. In particular,
    // GameActivity buffers keys and motion separately and drains keys first.
    pub(crate) async fn expect(&mut self, expected: &[impl AsRef<str>]) -> Result<()> {
        self.consumed = self
            .wait_for(
                expected.last().context("empty input expectation")?.as_ref(),
                |logs| match_events(logs, self.consumed, expected),
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn marker(&self, marker: &str) -> Result<()> {
        self.wait_for(marker, |logs| {
            Ok(logs.lines().any(|l| l == marker).then_some(()))
        })
        .await
    }

    pub(crate) async fn command(&mut self, command: crate::cases::Command) -> Result<()> {
        let crate::cases::Command { key, name } = command;
        adb(
            self.serial,
            &["shell", "input", "keyevent", &format!("KEYCODE_{key}")],
        )
        .await?;
        // A test may send the same command more than once.
        self.wait_for(&format!("COMMAND {name}"), |logs| {
            let Some(ack) = logs
                .lines()
                .filter_map(|line| line.strip_prefix("COMMAND "))
                .nth(self.commands)
            else {
                return Ok(None);
            };
            ensure!(ack == name, "expected command {name}, got {ack}");
            Ok(Some(()))
        })
        .await?;
        self.commands += 1;
        Ok(())
    }

    pub(crate) async fn wait_for<T>(
        &self,
        description: &str,
        mut check: impl FnMut(&str) -> Result<Option<T>>,
    ) -> Result<T> {
        let mut logs = String::new();
        for _ in 0..60 {
            logs = self.logcat.snapshot()?;
            std::fs::write(self.out.join("markers.log"), &logs)?;
            if complete(&logs)?
                && let Some(value) = check(&logs)?
            {
                return Ok(value);
            }
            sleep(Duration::from_millis(200)).await;
        }
        bail!("Timed out waiting for {description}:\n{logs}");
    }
}

async fn launch<'a>(serial: &'a str, apk: &Path, scenario: &str, class: &str) -> Result<Run<'a>> {
    adb(
        serial,
        &["install", "-r", apk.to_str().context("invalid APK path")?],
    )
    .await?;
    let activity = format!("{PACKAGE}/.{class}");
    // A per-launch token works on Android 6, where logcat lacks --pid.
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos()
        .to_string();
    let logcat = Logcat::start(serial, &id)?;
    let launch = adb(
        serial,
        &[
            "shell", "am", "start", "-W", "-S", "-n", &activity, "--es", "run", &id, "--es",
            "scenario", scenario,
        ],
    )
    .await?;
    ensure!(
        launch.contains("Status: ok"),
        "Activity launch failed: {launch}"
    );
    let run = Run {
        out: output(scenario),
        consumed: 0,
        commands: 0,
        serial,
        logcat,
    };
    let mut focused = None;
    run.wait_for("stable focused activity", |logs| {
        stable_layout(logs, false, &mut focused, Instant::now())
    })
    .await?;
    Ok(run)
}

fn output(scenario: &str) -> PathBuf {
    let backend = if cfg!(feature = "game-activity") {
        "game"
    } else {
        "native"
    };
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/android-test-app")
        .join(backend)
        .join(scenario)
}

/// Run a scenario with an exclusive device. The callback decides when to
/// launch so that any device preparation stays next to the test.
pub(crate) async fn run(
    name: &str,
    test: impl AsyncFnOnce(Device<'_>) -> Result<()>,
) -> Result<()> {
    println!("Running {name} (artifacts in {})", output(name).display());
    run_exclusive(name, test)
        .await
        .with_context(|| format!("Android scenario {name}"))
}

async fn run_exclusive(
    scenario: &str,
    test: impl AsyncFnOnce(Device<'_>) -> Result<()>,
) -> Result<()> {
    // The tests share Gradle output, an AVD and the installed package.
    static DEVICE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = DEVICE.lock().await;
    std::fs::create_dir_all(output(scenario))?;
    tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
        .with_ansi(false)
        .try_init()
        .ok();
    let serial = env::var("ANDROID_TEST_SERIAL")
        .or_else(|_| env::var("ANDROID_TEST_DEVICE_SERIAL"))
        .ok();
    let target = env::var("ANDROID_TEST_TARGET").unwrap_or_else(|_| {
        if serial.is_some() {
            "aarch64-linux-android"
        } else {
            "x86_64-linux-android"
        }
        .into()
    });
    let apk = build(&target).await?;
    if let Some(serial) = serial {
        return test(Device {
            serial: &serial,
            apk: &apk,
            scenario,
            emulator: None,
        })
        .await;
    }
    if target == "aarch64-linux-android" {
        let devices = adb("", &["devices"]).await?;
        let serial = devices
            .lines()
            .filter_map(|s| s.strip_suffix("\tdevice"))
            .find(|s| !s.starts_with("emulator-"))
            .context("No physical device connected")?;
        return test(Device {
            serial,
            apk: &apk,
            scenario,
            emulator: None,
        })
        .await;
    }
    let available = android_emulator::list_avds().await?;
    let avd = env::var("ANDROID_TEST_AVD")
        .ok()
        .or_else(|| available.first().cloned())
        .context("Create an x86_64 AVD first")?;
    ensure!(
        available.contains(&avd),
        "AVD {avd:?} not found, available AVDs {available:?}"
    );
    // Avoid a gRPC port already used by an emulator outside this AVD home.
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port();
    let instance = EmulatorConfig::new(avd)
        .with_grpc_port(port)
        .with_read_only(true)
        .with_window(false)
        .with_boot_animation(false)
        .with_snapshot_load(false)
        .with_snapshot_save(false)
        .with_extra_args(vec![
            "-gpu".into(),
            "swiftshader".into(),
            "-no-audio".into(),
        ])
        .spawn()
        .await?;
    let result = async {
        let mut client = instance
            .connect(Some(Duration::from_secs(50)), true)
            .await?;
        client
            .wait_until_booted(Duration::from_secs(180), None)
            .await?;
        adb(instance.serial(), &["shell", "input", "keyevent", "82"]).await?;
        let result = test(Device {
            serial: instance.serial(),
            apk: &apk,
            scenario,
            emulator: Some(&mut client),
        })
        .await;
        sleep(Duration::from_millis(250)).await;
        let screenshot = client
            .protocol_mut()
            .get_screenshot(ImageFormat {
                format: ImgFormat::Png.into(),
                ..Default::default()
            })
            .await;
        // Preserve the input failure if the emulator also failed to capture a frame.
        match screenshot {
            Ok(image) => std::fs::write(
                output(scenario).join("screenshot.png"),
                image.into_inner().image,
            )?,
            Err(error) if result.is_ok() => return Err(error.into()),
            Err(_) => {}
        }
        result
    }
    .await;
    let cleanup = instance.kill().await;
    result?;
    cleanup?;
    Ok(())
}
