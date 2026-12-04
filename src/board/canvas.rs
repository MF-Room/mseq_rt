//! The screen's frame, on which the kernel draws the app's screen text: 128 × 64 pixels, 1 bit
//! each.

use core::convert::Infallible;

use embedded_graphics::{
    Drawable, Pixel,
    draw_target::DrawTarget,
    geometry::{OriginDimensions, Point, Size},
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::BinaryColor,
    text::{Baseline, Text},
};

use crate::text_lines;

const WIDTH: usize = 128;
const HEIGHT: usize = 64;

/// The frame, in the layout of the SSD1309 controller of the PCB's OLED: 8 pages of 8 rows, each
/// a byte per column, whose bit `n` is the page's row `n`. Sending it to the screen is then a plain
/// copy.
pub struct Canvas {
    pages: [u8; WIDTH * HEIGHT / 8],
}

/// The height of a line of text: the font's.
const LINE_HEIGHT: i32 = 10;

impl Canvas {
    pub const fn new() -> Self {
        Self {
            pages: [0; WIDTH * HEIGHT / 8],
        }
    }

    /// Draws the app's screen text, alone: the lines that the screen shows (see
    /// [`crate::text_lines`]), one under the other, in the 6 × 10 font. Its characters are
    /// ASCII's: others show as `?`.
    pub fn draw_text(&mut self, text: &str) {
        let Ok(()) = self.clear(BinaryColor::Off);
        let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
        for (row, line) in (0..).zip(text_lines(text)) {
            let origin = Point::new(0, LINE_HEIGHT * row);
            let Ok(_) = Text::with_baseline(line, origin, style, Baseline::Top).draw(self);
        }
    }
}

impl OriginDimensions for Canvas {
    fn size(&self) -> Size {
        Size::new(WIDTH as u32, HEIGHT as u32)
    }
}

impl DrawTarget for Canvas {
    type Color = BinaryColor;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Infallible>
    where
        I: IntoIterator<Item = Pixel<BinaryColor>>,
    {
        for Pixel(point, color) in pixels {
            let (Ok(x), Ok(y)) = (usize::try_from(point.x), usize::try_from(point.y)) else {
                continue;
            };
            if x >= WIDTH || y >= HEIGHT {
                continue;
            }
            let byte = &mut self.pages[y / 8 * WIDTH + x];
            let bit = 1 << (y % 8);
            match color {
                BinaryColor::On => *byte |= bit,
                BinaryColor::Off => *byte &= !bit,
            }
        }
        Ok(())
    }

    fn clear(&mut self, color: BinaryColor) -> Result<(), Infallible> {
        self.pages.fill(match color {
            BinaryColor::On => 0xFF,
            BinaryColor::Off => 0x00,
        });
        Ok(())
    }
}
