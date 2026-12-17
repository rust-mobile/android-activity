//! Build and install prerequisites shared by all host tests.
use anyhow::{Context, Result, ensure};
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, BufReader},
    process::{Child, Command},
    sync::watch,
    time::timeout,
};

pub(super) async fn build(target: &str) -> Result<PathBuf> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut cargo = Command::new(env!("CARGO"));
    cargo.current_dir(project).args([
        "ndk",
        "--platform",
        if cfg!(feature = "api-level-30") {
            "30"
        } else {
            "23"
        },
        "-t",
        target,
        "-o",
        "app/src/main/jniLibs",
        "build",
        "--lib",
    ]);
    if cfg!(feature = "game-activity") {
        cargo.args(["--no-default-features", "--features", "game-activity"]);
    }
    if cfg!(feature = "api-level-30") {
        cargo.args(["--features", "api-level-30"]);
    }
    if env::var_os("ANDROID_NDK_HOME").is_none()
        && let Some(ndk) = env::var_os("ANDROID_NDK_ROOT")
    {
        cargo.env("ANDROID_NDK_HOME", ndk);
    }
    ensure!(
        cargo.status().await.context("cargo ndk")?.success(),
        "Android Rust build failed"
    );
    let wrapper = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    };
    let mut gradle = Command::new(project.join(wrapper));
    if cfg!(feature = "game-activity") {
        gradle.arg("-PgameActivity");
    }
    if cfg!(feature = "api-level-30") {
        gradle.arg("-PapiLevel30");
    }
    let status = gradle
        .current_dir(project)
        .arg(":app:assembleDebug")
        .status()
        .await?;
    ensure!(status.success(), "Gradle failed");
    Ok(project.join("app/build/outputs/apk/debug/app-debug.apk"))
}

fn adb_command(serial: &str) -> Result<Command> {
    let sdk = env::var_os("ANDROID_HOME")
        .or_else(|| env::var_os("ANDROID_SDK_ROOT"))
        .context("Set ANDROID_HOME")?;
    let binary = PathBuf::from(sdk)
        .join("platform-tools")
        .join(format!("adb{}", env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(binary);
    if !serial.is_empty() {
        cmd.args(["-s", serial]);
    }
    cmd.kill_on_drop(true);
    Ok(cmd)
}

pub(super) async fn adb(serial: &str, args: &[&str]) -> Result<String> {
    let output = timeout(
        Duration::from_secs(60),
        adb_command(serial)?.args(args).output(),
    )
    .await??;
    ensure!(
        output.status.success(),
        "adb {args:?}: {} {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    Ok(String::from_utf8(output.stdout)?)
}

// A busy Android system can roll the logcat buffer between two gestures.
// Follow the launch from the start so a later poll cannot lose earlier
// assertions, failure markers or the prefix consumed by Run::expect.
pub(super) struct Logcat {
    _child: Child,
    logs: watch::Receiver<String>,
}

impl Logcat {
    pub(super) fn start(serial: &str, id: &str) -> Result<Self> {
        let mut child = adb_command(serial)?
            .args(["logcat", "-v", "raw", "RustStdoutStderr:I", "*:S"])
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let output = child.stdout.take().context("missing logcat pipe")?;
        let (tx, logs) = watch::channel(String::new());
        tokio::spawn(collect(BufReader::new(output), format!("{id} "), tx));
        Ok(Self {
            _child: child,
            logs,
        })
    }

    pub(super) fn snapshot(&self) -> Result<String> {
        self.logs.has_changed().context("logcat stream ended")?;
        Ok(self.logs.borrow().clone())
    }
}

async fn collect(reader: impl AsyncBufRead + Unpin, prefix: String, tx: watch::Sender<String>) {
    let mut lines = reader.lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some(marker) = line.strip_prefix(&prefix) {
            tx.send_modify(|logs| {
                logs.push_str(marker);
                logs.push('\n');
            });
        }
    }
}

#[tokio::test]
async fn keeps_repeated_events_and_recreation_for_one_launch() {
    let (tx, logs) = watch::channel(String::new());
    let stream = b"123 FAIL unrelated\n12 CREATE restored=false pid=42\n12 WAKE\n12 WAKE\n12 CREATE restored=true pid=42\n";
    collect(&stream[..], "12 ".into(), tx).await;
    assert_eq!(
        *logs.borrow(),
        "CREATE restored=false pid=42\nWAKE\nWAKE\nCREATE restored=true pid=42\n"
    );
}
