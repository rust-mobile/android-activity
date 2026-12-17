use android_activity::{
    AndroidApp, InsetType, MainEvent, PollEvent,
    input::Axis,
    ndk::{hardware_buffer_format::HardwareBufferFormat, native_window::NativeWindow},
};
use anyhow::{Context, Result, ensure};

use crate::{
    cases::{self, input::device::Input, lifecycle::device::Suite},
    checks,
    ui::{Frame, Monitor, Targets},
};

const FORMAT: HardwareBufferFormat = HardwareBufferFormat::R8G8B8A8_UNORM;

fn render(window: &NativeWindow, monitor: &Monitor) -> Result<Targets> {
    let mut buffer = window.lock(None)?;
    ensure!(
        buffer.format() == FORMAT,
        "Unexpected pixel format {:?}",
        buffer.format()
    );
    let (w, h, stride) = (buffer.width(), buffer.height(), buffer.stride());
    let bytes = buffer.bytes().context("Missing RGBA pixels")?;
    // The lock guard posts the frame on drop, before we report its layout.
    Ok(monitor.draw(&mut Frame::new(bytes, w, h, stride)))
}

struct Activity {
    id: String,
    scenario: String,
    monitor: Monitor,
    targets: Option<Targets>,
    focused: bool,
    commands: Vec<cases::Command>,
}

impl Activity {
    fn event(&mut self, app: &AndroidApp, event: MainEvent) -> Result<()> {
        match event {
            MainEvent::InputAvailable => Input {
                id: &self.id,
                scenario: &self.scenario,
                monitor: &mut self.monitor,
                targets: self.targets,
                commands: &mut self.commands,
            }
            .drain(app)?,
            MainEvent::InitWindow { .. } => {
                let window = app.native_window().context("Missing native window")?;
                window.set_buffers_geometry(0, 0, Some(FORMAT))?;
            }
            MainEvent::WindowResized { .. } | MainEvent::RedrawNeeded { .. } => {}
            MainEvent::InsetsChanged { .. } if self.scenario == cases::window::ID => {
                if let Some(ime) = app.window_insets(InsetType::Ime) {
                    println!("{} IME_BOTTOM {}", self.id, ime.bottom);
                }
                return Ok(());
            }
            MainEvent::GainedFocus => self.focused = true,
            MainEvent::LostFocus | MainEvent::TerminateWindow { .. } => {
                self.targets = None;
                self.monitor.contacts.clear();
                if matches!(event, MainEvent::LostFocus) {
                    self.focused = false;
                }
                return Ok(());
            }
            _ => return Ok(()),
        }
        if let Some(window) = app.native_window() {
            let targets = render(&window, &self.monitor)?;
            if self.focused && self.targets != Some(targets) {
                self.targets = Some(targets);
                println!(
                    "{} READY {} {} {} {}",
                    self.id, targets.a.x, targets.a.y, targets.b.x, targets.b.y
                );
            }
        }
        Ok(())
    }
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let (id, scenario) = checks::launch(&app).expect("read launch extras");
    let (mut suite, count) = match Suite::start(&app, &id) {
        Ok(suite) => suite,
        Err(error) => {
            println!("{id} FAIL {error:#}");
            return;
        }
    };
    let sdk = format!(
        "API {}  /  {count} SDK checks passed",
        AndroidApp::sdk_version()
    );
    for axis in [
        Axis::Pressure,
        Axis::Orientation,
        Axis::Size,
        Axis::ToolMajor,
        Axis::ToolMinor,
        Axis::TouchMajor,
        Axis::TouchMinor,
    ] {
        app.enable_motion_axis(axis);
    }
    let mut activity = Activity {
        id,
        scenario,
        monitor: Monitor {
            sdk,
            motion: "Waiting for touch".into(),
            key: "Press a hardware key".into(),
            ..Default::default()
        },
        targets: None,
        focused: false,
        commands: Vec::new(),
    };
    let mut running = true;
    while running {
        app.poll_events(suite.timeout(activity.focused), |event| match event {
            PollEvent::Main(event) => {
                if let Err(error) = suite.lifecycle(&app, &activity.id, &event) {
                    println!("{} FAIL {error:#}", activity.id);
                }
                if matches!(event, MainEvent::Destroy) {
                    running = false;
                } else if let Err(error) = activity.event(&app, event) {
                    println!("{} FAIL {error:#}", activity.id);
                }
            }
            PollEvent::Timeout => suite.on_timeout(&app, &activity.id),
            PollEvent::Wake => println!("{} WAKE", activity.id),
            _ => {}
        });
        // Commands may need a write lock that is unavailable inside poll_events.
        for command in activity.commands.drain(..) {
            let name = command.name;
            match (command.run)(&app) {
                Ok(()) => println!("{} COMMAND {name}", activity.id),
                Err(error) => println!("{} FAIL command {name}: {error:#}", activity.id),
            }
        }
        if let Err(error) = suite.after_poll(&app, &activity.id) {
            println!("{} FAIL {error:#}", activity.id);
        }
    }
    println!("{} LIFE android_main exit", activity.id);
}
