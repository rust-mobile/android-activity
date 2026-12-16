//! JNI smoke tests. The Java loop calls nativeRunTest with successive
//! indices until the APK returns null. The host checks names and order.
named_checks! {
    CHECKS: fn(&mut jni::Env) -> anyhow::Result<String>,
    "Build" => build,
    "URI parsing" => uri,
    "Color" => color,
    "Map" => map,
    "Device API" => device_api,
    "API 31 ceiling" => api_31,
    "Time zone" => time_zone,
}

#[cfg(target_os = "android")]
mod device {
    use crate::checks::{DEVICE, api31, sdk};
    use android_activity::AndroidApp;
    use anyhow::{Result, ensure};
    use jni::{Env, errors::Error, jni_sig, jni_str, objects::JMap};
    use sdk::android::{
        bluetooth::BluetoothGatt,
        graphics::Color,
        net::Uri,
        os::{Build, BuildVERSION, SystemClock},
    };

    pub(super) fn build(env: &mut Env) -> Result<String> {
        let sdk = BuildVERSION::SDK_INT(env)?;
        ensure!(
            Some(sdk as u32) == DEVICE.map(|v| v.0),
            "SDK_INT and system property disagree"
        );
        ensure!(sdk == AndroidApp::sdk_version());
        Ok(format!(
            "{} · Android {}",
            Build::MODEL(env)?,
            BuildVERSION::RELEASE(env)?
        ))
    }

    pub(super) fn uri(env: &mut Env) -> Result<String> {
        let text = env.new_string("https://example.org/sdk?level=31")?;
        let uri = Uri::parse(env, text)?;
        ensure!(uri.get_host(env)?.to_string() == "example.org");
        ensure!(uri.get_path(env)?.to_string() == "/sdk");
        let key = env.new_string("level")?;
        ensure!(uri.get_query_parameter(env, key)?.to_string() == "31");
        Ok("Host, path and query matched".into())
    }

    pub(super) fn color(env: &mut Env) -> Result<String> {
        let text = env.new_string("#1479ba")?;
        let pixel = Color::parse_color(env, text)?;
        ensure!(pixel as u32 == 0xff1479ba && Color::red_int(env, pixel)? == 20);
        Ok("Parsed #1479ba and checked the red channel".into())
    }

    pub(super) fn map(env: &mut Env) -> Result<String> {
        let obj = env.new_object(jni_str!("java/util/HashMap"), jni_sig!("()V"), &[])?;
        let map = JMap::cast_local(env, obj)?;
        let key = env.new_string("key")?;
        let fallback = env.new_string("fallback")?;
        ensure!(map.get(env, &key)?.is_none());
        let result = map.get_or_default(env, &key, &fallback);
        Ok(if BuildVERSION::SDK_INT(env)? >= 24 {
            ensure!(env.is_same_object(result?, &fallback)?);
            "getOrDefault returned the fallback".into()
        } else {
            ensure!(matches!(result, Err(Error::UnsupportedVersion)));
            ensure!(map.is_empty(env)?);
            "Basic operations available before API 24".into()
        })
    }

    pub(super) fn device_api(env: &mut Env) -> Result<String> {
        let sdk = BuildVERSION::SDK_INT(env)?;
        ensure!(SystemClock::uptime_millis(env)? >= 0);
        ensure!(BluetoothGatt::GATT_SUCCESS(env)? == 0);
        ensure!(sdk::android::app::LocaleManagerAPI::is_available() == (sdk >= 33));
        if sdk >= 35 {
            ensure!(SystemClock::uptime_nanos(env)? > 0);
            ensure!(BluetoothGatt::GATT_CONNECTION_TIMEOUT(env)? != 0);
        } else {
            ensure!(matches!(
                SystemClock::uptime_nanos(env),
                Err(Error::UnsupportedVersion)
            ));
            ensure!(matches!(
                BluetoothGatt::GATT_CONNECTION_TIMEOUT(env),
                Err(Error::UnsupportedVersion)
            ));
        }
        if sdk >= 36 {
            let full = BuildVERSION::SDK_INT_FULL(env)?;
            ensure!(Build::get_major_sdk_version(env, full)? == sdk);
        }
        Ok(format!(
            "{sdk} Clock, Bluetooth GATT and locale availability"
        ))
    }

    pub(super) fn api_31(env: &mut Env) -> Result<String> {
        let loader = Default::default();
        use api31::android::{app::LocaleManagerAPI, bluetooth::BluetoothGatt, os::SystemClock};
        api31::jni_init(env, &loader)?;
        ensure!(!LocaleManagerAPI::is_available());
        ensure!(matches!(
            LocaleManagerAPI::get(env, &loader),
            Err(Error::UnsupportedVersion)
        ));
        ensure!(matches!(
            SystemClock::uptime_nanos(env),
            Err(Error::UnsupportedVersion)
        ));
        ensure!(matches!(
            BluetoothGatt::GATT_CONNECTION_TIMEOUT(env),
            Err(Error::UnsupportedVersion)
        ));
        ensure!(!env.exception_check());
        ensure!(SystemClock::uptime_millis(env)? >= 0 && BluetoothGatt::GATT_SUCCESS(env)? == 0);
        Ok("New class, method and field skipped".into())
    }

    pub(super) fn time_zone(env: &mut Env) -> Result<String> {
        use sdk::android::{
            icu::util::{TimeZone, TimeZoneAPI},
            util::TimeUtils,
        };
        let db = TimeUtils::get_time_zone_database_version(env)?;
        ensure!(!db.is_null());
        Ok(if BuildVERSION::SDK_INT(env)? >= 24 {
            let zone = TimeZone::get_default(env)?;
            let id = zone.get_id(env)?;
            ensure!(!id.is_null());
            format!("{id} · Database {db}")
        } else {
            ensure!(!TimeZoneAPI::is_available());
            ensure!(matches!(
                TimeZone::get_default(env),
                Err(Error::UnsupportedVersion)
            ));
            format!("Database {db} · ICU skipped")
        })
    }
}
