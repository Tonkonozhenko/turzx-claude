use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use crate::port::{self, Selector};
use crate::protocol::{self, Command, Orientation, SubRevision};
use crate::{Canvas, DeviceError, Display, Rect, Tone, canvas::clip};

/// Byte stream to a screen. Implemented for serial ports; tests use in-memory fakes.
pub trait Transport: Read + Write + Send {
    /// Drop unread input (after the HELLO probe).
    fn clear_input(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Transport for Box<dyn serialport::SerialPort> {
    fn clear_input(&mut self) -> io::Result<()> {
        self.clear(serialport::ClearBuffer::Input)
            .map_err(io::Error::other)
    }
}

const BAUD: u32 = 115_200;
const TIMEOUT: Duration = Duration::from_secs(1);

/// A rev-A screen (Turing 3.5", UsbMonitor 3.5"/5"/7") on a serial port.
pub struct RevA {
    selector: Selector,
    orientation: Orientation,
    link: Option<Box<dyn Transport>>,
    size: (u32, u32),
    sub_revision: Option<SubRevision>,
    port: Option<PathBuf>,
    tone: Tone,
}

impl std::fmt::Debug for RevA {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RevA")
            .field("port", &self.port)
            .field("orientation", &self.orientation)
            .field("sub_revision", &self.sub_revision)
            .field("connected", &self.link.is_some())
            .finish()
    }
}

impl RevA {
    /// A closed screen; [`Display::open`] finds the port and runs the handshake.
    pub fn new(selector: Selector, orientation: Orientation) -> RevA {
        RevA {
            selector,
            orientation,
            link: None,
            size: (0, 0),
            sub_revision: None,
            port: None,
            tone: Tone::neutral(),
        }
    }

    /// Connect over an already open transport (runs the handshake).
    pub fn with_transport(
        link: Box<dyn Transport>,
        orientation: Orientation,
    ) -> Result<RevA, DeviceError> {
        let mut s = RevA::new(Selector::Auto, orientation);
        s.handshake(link)?;
        Ok(s)
    }

    /// Colour correction for uploaded pixels (default: [`Tone::neutral`]); kept across reconnects.
    pub fn set_tone(&mut self, tone: Tone) {
        self.tone = tone;
    }

    /// Model reported by the HELLO probe of the current connection.
    pub fn sub_revision(&self) -> Option<SubRevision> {
        self.sub_revision
    }

    /// Device path of the current connection.
    pub fn port(&self) -> Option<&std::path::Path> {
        self.port.as_deref()
    }

    fn handshake(&mut self, mut link: Box<dyn Transport>) -> Result<(), DeviceError> {
        let io = |e| DeviceError::io("screen handshake", e);
        link.write_all(&protocol::HELLO)
            .and_then(|()| link.flush())
            .map_err(io)?;
        let answer = read_upto(&mut *link, 6).map_err(io)?;
        link.clear_input().map_err(io)?;
        let sub = SubRevision::from_hello(&answer);
        let size = self.orientation.apply(sub.native_size());
        link.write_all(&protocol::orientation(self.orientation, size))
            .map_err(io)?;
        // The panel may have been left off by a previous run; off persists across reconnects.
        link.write_all(&protocol::header(Command::ScreenOn, 0, 0, 0, 0))
            .map_err(io)?;
        link.flush().map_err(io)?;
        self.sub_revision = Some(sub);
        self.size = size;
        self.link = Some(link);
        log::debug!("rev-A handshake: {sub:?}, {}x{}", size.0, size.1);
        Ok(())
    }

    fn send(&mut self, what: &str, parts: &[&[u8]]) -> Result<(), DeviceError> {
        let link = self.link.as_mut().ok_or(DeviceError::NotConnected)?;
        let res = parts
            .iter()
            .try_for_each(|p| link.write_all(p))
            .and_then(|()| link.flush());
        res.map_err(|e| {
            self.close();
            DeviceError::io(format!("{what} failed"), e)
        })
    }
}

/// Read up to `n` bytes, stopping early on timeout or end of stream.
fn read_upto(r: &mut dyn Read, n: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0; n];
    let mut got = 0;
    while got < n {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(k) => got += k,
            Err(e)
                if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock =>
            {
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    buf.truncate(got);
    Ok(buf)
}

fn open_serial(path: &std::path::Path) -> Result<Box<dyn Transport>, DeviceError> {
    // Probe access first: serialport's error kinds do not reliably distinguish EACCES.
    if let Err(e) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
    {
        return Err(if e.kind() == io::ErrorKind::PermissionDenied {
            DeviceError::Permission(port::permission_hint(path))
        } else {
            DeviceError::io(format!("cannot open {}", path.display()), e)
        });
    }
    let p = serialport::new(path.to_string_lossy(), BAUD)
        .flow_control(serialport::FlowControl::Hardware)
        .timeout(TIMEOUT)
        .open()
        .map_err(|e| {
            DeviceError::io(
                format!("cannot open {}", path.display()),
                io::Error::other(e),
            )
        })?;
    Ok(Box::new(p))
}

impl Display for RevA {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn connected(&self) -> bool {
        self.link.is_some()
    }

    fn open(&mut self) -> Result<(), DeviceError> {
        self.close();
        let path = port::find(&self.selector)?;
        let link = open_serial(&path)?;
        self.handshake(link)?;
        log::info!(
            "screen connected on {} ({:?})",
            path.display(),
            self.sub_revision.unwrap()
        );
        self.port = Some(path);
        Ok(())
    }

    fn close(&mut self) {
        self.link = None;
    }

    fn set_brightness(&mut self, level: u8) -> Result<(), DeviceError> {
        self.send("set brightness", &[&protocol::brightness(level)])
    }

    fn show(&mut self, frame: &Canvas, rect: Rect) -> Result<(), DeviceError> {
        self.show_many(frame, &[rect])
    }

    /// Writes every rectangle, then flushes once: no drain gap between rectangles.
    fn show_many(&mut self, frame: &Canvas, rects: &[Rect]) -> Result<(), DeviceError> {
        let (w, h) = self.size;
        let mut bufs: Vec<Vec<u8>> = Vec::new();
        for &rect in rects {
            let r = clip(clip(rect, frame.bounds()), Rect::new(0, 0, w, h));
            if r.is_empty() {
                continue;
            }
            bufs.push(protocol::bitmap_header(r.x0, r.y0, r.x1 - 1, r.y1 - 1).to_vec());
            bufs.push(frame.rgb565_le_with(&self.tone, r));
        }
        if bufs.is_empty() {
            return Ok(());
        }
        let parts: Vec<&[u8]> = bufs
            .iter()
            .flat_map(|b| b.chunks(protocol::chunk_size(w)))
            .collect();
        self.send("bitmap upload", &parts)
    }

    fn screen_off(&mut self) -> Result<(), DeviceError> {
        self.send(
            "screen off",
            &[&protocol::header(Command::ScreenOff, 0, 0, 0, 0)],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rgb;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Fake {
        written: Arc<Mutex<Vec<u8>>>,
        reply: Vec<u8>,
        fail_writes: Arc<Mutex<bool>>,
        flushes: Arc<Mutex<usize>>,
    }

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.reply.is_empty() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let n = buf.len().min(self.reply.len());
            buf[..n].copy_from_slice(&self.reply[..n]);
            self.reply.drain(..n);
            Ok(n)
        }
    }

    impl Write for Fake {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if *self.fail_writes.lock().unwrap() {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.written.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            *self.flushes.lock().unwrap() += 1;
            Ok(())
        }
    }

    impl Transport for Fake {}

    fn take(f: &Fake) -> Vec<u8> {
        std::mem::take(&mut *f.written.lock().unwrap())
    }

    #[test]
    fn handshake_bytes_for_silent_turing_3_5() {
        let fake = Fake::default();
        let s = RevA::with_transport(Box::new(fake.clone()), Orientation::Landscape).unwrap();
        assert_eq!(s.sub_revision(), Some(SubRevision::Turing3_5));
        assert_eq!(s.size(), (480, 320));
        let mut want = vec![69; 6];
        want.extend([
            0, 0, 0, 0, 0, 121, 102, 0x01, 0xE0, 0x01, 0x40, 0, 0, 0, 0, 0,
        ]);
        want.extend([0, 0, 0, 0, 0, 109]);
        assert_eq!(take(&fake), want);
    }

    #[test]
    fn hello_answer_selects_size() {
        let fake = Fake {
            reply: vec![2; 6],
            ..Fake::default()
        };
        let s = RevA::with_transport(Box::new(fake), Orientation::Portrait).unwrap();
        assert_eq!(s.sub_revision(), Some(SubRevision::UsbMonitor5));
        assert_eq!(s.size(), (480, 800));
    }

    #[test]
    fn bitmap_upload_is_header_then_rgb565_le() {
        let fake = Fake::default();
        let mut s = RevA::with_transport(Box::new(fake.clone()), Orientation::Landscape).unwrap();
        take(&fake);
        let mut frame = Canvas::new(480, 320, Rgb(0, 0, 0));
        frame.fill_rect(10.0, 20.0, 12.0, 21.0, Rgb(255, 0, 0));
        s.show(&frame, Rect::new(10, 20, 12, 21)).unwrap();
        let mut want = protocol::bitmap_header(10, 20, 11, 20).to_vec();
        want.extend([0x00, 0xF8, 0x00, 0xF8]);
        assert_eq!(take(&fake), want);

        // a full frame is 6 header bytes + 480*320*2 payload
        s.show(&frame, frame.bounds()).unwrap();
        assert_eq!(take(&fake).len(), 6 + 480 * 320 * 2);
    }

    #[test]
    fn upload_applies_tone() {
        let fake = Fake::default();
        let mut s = RevA::with_transport(Box::new(fake.clone()), Orientation::Landscape).unwrap();
        take(&fake);
        let frame = Canvas::new(480, 320, Rgb::hex("#D97757"));
        let r = Rect::new(0, 0, 1, 1);
        s.show(&frame, r).unwrap();
        let neutral = take(&fake);
        s.set_tone(Tone::saturation(1.4));
        s.show(&frame, r).unwrap();
        let toned = take(&fake);
        assert_eq!(toned[..6], neutral[..6]); // same header
        assert_eq!(
            toned[6..],
            Tone::saturation(1.4)
                .rgb565(Rgb::hex("#D97757"))
                .to_le_bytes()
        );
        assert_ne!(toned[6..], neutral[6..]);
    }

    #[test]
    fn show_many_matches_show_bytes_with_one_flush() {
        let fake = Fake::default();
        let mut s = RevA::with_transport(Box::new(fake.clone()), Orientation::Landscape).unwrap();
        take(&fake);
        let mut frame = Canvas::new(480, 320, Rgb(0, 0, 0));
        frame.fill_rect(0.0, 0.0, 480.0, 40.0, Rgb(76, 154, 255));
        let rects = [
            Rect::new(0, 0, 480, 20),
            Rect::new(5, 30, 9, 31),
            Rect::new(470, 300, 500, 330), // clipped
            Rect::new(10, 10, 10, 20),     // empty: skipped
        ];
        for r in rects {
            s.show(&frame, r).unwrap();
        }
        let one_by_one = take(&fake);
        *fake.flushes.lock().unwrap() = 0;
        s.show_many(&frame, &rects).unwrap();
        assert_eq!(take(&fake), one_by_one);
        assert_eq!(*fake.flushes.lock().unwrap(), 1);
    }

    #[test]
    fn brightness_and_screen_off() {
        let fake = Fake::default();
        let mut s = RevA::with_transport(Box::new(fake.clone()), Orientation::Landscape).unwrap();
        take(&fake);
        s.set_brightness(100).unwrap();
        s.screen_off().unwrap();
        assert_eq!(take(&fake), [0, 0, 0, 0, 0, 110, 0, 0, 0, 0, 0, 108]);
    }

    #[test]
    fn write_error_disconnects() {
        let fake = Fake::default();
        let mut s = RevA::with_transport(Box::new(fake.clone()), Orientation::Landscape).unwrap();
        *fake.fail_writes.lock().unwrap() = true;
        assert!(matches!(s.set_brightness(50), Err(DeviceError::Io { .. })));
        assert!(!s.connected());
        assert!(matches!(
            s.set_brightness(50),
            Err(DeviceError::NotConnected)
        ));
    }
}
