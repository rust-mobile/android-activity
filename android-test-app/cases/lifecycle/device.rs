//! Observe each activity, even outside the lifecycle scenario. Changes to
//! density and orientation should update the live configuration and leave
//! the original copy intact. Both restore paths should agree on recreation.
use crate::cases::startup::{FIRST_START, STARTUP};
use android_activity::{
    AndroidApp, ConfigurationRef, MainEvent, OnCreateState,
    ndk::{configuration::Configuration, looper::ForeignLooper},
};
use anyhow::{Context, Result, ensure};
use jni::{
    JavaVM,
    objects::{Global, JObject},
};
use std::{
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};

const STATE: &[u8] = b"activity\0state\xff";

struct Creation {
    activity: Global<JObject<'static>>,
    thread: thread::ThreadId,
    saved: Vec<u8>,
    report: String,
}

// The test has one activity. Consume the record once per android_main, including
// on recreation in the same process. Never retain the borrowed JNI reference.
static CREATED: Mutex<Option<Result<Creation>>> = Mutex::new(None);

#[unsafe(no_mangle)]
fn android_on_create(state: &OnCreateState) {
    let capture = || -> Result<Creation> {
        let vm = JavaVM::singleton()?;
        ensure!(vm.get_raw().cast() == state.vm_as_ptr());
        let raw = state.activity_as_ptr().cast();
        let (activity, report) = vm.attach_current_thread(|env| -> Result<_> {
            // SAFETY: OnCreateState lends this reference until this hook returns.
            let activity = unsafe { env.as_cast_raw::<JObject>(&raw)? };
            let report = crate::checks::run(env, &activity)?;
            Ok((env.new_global_ref(&*activity)?, report))
        })?;
        Ok(Creation {
            activity,
            report,
            thread: thread::current().id(),
            saved: state.saved_state().to_vec(),
        })
    };
    *CREATED.lock().unwrap() = Some(capture());
}

fn creation(app: &AndroidApp) -> Result<Creation> {
    let created = CREATED
        .lock()
        .unwrap()
        .take()
        .context("missing android_on_create")??;
    let vm = JavaVM::singleton()?;
    ensure!(vm.get_raw().cast() == app.vm_as_ptr());
    vm.attach_current_thread(|env| -> Result<()> {
        let raw = app.activity_as_ptr().cast();
        // SAFETY: AndroidApp owns the global reference throughout this borrow.
        let actual = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
        ensure!(env.is_same_object(&*actual, &created.activity)?);
        Ok(())
    })?;
    ensure!(created.thread != thread::current().id());
    ensure!(created.saved.is_empty() || created.saved == STATE);
    Ok(created)
}

fn configuration(live: &ConfigurationRef) -> Result<Configuration> {
    let copy = live.copy();
    macro_rules! compare {
        ($($field:ident),+) => {
            $(ensure!(live.$field() == copy.$field(), "config mismatch: {}", stringify!($field));)+
        };
    }
    compare!(
        country,
        density,
        keyboard,
        keys_hidden,
        language,
        layout_direction,
        mcc,
        mnc,
        nav_hidden,
        navigation,
        orientation,
        screen_height_dp,
        screen_width_dp,
        screen_long,
        screen_size,
        sdk_version,
        smallest_screen_width_dp,
        touchscreen,
        ui_mode_night,
        ui_mode_type
    );
    #[cfg(feature = "api-level-30")]
    compare!(screen_round);
    ensure!(copy.screen_width_dp().is_some_and(|w| w > 0));
    ensure!(copy.screen_height_dp().is_some_and(|h| h > 0));
    ensure!(copy.sdk_version() == AndroidApp::sdk_version());
    Ok(copy)
}

pub struct Suite {
    live: ConfigurationRef,
    initial: Configuration,
    first_resume: Option<bool>,
    java_thread: thread::ThreadId,
    callback: Option<mpsc::Receiver<bool>>,
    awake: bool,
    terminating: bool,
}

impl Suite {
    pub fn start(app: &AndroidApp, id: &str) -> Result<(Self, usize)> {
        let created = creation(app)?;
        let restored = !created.saved.is_empty();
        println!("{id} CREATE restored={restored} pid={}", std::process::id());
        for &(name, check) in STARTUP {
            check(app).context(name)?;
            println!("{id} API {name}");
        }
        let live = app.config();
        ensure!(live == app.clone().config());
        let initial = configuration(&live)?;
        if let Some(dpi) = initial.density() {
            println!("{id} INITIAL_DPI {dpi}");
        }
        println!(
            "{id} CONFIG {:?} {:?} {:?}",
            initial.orientation(),
            initial.screen_width_dp(),
            initial.screen_height_dp()
        );
        println!("{id} API startup");
        let count = created.report.lines().count();
        for check in created.report.lines() {
            println!("{id} PASS {check}");
        }
        println!("{id} COMPLETE {count}");
        Ok((
            Self {
                live,
                initial,
                first_resume: Some(restored),
                java_thread: created.thread,
                callback: None,
                awake: false,
                terminating: false,
            },
            count,
        ))
    }

    pub fn lifecycle(&mut self, app: &AndroidApp, id: &str, event: &MainEvent) -> Result<()> {
        let name = match event {
            MainEvent::Start => {
                if self.first_resume.is_some() {
                    for &(name, check) in FIRST_START {
                        check(app).context(name)?;
                        println!("{id} API {name}");
                    }
                }
                "start"
            }
            MainEvent::Resume { loader, .. } => {
                let saved = loader.load();
                if let Some(restored) = self.first_resume.take() {
                    ensure!(
                        saved.is_some() == restored,
                        "onCreate and Resume disagree on saved state"
                    );
                }
                ensure!(
                    saved.as_deref().is_none_or(|v| v == STATE),
                    "unexpected resume state {saved:?}"
                );
                "resume"
            }
            MainEvent::InitWindow { .. } => {
                let window = app.native_window().context("missing window on init")?;
                ensure!(window.width() > 0 && window.height() > 0);
                "init"
            }
            MainEvent::TerminateWindow { .. } => {
                ensure!(
                    app.native_window().is_some(),
                    "window released before termination callback"
                );
                self.terminating = true;
                "term"
            }
            MainEvent::ConfigChanged { .. } => {
                let current = configuration(&self.live)?;
                ensure!(current == app.config().copy());
                if let Some(dpi) = current.density()
                    && Some(dpi) != self.initial.density()
                {
                    ensure!(self.initial.diff(&current).density());
                    println!("{id} API density-changed {dpi}");
                }
                println!(
                    "{id} CONFIG {:?} {:?} {:?}",
                    current.orientation(),
                    current.screen_width_dp(),
                    current.screen_height_dp()
                );
                if self.initial.orientation() != current.orientation() {
                    ensure!(self.initial.diff(&current).orientation());
                    println!("{id} API orientation-changed");
                }
                "config"
            }
            MainEvent::ContentRectChanged { .. } | MainEvent::InsetsChanged { .. } => {
                let r = app.content_rect();
                ensure!(
                    r.left <= r.right && r.top <= r.bottom,
                    "invalid content rect {r:?}"
                );
                "content"
            }
            MainEvent::GainedFocus => "focus",
            MainEvent::LostFocus => "blur",
            MainEvent::Pause => "pause",
            MainEvent::SaveState { saver, .. } => {
                // Only the last value should reach OnCreateState and StateLoader.
                saver.store(b"superseded");
                saver.store(STATE);
                "save"
            }
            MainEvent::Stop => "stop",
            MainEvent::Destroy => "destroy",
            _ => return Ok(()),
        };
        println!("{id} LIFE {name}");
        Ok(())
    }

    pub fn after_poll(&mut self, app: &AndroidApp, id: &str) -> Result<()> {
        if std::mem::take(&mut self.terminating) {
            ensure!(
                app.native_window().is_none(),
                "window retained after termination callback"
            );
            println!("{id} LIFE released");
        }
        if let Some(rx) = &self.callback
            && let Ok(on_main) = rx.try_recv()
        {
            ensure!(on_main, "callback ran on the wrong looper or thread");
            self.callback = None;
            self.awake = true;
            println!("{id} API callback");
        }
        Ok(())
    }

    pub fn timeout(&self, focused: bool) -> Option<Duration> {
        (focused && !self.awake && self.callback.is_none()).then_some(Duration::from_millis(50))
    }

    pub fn on_timeout(&mut self, app: &AndroidApp, id: &str) {
        if self.callback.is_some() {
            return;
        }
        println!("{id} API timeout");
        let (tx, rx) = mpsc::channel();
        self.callback = Some(rx);
        let java_thread = self.java_thread;
        let looper = app.java_main_looper();
        let waker = app.create_waker();
        let wake = waker.clone();
        app.run_on_java_main_thread(Box::new(move || {
            let ok = thread::current().id() == java_thread
                && ForeignLooper::for_thread().is_some_and(|current| current.ptr() == looper.ptr());
            let _ = tx.send(ok);
            wake.wake();
        }));
    }
}
