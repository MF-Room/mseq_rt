//! The screen's frame, which the app draws on: 128 × 64 pixels, 1 bit each.

use core::convert::Infallible;

use embedded_graphics_core::{
    Pixel,
    draw_target::DrawTarget,
    geometry::{OriginDimensions, Size},
    pixelcolor::BinaryColor,
};

const WIDTH: usize = 128;
const HEIGHT: usize = 64;

/// The frame, in the layout of the SSD1309 controller of the PCB's OLED: 8 pages of 8 rows, each
/// a byte per column, whose bit `n` is the page's row `n`. Sending it to the screen is then a plain
/// copy.
pub struct Canvas {
    pages: [u8; WIDTH * HEIGHT / 8],
}

impl Canvas {
    pub const fn new() -> Self {
        Self {
            pages: [0; WIDTH * HEIGHT / 8],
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
