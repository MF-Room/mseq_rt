//! The boot animation, which the kernel plays on the OLED before the store mounts. A Lissajous
//! figure, as an oscilloscope draws two signals in XY mode, turns into the nut of the MF Room logo,
//! the hexagon with its hole, and the app's name and version type out under it.
//!
//! Drawing only, on any [`DrawTarget`]: [`oled::play`](super::oled::play) paces the frames and
//! sends them.

use core::convert::Infallible;
use core::f32::consts::{FRAC_PI_3, FRAC_PI_6, TAU};

use embedded_graphics::{
    Drawable, Pixel,
    draw_target::DrawTarget,
    geometry::Point,
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::BinaryColor,
    primitives::{Line, Primitive, PrimitiveStyle},
    text::{Baseline, Text},
};
use micromath::F32Ext;

/// How long a frame shows, in µs: 25 frames a second.
pub const FRAME_US: u64 = 40_000;

/// The figure's frames, 600 ms.
const FIGURE_FRAMES: u32 = 15;
/// The frames in which the figure turns into the nut, 400 ms.
const MORPH_FRAMES: u32 = 10;
/// The frames in which the nut fills in, and its caption types out, 200 ms.
const FILL_FRAMES: u32 = 5;
/// The frames in which the figure grows from a dot to its full size, as a scope's trace when a
/// signal comes in.
const GROW_FRAMES: u32 = 3;

/// The points a curve is drawn through, with a line from each to the next.
const POINTS: u32 = 192;
/// The frequency ratios, x to y, of the figures that the seed picks from.
const RATIOS: [(f32, f32); 3] = [(3.0, 2.0), (4.0, 3.0), (5.0, 4.0)];
/// How far the phase between the two signals moves in a frame, in radians: the figure turns.
const DRIFT: f32 = 0.12;

/// The screen's width.
const WIDTH: i32 = 128;
const COS_30: f32 = 0.866_025_4;
/// The nut's centre: between the screen's two middle columns, and between rows 24 and 25, so
/// that it takes rows 3 to 46.
const CENTER: (f32, f32) = (WIDTH as f32 / 2.0, 25.0);
/// The nut's apothem, from its centre to the middle of an edge: half its height. Its edges are at
/// the top and the bottom.
const APOTHEM: f32 = 22.0;
/// The nut's circumradius, from its centre to a corner: half its width.
const CIRCUMRADIUS: f32 = APOTHEM / COS_30;
/// The hole's radius: 0.543 of the circumradius, as in the logo's source (MF-Room/logo).
const HOLE_RADIUS: f32 = 0.543 * CIRCUMRADIUS;
/// The traces' apothem and hole radius, through the centres of the nut's outermost pixels and of
/// the hole's: on the pixels that the filled nut then takes.
const TRACE_APOTHEM: f32 = APOTHEM - 0.5;
const TRACE_HOLE_RADIUS: f32 = HOLE_RADIUS + 0.5;
/// The box around the nut, in pixels: from left to right, then from top to bottom, ends excluded.
const BOX: (i32, i32, i32, i32) = (
    (CENTER.0 - CIRCUMRADIUS) as i32,
    (CENTER.0 + CIRCUMRADIUS) as i32 + 1,
    (CENTER.1 - APOTHEM) as i32,
    (CENTER.1 + APOTHEM) as i32 + 1,
);

/// The top of the caption, under the nut.
const CAPTION_TOP: i32 = 52;
/// The characters of the caption that fit on a line.
const CAPTION_CHARS: usize = (WIDTH as u32 / FONT_6X10.character_size.width) as usize;

/// The animation, one frame after another.
pub struct Splash<'a> {
    /// The text under the nut, cut to a line.
    caption: &'a str,
    /// The figure's frequency ratio, x to y.
    ratio: (f32, f32),
    /// The phase between its signals, on the first frame.
    phase: f32,
    /// The next frame.
    frame: u32,
}

impl<'a> Splash<'a> {
    /// The animation, with `caption` under the nut. `seed` picks the figure and its phase.
    pub fn new(seed: u64, caption: &'a str) -> Self {
        let ratio = RATIOS[(seed % RATIOS.len() as u64) as usize];
        let phase = (seed >> 32) as f32 / 4_294_967_296.0 * TAU;
        Self {
            caption: prefix(caption, CAPTION_CHARS),
            ratio,
            phase,
            frame: 0,
        }
    }

    /// Draws the next frame on `target`, on a blank screen: `false`, drawing nothing, once all
    /// were drawn. The last one, the nut and the caption, is the one to leave up.
    pub fn draw_next(
        &mut self,
        target: &mut impl DrawTarget<Color = BinaryColor, Error = Infallible>,
    ) -> bool {
        let frame = self.frame;
        if frame >= FIGURE_FRAMES + MORPH_FRAMES + FILL_FRAMES {
            return false;
        }
        self.frame += 1;
        let Ok(()) = target.clear(BinaryColor::Off);
        if let Some(fill_frame) = frame.checked_sub(FIGURE_FRAMES + MORPH_FRAMES) {
            let done = progress(fill_frame + 1, FILL_FRAMES);
            draw_nut(target, ease_out(done));
            let chars = (self.caption.chars().count() as f32 * done).ceil() as usize;
            draw_caption(target, self.caption, chars);
        } else {
            let size = ease_out(progress(frame, GROW_FRAMES));
            let morph = frame.checked_sub(FIGURE_FRAMES).map_or(0.0, |morph_frame| {
                ease_in_out(progress(morph_frame + 1, MORPH_FRAMES))
            });
            let (a, b) = self.ratio;
            let phase = self.phase + DRIFT * frame as f32;
            trace(target, |t| {
                let figure = (
                    size * TRACE_APOTHEM / COS_30 * (a * t + phase).sin(),
                    size * TRACE_APOTHEM * (b * t).sin(),
                );
                lerp(figure, hexagon(t), morph)
            });
            if morph > 0.0 {
                // The 1:1 figure, a circle.
                let radius = morph * TRACE_HOLE_RADIUS;
                trace(target, |t| (radius * t.cos(), radius * t.sin()));
            }
        }
        true
    }
}

/// Draws the closed curve that `point` gives for `t` from 0 to 2π, as offsets from the nut's
/// centre.
fn trace(
    target: &mut impl DrawTarget<Color = BinaryColor, Error = Infallible>,
    point: impl Fn(f32) -> (f32, f32),
) {
    let style = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let mut from = pixel(point(0.0));
    for k in 1..=POINTS {
        let to = pixel(point(TAU * k as f32 / POINTS as f32));
        let Ok(()) = Line::new(from, to).into_styled(style).draw(target);
        from = to;
    }
}

/// The point of the nut's traced outline in the direction `angle`.
fn hexagon(angle: f32) -> (f32, f32) {
    // The angle from the nearest edge's normal: the edges' normals are at 30°, 90°, …
    let off_normal = angle % FRAC_PI_3 - FRAC_PI_6;
    let distance = TRACE_APOTHEM / off_normal.cos();
    (distance * angle.cos(), distance * angle.sin())
}

/// Draws the nut: its outline, and inside, what is `fill` of the way from the outline to the
/// hole. At 1, the whole nut, to the pixel.
fn draw_nut(target: &mut impl DrawTarget<Color = BinaryColor, Error = Infallible>, fill: f32) {
    // The front, in `hex_norm`: from 1 on the outline down to where the hole comes closest to it,
    // towards the corners.
    let front = 1.0 - fill * (1.0 - HOLE_RADIUS / CIRCUMRADIUS);
    let (left, right, top, bottom) = BOX;
    let pixels = (top..bottom)
        .flat_map(|y| (left..right).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (dx, dy) = (x as f32 + 0.5 - CENTER.0, y as f32 + 0.5 - CENTER.1);
            let edge = || {
                [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)]
                    .iter()
                    .any(|&(nx, ny)| !in_nut(dx + nx, dy + ny))
            };
            in_nut(dx, dy) && (hex_norm(dx, dy) >= front || edge())
        })
        .map(|(x, y)| Pixel(Point::new(x, y), BinaryColor::On));
    let Ok(()) = target.draw_iter(pixels);
}

/// Whether the pixel at this offset from the centre is part of the nut.
fn in_nut(dx: f32, dy: f32) -> bool {
    hex_norm(dx, dy) <= 1.0 && dx * dx + dy * dy > HOLE_RADIUS * HOLE_RADIUS
}

/// Where an offset from the centre lies within the hexagon: 0 at the centre, 1 on its outline,
/// along any ray.
fn hex_norm(dx: f32, dy: f32) -> f32 {
    let (dx, dy) = (dx.abs(), dy.abs());
    dy.max(dx * COS_30 + dy * 0.5) / APOTHEM
}

/// Draws the first `chars` characters of the caption, where the whole would be centred.
fn draw_caption(
    target: &mut impl DrawTarget<Color = BinaryColor, Error = Infallible>,
    caption: &str,
    chars: usize,
) {
    let width = caption.chars().count() as i32 * FONT_6X10.character_size.width as i32;
    let origin = Point::new((WIDTH - width) / 2, CAPTION_TOP);
    let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    let Ok(_) =
        Text::with_baseline(prefix(caption, chars), origin, style, Baseline::Top).draw(target);
}

/// The first `chars` characters of `text`.
fn prefix(text: &str, chars: usize) -> &str {
    text.char_indices()
        .nth(chars)
        .map_or(text, |(end, _)| &text[..end])
}

/// The pixel at an offset from the nut's centre.
fn pixel((x, y): (f32, f32)) -> Point {
    Point::new((CENTER.0 + x).floor() as i32, (CENTER.1 + y).floor() as i32)
}

/// How far `frame` is through `frames`, from 0 to 1.
fn progress(frame: u32, frames: u32) -> f32 {
    frame.min(frames) as f32 / frames as f32
}

/// Fast, then slowing down to a stop: a cubic.
fn ease_out(x: f32) -> f32 {
    let rest = 1.0 - x;
    1.0 - rest * rest * rest
}

/// Slow, fast, then slow to a stop: a cubic.
fn ease_in_out(x: f32) -> f32 {
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        let rest = 2.0 - 2.0 * x;
        1.0 - rest * rest * rest / 2.0
    }
}

fn lerp(from: (f32, f32), to: (f32, f32), x: f32) -> (f32, f32) {
    (from.0 + (to.0 - from.0) * x, from.1 + (to.1 - from.1) * x)
}
