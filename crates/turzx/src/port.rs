//! Finding the screen's serial port.

use std::fs;
use std::path::{Path, PathBuf};

use crate::DeviceError;

/// USB serial number of the TURZX / Turing 3.5" rev-A screen.
pub const SERIAL_NUMBER: &str = "USB35INCHIPSV2";
/// USB vendor and product id (WCH CH552-based CDC device).
pub const USB_ID: (u16, u16) = (0x1a86, 0x5722);
/// Stable path created by the udev rule shipped with turzx.
pub const UDEV_SYMLINK: &str = "/dev/turzx";

/// Which port to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    /// `/dev/turzx`, else the first tty whose USB device matches [`SERIAL_NUMBER`] or [`USB_ID`].
    Auto,
    Path(PathBuf),
}

impl Selector {
    /// `"AUTO"` (any case) or a device path.
    pub fn parse(s: &str) -> Selector {
        if s.eq_ignore_ascii_case("auto") {
            Selector::Auto
        } else {
            Selector::Path(s.into())
        }
    }
}

/// Resolve `sel` to a device path on this machine.
pub fn find(sel: &Selector) -> Result<PathBuf, DeviceError> {
    find_in(sel, Path::new("/"))
}

/// [`find`] against a filesystem rooted at `root` (for tests).
pub fn find_in(sel: &Selector, root: &Path) -> Result<PathBuf, DeviceError> {
    match sel {
        Selector::Path(p) => {
            if root.join(p.strip_prefix("/").unwrap_or(p)).exists() {
                Ok(p.clone())
            } else {
                Err(DeviceError::NotFound(format!(
                    "configured port {} does not exist",
                    p.display()
                )))
            }
        }
        Selector::Auto => {
            if root.join(UDEV_SYMLINK.trim_start_matches('/')).exists() {
                return Ok(UDEV_SYMLINK.into());
            }
            scan_sysfs(root).ok_or_else(|| {
                DeviceError::NotFound(format!(
                    "Turing 3.5\" screen (USB {:04x}:{:04x}) not found",
                    USB_ID.0, USB_ID.1
                ))
            })
        }
    }
}

fn scan_sysfs(root: &Path) -> Option<PathBuf> {
    let class = root.join("sys/class/tty");
    let mut names: Vec<String> = fs::read_dir(&class)
        .ok()?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("ttyACM") || n.starts_with("ttyUSB"))
        .collect();
    names.sort();
    names
        .into_iter()
        .find(|n| matches_screen(&class.join(n).join("device/..")))
        .map(|n| PathBuf::from("/dev").join(n))
}

fn matches_screen(usb_dev: &Path) -> bool {
    let read = |f: &str| {
        fs::read_to_string(usb_dev.join(f))
            .map(|s| s.trim().to_string())
            .ok()
    };
    if read("serial").as_deref() == Some(SERIAL_NUMBER) {
        return true;
    }
    let id = |f: &str| read(f).and_then(|s| u16::from_str_radix(&s, 16).ok());
    id("idVendor") == Some(USB_ID.0) && id("idProduct") == Some(USB_ID.1)
}

/// Actionable message for a port that exists but cannot be opened.
pub fn permission_hint(port: &Path) -> String {
    format!(
        "permission denied opening {}. Install the udev rule (sudo cp contrib/60-turzx.rules \
         /etc/udev/rules.d/ && sudo udevadm control --reload && sudo udevadm trigger) and replug \
         the screen, or add yourself to the 'dialout' group.",
        port.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn usb_tty(root: &Path, tty: &str, files: &[(&str, &str)]) {
        let dev = root.join(format!("sys/devices/usb1/{tty}-dev"));
        let iface = dev.join("1-2:1.0");
        fs::create_dir_all(&iface).unwrap();
        for (k, v) in files {
            fs::write(dev.join(k), format!("{v}\n")).unwrap();
        }
        let class = root.join("sys/class/tty").join(tty);
        fs::create_dir_all(&class).unwrap();
        symlink(&iface, class.join("device")).unwrap();
    }

    #[test]
    fn auto_finds_by_serial_or_usb_id() {
        let t = tempfile::tempdir().unwrap();
        usb_tty(
            t.path(),
            "ttyACM0",
            &[("idVendor", "2341"), ("idProduct", "0043")],
        );
        usb_tty(
            t.path(),
            "ttyACM1",
            &[("idVendor", "1a86"), ("idProduct", "5722")],
        );
        assert_eq!(
            find_in(&Selector::Auto, t.path()).unwrap(),
            PathBuf::from("/dev/ttyACM1")
        );

        let t = tempfile::tempdir().unwrap();
        usb_tty(t.path(), "ttyACM3", &[("serial", SERIAL_NUMBER)]);
        assert_eq!(
            find_in(&Selector::Auto, t.path()).unwrap(),
            PathBuf::from("/dev/ttyACM3")
        );
    }

    #[test]
    fn udev_symlink_wins_and_missing_is_not_found() {
        let t = tempfile::tempdir().unwrap();
        assert!(matches!(
            find_in(&Selector::Auto, t.path()),
            Err(DeviceError::NotFound(_))
        ));
        fs::create_dir_all(t.path().join("dev")).unwrap();
        fs::write(t.path().join("dev/turzx"), "").unwrap();
        assert_eq!(
            find_in(&Selector::Auto, t.path()).unwrap(),
            PathBuf::from("/dev/turzx")
        );
    }

    #[test]
    fn configured_path_must_exist() {
        let t = tempfile::tempdir().unwrap();
        let sel = Selector::parse("/dev/ttyACM9");
        assert!(
            matches!(find_in(&sel, t.path()), Err(DeviceError::NotFound(m)) if m.contains("/dev/ttyACM9"))
        );
        fs::create_dir_all(t.path().join("dev")).unwrap();
        fs::write(t.path().join("dev/ttyACM9"), "").unwrap();
        assert_eq!(
            find_in(&sel, t.path()).unwrap(),
            PathBuf::from("/dev/ttyACM9")
        );
        assert_eq!(Selector::parse("AUTO"), Selector::Auto);
    }

    #[test]
    fn hint_names_udev_and_dialout() {
        let h = permission_hint(Path::new("/dev/ttyACM0"));
        assert!(h.contains("udev") && h.contains("dialout") && h.contains("/dev/ttyACM0"));
    }
}
