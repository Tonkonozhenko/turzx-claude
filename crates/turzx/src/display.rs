use crate::{Canvas, DeviceError, Rect};

/// A screen that shows rectangles of a frame.
///
/// Errors leave the display disconnected ([`Display::connected`] turns false); call
/// [`Display::open`] again to reconnect, then redraw the full frame.
pub trait Display {
    /// Logical size (after orientation). Meaningful once opened.
    fn size(&self) -> (u32, u32);
    fn connected(&self) -> bool;
    fn open(&mut self) -> Result<(), DeviceError>;
    fn close(&mut self);
    /// Backlight in percent, 0..=100.
    fn set_brightness(&mut self, level: u8) -> Result<(), DeviceError>;
    /// Upload `rect` of `frame` to the same position on the screen.
    fn show(&mut self, frame: &Canvas, rect: Rect) -> Result<(), DeviceError>;
    /// Upload several rectangles of `frame`; returns once all of them reached the screen.
    ///
    /// Drivers may batch the writes and wait for the link only once at the end.
    fn show_many(&mut self, frame: &Canvas, rects: &[Rect]) -> Result<(), DeviceError> {
        rects.iter().try_for_each(|r| self.show(frame, *r))
    }
    fn screen_off(&mut self) -> Result<(), DeviceError>;
}
