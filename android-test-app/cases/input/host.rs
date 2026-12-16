//! Drive real single- and multi-pointer gestures and check the ordered
//! events delivered to the input iterator. Coordinates come from the frame.
use crate::runner::{self, Device, Run};
use android_emulator::{
    EmulatorClient,
    proto::{Touch, TouchEvent},
};
use anyhow::{Context, Result};
use tokio::time::{Duration, sleep};

#[tokio::test]
#[ignore = "Android tap, drag and keyboard input, plus two and nine fingers on the emulator"]
async fn test_on_android() -> Result<()> {
    runner::run("input", exercise).await
}

async fn exercise(device: Device<'_>) -> Result<()> {
    let mut run = device.launch().await?;
    let layout = run.layout().await?;
    let [ax, ay, bx, by] = layout.map(|n| n.to_string());
    run.tap(layout[0], layout[1]).await?;
    run.expect(&["MOTION Down A 1", "MOTION Up A 1"]).await?;
    run.adb(&["shell", "input", "swipe", &ax, &ay, &bx, &by, "400"])
        .await?;
    run.expect(&["MOTION Down A 1", "MOTION Move", "MOTION Up B 1"])
        .await?;
    run.adb(&["shell", "input", "text", "aB"]).await?;
    run.expect(&[
        "KEY Down A Unicode('a') shift=false repeat=0",
        "KEY Up A Unicode('a') shift=false repeat=0",
        "KEY Down ShiftLeft",
        "KEY Down B Unicode('B') shift=true repeat=0",
        "KEY Up B Unicode('B') shift=true repeat=0",
        "KEY Up ShiftLeft",
    ])
    .await?;
    if let Some(client) = device.emulator {
        let [a, y, b, _] = layout;
        touch(client, 1, a, y, 100).await?;
        touch(client, 2, b, y, 100).await?;
        touch(client, 1, a, y, 0).await?;
        touch(client, 2, b, y, 0).await?;
        run.expect(&[
            "MOTION Down A 1 Finger",
            "MOTION PointerDown B 2 Finger",
            "MOTION PointerUp A 2 Finger",
            "MOTION Up B 1 Finger",
        ])
        .await?;
        nine_fingers(&mut run, client, layout, true)
            .await
            .context("release the ninth pointer first")?;
        nine_fingers(&mut run, client, layout, false)
            .await
            .context("release the first pointer first")?;
    }
    Ok(())
}

async fn touch(
    client: &mut EmulatorClient,
    identifier: i32,
    x: i32,
    y: i32,
    pressure: i32,
) -> Result<()> {
    client
        .protocol_mut()
        .send_touch(TouchEvent {
            touches: vec![Touch {
                identifier,
                x,
                y,
                pressure,
                ..Default::default()
            }],
            display: 0,
        })
        .await?;
    sleep(Duration::from_millis(60)).await;
    Ok(())
}

/// Regression for https://github.com/rust-mobile/android-activity/issues/253.
///
/// GameActivity used to truncate the array at eight pointers but retain
/// action index 8. The device checks the index before dereferencing it.
/// The filter in https://github.com/rust-mobile/android-activity/pull/258
/// drops out-of-bounds events, losing both transitions when
/// the ninth finger lifts first. If the first finger lifts first, the
/// ninth ID enters the array with no matching press. Exercise both orders
/// and require every transition. A and B mark the first and ninth fingers.
///
/// The C queue, C++ producer and Rust bindings must agree on the layout
/// of GameActivityMotionEvent. If the pointer capacity in
/// android-activity/src/game_activity/config.h changes, regenerate all
/// four ABIs with ./generate-bindings.sh in the library directory.
async fn nine_fingers(
    run: &mut Run<'_>,
    client: &mut EmulatorClient,
    [ax, y, bx, _]: [i32; 4],
    reverse: bool,
) -> Result<()> {
    let step = (bx - ax) / 2;
    let mid = ax + step;
    let contacts = [
        (ax, y, "A"),
        (ax, y - step, "-"),
        (mid, y - step, "-"),
        (bx, y - step, "-"),
        (mid, y, "-"),
        (ax, y + step, "-"),
        (mid, y + step, "-"),
        (bx, y + step, "-"),
        (bx, y, "B"),
    ];
    let mut expected = Vec::new();
    for (i, &(x, y, pad)) in contacts.iter().enumerate() {
        touch(client, i as i32 + 1, x, y, 100).await?;
        let action = if i == 0 { "Down" } else { "PointerDown" };
        expected.push(format!("MOTION {action} {pad} {} Finger", i + 1));
    }
    for remaining in (1..=9).rev() {
        let i = if reverse {
            remaining - 1
        } else {
            9 - remaining
        };
        let (x, y, pad) = contacts[i];
        touch(client, i as i32 + 1, x, y, 0).await?;
        let action = if remaining == 1 { "Up" } else { "PointerUp" };
        expected.push(format!("MOTION {action} {pad} {remaining} Finger"));
    }
    run.expect(&expected).await
}
