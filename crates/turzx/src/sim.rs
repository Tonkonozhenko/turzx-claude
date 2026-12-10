use std::path::PathBuf;

use crate::{Canvas, DeviceError, Display, Rect, Rgb};

/// In-memory screen for tests and hardware-free runs.
///
/// Keeps the composed frame, every brightness level and uploaded rectangle, and can simulate
/// unplugging (`available = false`) or a single failed write (`fail_next = true`).
#[derive(Debug)]
pub struct Sim {
    pub frame: Canvas,
    pub brightness: Option<u8>,
    pub brightness_log: Vec<u8>,
    pub sent: Vec<Rect>,
    pub is_on: bool,
    pub fail_next: bool,
    pub available: bool,
    /// When set, the frame is written to this PNG after every upload.
    pub save_to: Option<PathBuf>,
    open: bool,
}

impl Sim {
    pub fn new(width: u32, height: u32) -> Sim {
        Sim {
            frame: Canvas::new(width, height, Rgb(0, 0, 0)),
            brightness: None,
            brightness_log: Vec::new(),
            sent: Vec::new(),
            is_on: true,
            fail_next: false,
            available: true,
            save_to: None,
            open: false,
        }
    }

    pub fn saving_to(mut self, path: impl Into<PathBuf>) -> Sim {
        self.save_to = Some(path.into());
        self
    }

    fn check(&mut self) -> Result<(), DeviceError> {
        if !self.open {
            return Err(DeviceError::NotConnected);
        }
        if self.fail_next || !self.available {
            self.fail_next = false;
            self.open = false;
            return Err(DeviceError::Protocol("simulated write failure".into()));
        }
        Ok(())
    }
}

impl Display for Sim {
    fn size(&self) -> (u32, u32) {
        (self.frame.width(), self.frame.height())
    }

    fn connected(&self) -> bool {
        self.open
    }

    fn open(&mut self) -> Result<(), DeviceError> {
        if !self.available {
            return Err(DeviceError::NotFound("simulated screen unplugged".into()));
        }
        self.open = true;
        self.is_on = true;
        Ok(())
    }

    fn close(&mut self) {
        self.open = false;
    }

    fn set_brightness(&mut self, level: u8) -> Result<(), DeviceError> {
        self.check()?;
        self.brightness = Some(level);
        self.brightness_log.push(level);
        Ok(())
    }

    fn show(&mut self, frame: &Canvas, rect: Rect) -> Result<(), DeviceError> {
        self.check()?;
        self.frame.blit(&frame.crop(rect), rect.x0, rect.y0);
        self.sent.push(rect);
        if let Some(p) = &self.save_to {
            self.frame
                .save_png(p)
                .map_err(|e| DeviceError::io("saving simulated frame", e))?;
        }
        Ok(())
    }

    fn screen_off(&mut self) -> Result<(), DeviceError> {
        self.check()?;
        self.is_on = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_uploads_and_fails_like_hardware() {
        let mut s = Sim::new(8, 4);
        assert!(matches!(
            s.set_brightness(50),
            Err(DeviceError::NotConnected)
        ));
        s.open().unwrap();
        let mut f = Canvas::new(8, 4, Rgb(1, 2, 3));
        f.fill_rect(0.0, 0.0, 2.0, 2.0, Rgb(9, 9, 9));
        s.show(&f, Rect::new(0, 0, 2, 2)).unwrap();
        assert_eq!(s.frame.pixel(1, 1), Rgb(9, 9, 9));
        assert_eq!(s.frame.pixel(3, 3), Rgb(0, 0, 0)); // outside the rect: untouched
        s.set_brightness(60).unwrap();
        assert_eq!(s.brightness_log, vec![60]);

        s.fail_next = true;
        assert!(s.screen_off().is_err());
        assert!(!s.connected());
        s.available = false;
        assert!(matches!(s.open(), Err(DeviceError::NotFound(_))));
        s.available = true;
        s.open().unwrap();
        s.screen_off().unwrap();
        assert!(!s.is_on);
    }
}
