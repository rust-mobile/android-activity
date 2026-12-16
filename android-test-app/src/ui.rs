//! A scaled embedded-graphics target over the locked RGBA window buffer.
use std::{convert::Infallible, mem::MaybeUninit};

use embedded_graphics::{
    mono_font::{
        MonoTextStyle,
        ascii::{FONT_8X13, FONT_10X20},
    },
    pixelcolor::Rgb888,
    prelude::*,
    primitives::{Circle, Line, PrimitiveStyle, Rectangle, RoundedRectangle},
    text::{Alignment, Text},
};

type Rgba = [MaybeUninit<u8>; 4];

fn rgba(color: Rgb888) -> Rgba {
    [color.r(), color.g(), color.b(), 255].map(MaybeUninit::new)
}

pub struct Frame<'a> {
    pixels: &'a mut [Rgba],
    stride: usize,
    size: Size,
    scale: usize,
}

impl<'a> Frame<'a> {
    pub fn new(
        bytes: &'a mut [MaybeUninit<u8>],
        width: usize,
        height: usize,
        stride: usize,
    ) -> Self {
        let scale = (width / 300).min(height / 300).max(1);
        Self {
            pixels: bytes.as_chunks_mut::<4>().0,
            stride,
            size: Size::new((width / scale) as u32, (height / scale) as u32),
            scale,
        }
    }
}

impl OriginDimensions for Frame<'_> {
    fn size(&self) -> Size {
        self.size
    }
}

impl DrawTarget for Frame<'_> {
    type Color = Rgb888;
    type Error = Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb888>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Infallible> {
        let bounds = self.bounding_box();
        for Pixel(point, color) in pixels {
            if !bounds.contains(point) {
                continue;
            }
            let start = (point.y as usize * self.stride + point.x as usize) * self.scale;
            let pixel = rgba(color);
            for y in 0..self.scale {
                let i = start + y * self.stride;
                self.pixels[i..i + self.scale].fill(pixel);
            }
        }
        Ok(())
    }

    fn clear(&mut self, color: Rgb888) -> Result<(), Infallible> {
        // Clear even the fractional logical pixels at the right and bottom.
        self.pixels.fill(rgba(color));
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Targets {
    pub a: Point,
    pub b: Point,
    radius: i32,
}

impl Targets {
    pub fn hit(self, point: Point) -> &'static str {
        for (label, center) in [("A", self.a), ("B", self.b)] {
            let Point { x, y } = point - center;
            if x * x + y * y <= self.radius * self.radius {
                return label;
            }
        }
        "-"
    }
}

#[derive(Default)]
pub struct Monitor {
    pub sdk: String,
    pub motion: String,
    pub key: String,
    pub typed: String,
    pub contacts: Vec<(i32, Point)>,
    pub last: Option<Point>,
    pub peak: usize,
}

const BACKGROUND: Rgb888 = Rgb888::new(14, 24, 37);
const PANEL: Rgb888 = Rgb888::new(28, 45, 64);
const INK: Rgb888 = Rgb888::new(238, 246, 252);
const MUTED: Rgb888 = Rgb888::new(162, 188, 212);
const MINT: Rgb888 = Rgb888::new(87, 229, 190);
const GOLD: Rgb888 = Rgb888::new(255, 194, 92);

impl Monitor {
    /// Return the same centers used to draw the pads, in physical input pixels.
    pub fn draw(&self, frame: &mut Frame<'_>) -> Targets {
        frame.clear(BACKGROUND).unwrap();
        let scale = frame.scale as i32;
        let center = frame.bounding_box().center();
        let width = (frame.size.width as i32 - 36).clamp(1, 420);
        let left = center.x - width / 2;
        let gap = ((frame.size.height as i32 - 280) / 8).clamp(0, 28);
        let top = center.y - 133 - 3 * gap;
        let y = top + 125 + 3 * gap;
        let keyboard = y + 88 + 2 * gap;
        let a = Point::new(center.x - width / 4, y);
        let b = Point::new(center.x + width / 4, y);
        let radius = 29 + gap / 3;
        let targets = Targets {
            a: a * scale,
            b: b * scale,
            radius: radius * scale,
        };

        let label = |frame: &mut Frame, text: &str, y, color| {
            Text::new(
                text,
                Point::new(left, y),
                MonoTextStyle::new(&FONT_8X13, color),
            )
            .draw(frame)
            .unwrap();
        };
        let title = MonoTextStyle::new(&FONT_10X20, INK);
        let heading = if cfg!(feature = "game-activity") {
            "GameActivity input"
        } else {
            "NativeActivity input"
        };
        Text::new(heading, Point::new(left, top + 14), title)
            .draw(frame)
            .unwrap();
        label(frame, &self.sdk, top + 34, MUTED);
        label(frame, "TOUCH   Tap A or drag A to B", top + 62 + gap, MINT);

        for (mid, h) in [(y, 86 + 2 * gap), (keyboard + 30, 34)] {
            RoundedRectangle::with_equal_corners(
                Rectangle::new(
                    Point::new(left, mid - h / 2),
                    Size::new(width as u32, h as u32),
                ),
                Size::new(10, 10),
            )
            .into_styled(PrimitiveStyle::with_fill(PANEL))
            .draw(frame)
            .unwrap();
        }
        Line::new(a, b)
            .into_styled(PrimitiveStyle::with_stroke(MUTED, 1))
            .draw(frame)
            .unwrap();
        for (name, point) in [("A", a), ("B", b)] {
            let selected = self.last.is_some_and(|p| targets.hit(p) == name);
            let color = if selected { GOLD } else { MINT };
            Circle::with_center(point, (2 * radius + 1) as u32)
                .into_styled(PrimitiveStyle::with_fill(color))
                .draw(frame)
                .unwrap();
            Text::with_alignment(
                name,
                point + Point::new(0, 6),
                MonoTextStyle::new(&FONT_10X20, BACKGROUND),
                Alignment::Center,
            )
            .draw(frame)
            .unwrap();
        }
        label(frame, &self.motion, y + 60 + gap, INK);
        label(
            frame,
            &format!("Active {}   Peak {}", self.contacts.len(), self.peak),
            y + 76 + gap,
            MUTED,
        );
        label(frame, "KEYBOARD", keyboard + 6, MINT);
        Text::new(&self.typed, Point::new(left + 10, keyboard + 36), title)
            .draw(frame)
            .unwrap();
        label(frame, &self.key, keyboard + 64, MUTED);
        for (_, point) in &self.contacts {
            Circle::with_center(*point / scale, 21)
                .into_styled(PrimitiveStyle::with_stroke(Rgb888::WHITE, 3))
                .draw(frame)
                .unwrap();
        }
        targets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_and_scaling_respect_stride() {
        let mut data = vec![MaybeUninit::new(0); 4 * 603 * 600];
        let mut frame = Frame::new(&mut data, 601, 600, 603);
        frame
            .draw_iter([
                Pixel(Point::new(-1, 0), MINT),
                Pixel(Point::new(300, 0), MINT),
                Pixel(Point::new(299, 299), MINT),
            ])
            .unwrap();
        // SAFETY: The array starts initialized and drawing only writes initialized bytes.
        let data: Vec<_> = data
            .into_iter()
            .map(|byte| unsafe { byte.assume_init() })
            .collect();
        assert_eq!(data.iter().filter(|&&b| b == 255).count(), 4);
        for y in [598, 599] {
            let start = (603 * y + 598) * 4;
            assert_eq!(&data[start..start + 4], &[87, 229, 190, 255]);
        }
    }

    #[test]
    fn markers_and_hit_testing_use_screen_pixels() {
        for (w, h) in [(320, 640), (720, 1280), (1280, 720)] {
            let mut data = vec![MaybeUninit::uninit(); w * h * 4];
            let mut frame = Frame::new(&mut data, w, h, w);
            let targets = Monitor::default().draw(&mut frame);
            assert_eq!(targets.hit(targets.a), "A");
            assert_eq!(targets.hit(targets.b), "B");
            assert_eq!(targets.hit((targets.a + targets.b) / 2), "-");
            assert!(targets.a.x > 0 && targets.b.x < w as i32 && targets.a.y < h as i32);
        }
    }
}
