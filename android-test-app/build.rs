use jbindgen::{AndroidSdk, Builder};
use std::{env, path::PathBuf, process::Command};

fn bind_activity(out: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let game = env::var_os("CARGO_FEATURE_GAME_ACTIVITY").is_some();
    let backend = if game { "game" } else { "native" };
    let wrapper = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "./gradlew"
    };
    for file in [
        wrapper,
        "settings.gradle",
        "build.gradle",
        "gradle.properties",
        "app/build.gradle",
        "app/src/main/java",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    println!("cargo:rerun-if-changed=app/src/{backend}/java");

    // Let Gradle resolve the superclass and its transitive AndroidX dependencies.
    let mut gradle = Command::new(wrapper);
    if game {
        gradle.arg("-PgameActivity");
    }
    if env::var_os("CARGO_FEATURE_API_LEVEL_30").is_some() {
        gradle.arg("-PapiLevel30");
    }
    if !gradle.arg(":app:exportTestActivity").status()?.success() {
        return Err("failed to compile TestActivity for jbindgen".into());
    }
    let class = PathBuf::from("app/build/bindings")
        .join(backend)
        .join("io/github/rust_mobile/android_activity/testapp/TestActivity.class");
    Builder::new()
        .root_path("crate::checks")
        .input_class(class)
        .generate()?
        .write_to_file(out.join("activity.rs"))?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS")? != "android" {
        return Ok(());
    }
    let sdk = AndroidSdk::from_env(36)?;
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=ANDROID_HOME");
    println!("cargo:rerun-if-env-changed=ANDROID_SDK_ROOT");
    for path in [
        &sdk.get_android_jar()?,
        &sdk.get_stubs_src_jar()?,
        &sdk.api_versions_path(),
    ] {
        println!("cargo:rerun-if-changed={}", path.display());
    }

    bind_activity(&out)?;

    // Use an independent binding cache for the API 31 simulation. Never
    // change an availability predicate after API initialization.
    for (module, check, patterns) in [
        (
            "sdk",
            "crate::checks::api_at_least",
            &[
                "android.os.Build",
                "android.util.TimeUtils",
                "android.icu.util.TimeZone",
                "android.os.SystemClock",
                "android.graphics.Color",
                "android.net.Uri",
                "android.bluetooth.BluetoothGatt",
                "android.app.LocaleManager",
            ][..],
        ),
        (
            "api31",
            "crate::checks::api_31_at_least",
            &[
                "android.os.SystemClock",
                "android.bluetooth.BluetoothGatt",
                "android.app.LocaleManager",
            ][..],
        ),
    ] {
        Builder::new()
            .root_path(format!("crate::checks::{module}"))
            .input_android_sdk(
                sdk.api_level,
                patterns.iter().map(|s| s.to_string()).collect(),
            )
            .android_api_check(check)
            .generate()?
            .write_to_file(out.join(format!("{module}.rs")))?;
    }
    Ok(())
}
