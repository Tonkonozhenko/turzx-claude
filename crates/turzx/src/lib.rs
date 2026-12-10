//! Toolkit for Turing / TURZX "UsbMonitor" rev-A USB IPS screens (USB `1a86:5722`).
//!
//! The crate is independent of any particular app. It provides:
//!
//! - [`port::find`]: locate the screen's serial port (`/dev/turzx` udev symlink or a sysfs scan)
//! - [`RevA`]: the rev-A serial protocol (HELLO probe, orientation, brightness, screen on/off,
//!   RGB565 bitmap upload)
//! - [`Display`]: the screen interface, implemented by [`RevA`] and the in-memory [`Sim`]
//! - [`Canvas`] and [`Font`]: an RGB frame buffer with anti-aliased shapes and TTF text
//! - [`diff::dirty_rects`]: changed regions between two frames, so only those are uploaded
//!
//! The link runs at about 165 KB/s, so a full 480×320 frame takes almost two seconds: draw the
//! whole frame each tick, diff it against the previous one and [`Display::show`] only the dirty
//! rectangles.
//!
//! ```no_run
//! use turzx::{Canvas, Display, Orientation, RevA, Rgb, port::Selector};
//!
//! let mut screen = RevA::new(Selector::Auto, Orientation::Landscape);
//! screen.open()?;
//! let (w, h) = screen.size();
//! let mut frame = Canvas::new(w, h, Rgb(0, 0, 0));
//! frame.fill_rect(10.0, 10.0, 110.0, 60.0, Rgb(76, 154, 255));
//! for rect in turzx::diff::dirty_rects(None, &frame, turzx::diff::TILE) {
//!     screen.show(&frame, rect)?;
//! }
//! screen.set_brightness(60)?;
//! # Ok::<(), turzx::DeviceError>(())
//! ```

mod canvas;
pub mod diff;
mod display;
mod error;
pub mod port;
pub mod protocol;
mod reva;
mod sim;
mod text;
mod tone;

pub use canvas::{Canvas, Rect, Rgb};
pub use display::Display;
pub use error::DeviceError;
pub use protocol::{Orientation, SubRevision};
pub use reva::{RevA, Transport};
pub use sim::Sim;
pub use text::{Font, HAlign, VAlign};
pub use tone::Tone;
