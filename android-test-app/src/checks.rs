use android_activity::AndroidApp;
use anyhow::{Context, Result};
use jni::{
    Env, JavaVM,
    errors::Error,
    objects::{Global, JObject, JString},
    refs::LoaderContext,
};
use std::sync::LazyLock;

#[allow(non_camel_case_types, non_snake_case, clippy::too_many_arguments)]
pub(crate) mod sdk {
    include!(concat!(env!("OUT_DIR"), "/sdk.rs"));
}
pub(crate) mod api31 {
    include!(concat!(env!("OUT_DIR"), "/api31.rs"));
}

jni::bind_java_type! {
    Intent => "android.content.Intent",
    methods { fn get_string_extra(name: JString) -> JString, }
}
include!(concat!(env!("OUT_DIR"), "/activity.rs"));
use io::github::rust_mobile::android_activity::testapp::{
    TestActivity, TestActivityAPI, TestActivityNativeInterface,
};
// Read properties without JNI. Using the generated Build binding here
// would re-enter the very API cache that is being initialized.
pub(crate) static DEVICE: LazyLock<Option<(u32, u32)>> = LazyLock::new(|| {
    let props = android_system_properties::AndroidSystemProperties::new();
    let major = props.get("ro.build.version.sdk")?.parse().ok()?;
    let minor = props
        .get("ro.build.version.sdk_full")
        .and_then(|v| v.split_once('.')?.1.parse().ok())
        .unwrap_or(0);
    Some((major, minor))
});

fn api_at_least(sdk: u32, major: u32, minor: u32) -> bool {
    // Rely only on platform guarantees, not optional SDK extensions.
    sdk == 0 && DEVICE.is_some_and(|level| level >= (major, minor))
}

fn api_31_at_least(sdk: u32, major: u32, minor: u32) -> bool {
    (major, minor) <= (31, 0) && api_at_least(sdk, major, minor)
}

#[derive(Debug, thiserror::Error)]
pub enum TestError {
    #[error(transparent)]
    Jni(#[from] Error),
    #[error(transparent)]
    Check(#[from] anyhow::Error),
}

impl TestActivityNativeInterface for TestActivityAPI {
    type Error = TestError;

    fn native_run_test<'local>(
        env: &mut Env<'local>,
        _this: TestActivity<'local>,
        index: i32,
    ) -> Result<JString<'local>, Self::Error> {
        if index < 0 {
            return Err(anyhow::anyhow!("invalid check index").into());
        }
        let Some(&(name, check)) = crate::cases::sdk::CHECKS.get(index as usize) else {
            return Ok(JString::null());
        };
        let detail = check(env).context(name)?;
        Ok(env.new_string(format!("{name}\n{detail}"))?)
    }

    fn native_lifecycle<'local>(
        env: &mut Env<'local>,
        this: TestActivity<'local>,
        event: JString<'local>,
    ) -> Result<(), Self::Error> {
        println!("{} JAVA {event}", this.run_id(env)?);
        Ok(())
    }

    fn native_on_new_intent<'local>(
        env: &mut Env<'local>,
        this: TestActivity<'local>,
        intent: JObject<'local>,
    ) -> Result<(), Self::Error> {
        let intent = Intent::cast_local(env, intent)?;
        let key = env.new_string("probe")?;
        let probe = intent.get_string_extra(env, key)?;
        if !probe.is_null() {
            println!("{} INTENT {probe}", this.run_id(env)?);
        }
        Ok(())
    }
}

pub fn launch(app: &AndroidApp) -> Result<(String, String)> {
    JavaVM::singleton()?.attach_current_thread(|env| {
        let raw = app.activity_as_ptr().cast();
        // SAFETY: AndroidApp owns this global reference for the duration of the borrow.
        let activity = unsafe { env.as_cast_raw::<Global<TestActivity>>(&raw)? };
        Ok((
            activity.run_id(env)?.to_string(),
            activity.scenario(env)?.to_string(),
        ))
    })
}

// Use the application's class loader and run the Java-to-Rust checks while
// android_on_create still owns the Java main thread's JNI frame.
pub fn run(env: &mut Env, activity: &JObject) -> Result<String> {
    jni_init(env, &LoaderContext::FromObject(activity))?;
    sdk::jni_init(env, &Default::default())?;
    let activity = env.as_cast::<TestActivity>(activity)?;
    Ok(activity.run_checks(env)?.to_string())
}
