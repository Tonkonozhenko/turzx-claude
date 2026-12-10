//! Rev-A wire format: pure packet encoders, no I/O.
//!
//! Every command starts with a 6-byte header: `x`, `y`, `ex` and `ey` packed as 10, 10, 10 and
//! 12 bits, then the command byte. Coordinates are inclusive.

/// Command bytes understood by rev-A screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Command {
    Hello = 69,
    ScreenOff = 108,
    ScreenOn = 109,
    SetBrightness = 110,
    SetOrientation = 121,
    DisplayBitmap = 197,
}

/// Panel orientation; landscape modes swap the native width and height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Portrait = 0,
    ReversePortrait = 1,
    Landscape = 2,
    ReverseLandscape = 3,
}

impl Orientation {
    pub fn is_landscape(self) -> bool {
        matches!(self, Orientation::Landscape | Orientation::ReverseLandscape)
    }

    /// Logical size for a panel whose native (portrait) size is `native`.
    pub fn apply(self, native: (u32, u32)) -> (u32, u32) {
        if self.is_landscape() {
            (native.1, native.0)
        } else {
            native
        }
    }
}

/// Model reported by the HELLO probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubRevision {
    /// Original Turing 3.5": does not answer HELLO.
    Turing3_5,
    UsbMonitor3_5,
    UsbMonitor5,
    UsbMonitor7,
}

impl SubRevision {
    /// Classify the 6-byte HELLO answer (empty or anything unknown means a Turing 3.5").
    pub fn from_hello(answer: &[u8]) -> Self {
        match answer {
            [1, 1, 1, 1, 1, 1] => SubRevision::UsbMonitor3_5,
            [2, 2, 2, 2, 2, 2] => SubRevision::UsbMonitor5,
            [3, 3, 3, 3, 3, 3] => SubRevision::UsbMonitor7,
            _ => SubRevision::Turing3_5,
        }
    }

    /// Native portrait size in pixels.
    pub fn native_size(self) -> (u32, u32) {
        match self {
            SubRevision::Turing3_5 | SubRevision::UsbMonitor3_5 => (320, 480),
            SubRevision::UsbMonitor5 => (480, 800),
            SubRevision::UsbMonitor7 => (600, 1024),
        }
    }
}

/// The HELLO probe: the command byte six times.
pub const HELLO: [u8; 6] = [Command::Hello as u8; 6];

/// 6-byte command header.
pub fn header(cmd: Command, x: u32, y: u32, ex: u32, ey: u32) -> [u8; 6] {
    [
        (x >> 2) as u8,
        (((x & 0b11) << 6) | (y >> 4)) as u8,
        (((y & 0xF) << 4) | (ex >> 6)) as u8,
        (((ex & 0x3F) << 2) | (ey >> 8)) as u8,
        (ey & 0xFF) as u8,
        cmd as u8,
    ]
}

/// Brightness in percent (clamped to 0..=100); the panel takes it inverted, 255 = darkest.
pub fn brightness(level: u8) -> [u8; 6] {
    let level = u32::from(level.min(100));
    header(Command::SetBrightness, 255 - level * 255 / 100, 0, 0, 0)
}

/// 16-byte orientation packet; `size` is the logical size after rotation.
pub fn orientation(o: Orientation, size: (u32, u32)) -> [u8; 16] {
    let mut p = [0u8; 16];
    p[..6].copy_from_slice(&header(Command::SetOrientation, 0, 0, 0, 0));
    p[6] = o as u8 + 100;
    p[7..9].copy_from_slice(&(size.0 as u16).to_be_bytes());
    p[9..11].copy_from_slice(&(size.1 as u16).to_be_bytes());
    p
}

/// Header announcing a bitmap for the inclusive box `(x0, y0)..=(x1, y1)`.
pub fn bitmap_header(x0: u32, y0: u32, x1: u32, y1: u32) -> [u8; 6] {
    header(Command::DisplayBitmap, x0, y0, x1, y1)
}

/// Payload write size: eight rows of the logical width in RGB565.
pub fn chunk_size(width: u32) -> usize {
    width as usize * 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_packs_coordinates() {
        // x=513: x>>2=128, (x&3)<<6=64; y=770: y>>4=48, (y&15)<<4=32; ex=63: ex>>6=0, (ex&63)<<2=252;
        // ey=700: ey>>8=2, ey&255=0xBC
        let h = header(Command::DisplayBitmap, 513, 770, 63, 700);
        assert_eq!(h, [128, 112, 32, 252 | 2, 0xBC, 197]);
    }

    #[test]
    fn full_landscape_bitmap_header() {
        // 480x320: (0,0)..=(479,319)
        // byte2 = (0&15)<<4 | 479>>6 = 7; byte3 = (479&63)<<2 | 319>>8 = 31<<2 | 1 = 125; byte4 = 319&255 = 63
        assert_eq!(bitmap_header(0, 0, 479, 319), [0, 0, 7, 125, 63, 197]);
    }

    #[test]
    fn brightness_is_inverted_and_clamped() {
        assert_eq!(brightness(100), [0, 0, 0, 0, 0, 110]);
        // 0 % -> 255: byte0 = 255>>2 = 63, byte1 = (255&3)<<6 = 192
        assert_eq!(brightness(0), [63, 192, 0, 0, 0, 110]);
        assert_eq!(brightness(200), brightness(100));
        // 60 % -> 255 - 153 = 102 -> byte0 = 25, byte1 = (102&3)<<6 = 128
        assert_eq!(brightness(60), [25, 128, 0, 0, 0, 110]);
    }

    #[test]
    fn orientation_packet() {
        let p = orientation(Orientation::Landscape, (480, 320));
        assert_eq!(
            p,
            [
                0, 0, 0, 0, 0, 121, 102, 0x01, 0xE0, 0x01, 0x40, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(
            orientation(Orientation::ReverseLandscape, (480, 320))[6],
            103
        );
    }

    #[test]
    fn hello_classification() {
        assert_eq!(HELLO, [69; 6]);
        assert_eq!(SubRevision::from_hello(&[]), SubRevision::Turing3_5);
        assert_eq!(SubRevision::from_hello(&[1; 6]), SubRevision::UsbMonitor3_5);
        assert_eq!(SubRevision::from_hello(&[3; 6]).native_size(), (600, 1024));
        assert_eq!(Orientation::Landscape.apply((320, 480)), (480, 320));
        assert_eq!(chunk_size(480), 3840);
    }
}
