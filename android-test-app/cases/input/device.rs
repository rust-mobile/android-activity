//! Validate the input iterator and samples for every scenario, including
//! manual launches. The host checks the resulting markers in gesture order.
use crate::{
    cases,
    ui::{Monitor, Targets},
};
use android_activity::{
    AndroidApp, InputStatus,
    error::AppError,
    input::{Axis, InputEvent, KeyAction, KeyMapChar, Keycode, MotionAction, MotionEvent},
};
use anyhow::{Result, ensure};
use embedded_graphics::geometry::Point;

pub(crate) struct Input<'a> {
    pub(crate) id: &'a str,
    pub(crate) scenario: &'a str,
    pub(crate) monitor: &'a mut Monitor,
    pub(crate) targets: Option<Targets>,
    pub(crate) commands: &'a mut Vec<cases::Command>,
}

impl Input<'_> {
    fn motion(&mut self, app: &AndroidApp, event: &MotionEvent) -> Result<()> {
        use MotionAction::*;
        let action = event.action();
        let count = event.pointer_count();
        let index = event.pointer_index();
        ensure!(
            index < count,
            "{action:?} index={index} count={count} before pointer_at_index"
        );
        ensure!(count == event.pointers().len());
        ensure!(event.down_time() <= event.event_time());
        if action == Down {
            ensure!(
                event.event_time() - event.down_time() < 1_000_000_000,
                "inconsistent DOWN timestamps {} and {}",
                event.event_time(),
                event.down_time()
            );
        }
        ensure!(event.x_precision().is_finite() && event.y_precision().is_finite());
        if !event.source().is_pointer_class() {
            return Ok(());
        }
        let pointer = event.pointer_at_index(index);
        let id = pointer.pointer_id();
        let point = Point::new(pointer.x().round() as i32, pointer.y().round() as i32);
        let target = self.targets.map_or("-", |t| t.hit(point));
        // Current and historical samples should expose the same axis mapping.
        macro_rules! check_sample {
            ($p:ident) => {
                for (axis, value) in [
                    (Axis::X, $p.x()),
                    (Axis::Y, $p.y()),
                    (Axis::Pressure, $p.pressure()),
                    (Axis::Orientation, $p.orientation()),
                    (Axis::Size, $p.size()),
                    (Axis::ToolMajor, $p.tool_major()),
                    (Axis::ToolMinor, $p.tool_minor()),
                    (Axis::TouchMajor, $p.touch_major()),
                    (Axis::TouchMinor, $p.touch_minor()),
                ] {
                    ensure!(
                        value.is_finite() && value == $p.axis_value(axis),
                        "{axis:?}={value}"
                    );
                }
            };
        }
        let mut contacts = Vec::with_capacity(count);
        for (i, p) in event.pointers().enumerate() {
            ensure!(
                p.pointer_index() == i && p.pointer_id() == event.pointer_at_index(i).pointer_id()
            );
            check_sample!(p);
            ensure!(p.raw_x().is_finite() && p.raw_y().is_finite());
            let mut previous = event.down_time();
            for (j, sample) in p.history().enumerate() {
                ensure!(sample.pointer_index() == i && sample.history_index() == j);
                ensure!((previous..=event.event_time()).contains(&sample.event_time()));
                previous = sample.event_time();
                check_sample!(sample);
            }
            ensure!(
                !contacts.iter().any(|(id, _)| *id == p.pointer_id()),
                "Duplicate pointer ID"
            );
            contacts.push((p.pointer_id(), Point::new(p.x() as i32, p.y() as i32)));
        }
        let monitor = &mut *self.monitor;
        if matches!(action, Down | PointerDown | Move | PointerUp | Up) {
            // The lifting pointer is still present in the Up event. Compare by
            // ID, since the remaining pointers can change index between events.
            let old = &monitor.contacts;
            let added = matches!(action, Down | PointerDown);
            ensure!(
                count == old.len() + usize::from(added),
                "{action:?} index={index} count={count} after {} active contacts",
                old.len()
            );
            for (i, (current, _)) in contacts.iter().enumerate() {
                let is_new = !old.iter().any(|(prev, _)| prev == current);
                ensure!(
                    is_new == (added && i == index),
                    "Unexpected pointer {current} on {action:?}"
                );
            }
            monitor.peak = monitor.peak.max(count);
            if matches!(action, PointerUp | Up) {
                contacts.remove(index);
            }
            monitor.contacts = contacts;
        } else if action == Cancel {
            monitor.contacts.clear();
        }
        monitor.last = Some(point);
        monitor.motion = format!("{action:?}  #{id}  ({}, {})", point.x, point.y);
        println!(
            "{} MOTION {action:?} {target} {count} {:?} source={:?} index={index} id={id} x={} y={} pressure={} history={} buttons={} edges={} flags={}",
            self.id,
            pointer.tool_type(),
            event.source(),
            point.x,
            point.y,
            pointer.pressure(),
            pointer.history().len(),
            event.button_state().0,
            event.edge_flags().0,
            event.flags().0
        );
        if action == Up && self.scenario == cases::window::FLAGS_IN_POLL {
            cases::window::on_tap(app, self.id, target)?;
        }
        Ok(())
    }

    fn input(&mut self, app: &AndroidApp, event: &InputEvent) -> Result<InputStatus> {
        match event {
            InputEvent::MotionEvent(event) => self.motion(app, event)?,
            InputEvent::KeyEvent(key) => {
                let (code, action) = (key.key_code(), key.action());
                if code == Keycode::Back {
                    return Ok(InputStatus::Unhandled);
                }
                ensure!(key.down_time() <= key.event_time());
                if action == KeyAction::Up
                    && let Some(command) = cases::command(self.scenario, code)
                {
                    self.commands.push(command);
                }
                let meta = key.meta_state();
                let mapped = app
                    .device_key_character_map(key.device_id())?
                    .get(code, meta)?;
                if let (KeyAction::Down, KeyMapChar::Unicode(ch)) = (action, mapped)
                    && !ch.is_control()
                {
                    let typed = &mut self.monitor.typed;
                    if typed.chars().count() >= 22 {
                        typed.remove(0);
                    }
                    typed.push(ch);
                }
                self.monitor.key = match mapped {
                    KeyMapChar::None => format!("{code:?} {action:?}"),
                    _ => format!("{code:?} {action:?}  {mapped:?}"),
                };
                println!(
                    "{} KEY {action:?} {code:?} {mapped:?} shift={} repeat={} source={:?} device={} scan={}",
                    self.id,
                    meta.shift_on(),
                    key.repeat_count(),
                    key.source(),
                    key.device_id(),
                    key.scan_code()
                );
            }
            InputEvent::TextEvent(state) => {
                println!("{} TEXT {}", self.id, state.text);
            }
            InputEvent::TextAction(action) => println!("{} ACTION {action:?}", self.id),
            _ => return Ok(InputStatus::Unhandled),
        }
        Ok(InputStatus::Handled)
    }

    pub(crate) fn drain(&mut self, app: &AndroidApp) -> Result<()> {
        let mut iter = app.input_events_iter()?;
        ensure!(
            matches!(app.input_events_iter(), Err(AppError::InputUnavailable)),
            "Second input iterator should be unavailable"
        );
        while iter.next(|event| match self.input(app, event) {
            Ok(status) => status,
            Err(error) => {
                println!("{} FAIL {error:#}", self.id);
                InputStatus::Unhandled
            }
        }) {}
        Ok(())
    }
}
