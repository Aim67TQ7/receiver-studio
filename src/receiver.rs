use crate::protocol::{Error, Result, Session, Transport};
use hidapi::HidApi;
use std::{collections::BTreeMap, ffi::CString};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Unifying,
    Bolt,
    Other,
}
impl Family {
    pub fn from_pid(pid: u16) -> Self {
        match pid {
            0xc52b | 0xc532 => Self::Unifying,
            0xc548 => Self::Bolt,
            _ => Self::Other,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Unifying => "Unifying",
            Self::Bolt => "Logi Bolt",
            Self::Other => "Unidentified / model-specific",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Receiver {
    pub path: CString,
    pub pid: u16,
    pub name: String,
    pub family: Family,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub slot: u8,
    pub name: String,
    pub identity: Vec<u8>,
}
#[derive(Clone, Debug)]
pub struct Inventory {
    pub devices: Vec<Device>,
    pub capacity: u8,
}

pub fn enumerate() -> Result<Vec<Receiver>> {
    let api = HidApi::new().map_err(|e| Error::Io(e.to_string()))?;
    let mut map = BTreeMap::new();
    for d in api
        .device_list()
        .filter(|d| d.vendor_id() == 0x046d && d.usage_page() == 0xff00)
    {
        // macOS exposes several usages for one IOHID device. Deduplicate by the
        // actual HID path, never VID/PID: two identical receivers must stay separate.
        let path = d.path().to_owned();
        let family = Family::from_pid(d.product_id());
        map.entry(path.as_bytes().to_vec()).or_insert(Receiver {
            path,
            pid: d.product_id(),
            family,
            name: d
                .product_string()
                .unwrap_or("Logitech HID device")
                .to_owned(),
        });
    }
    Ok(map.into_values().collect())
}
pub fn open(r: &Receiver) -> Result<Session<hidapi::HidDevice>> {
    let api = HidApi::new().map_err(|e| Error::Io(e.to_string()))?;
    api.set_open_exclusive(false);
    let dev = api.open_path(&r.path).map_err(|e| Error::Io(format!("Cannot open receiver: {e}. Check System Settings > Privacy & Security > Input Monitoring, then relaunch Receiver Studio.")))?;
    Ok(Session::new(dev))
}
fn vacant(e: &Error) -> bool {
    matches!(e, Error::Device(2 | 3 | 8))
}
pub fn inventory<T: Transport>(s: &mut Session<T>, family: Family) -> Result<Inventory> {
    let capacity = match family {
        Family::Unifying => {
            let info = s.read_reg(0x2b5, &[3])?;
            let n = *info.get(6).ok_or(Error::Malformed)?;
            if !(1..=6).contains(&n) {
                return Err(Error::Malformed);
            }
            n
        }
        Family::Bolt => 6,
        Family::Other => {
            return Err(Error::Io(
                "Native pairing is disabled for this receiver model.".into(),
            ));
        }
    };
    let mut devices = vec![];
    for slot in 1..=capacity {
        let sub = if family == Family::Bolt {
            0x50 + slot
        } else {
            0x20 + slot - 1
        };
        let info = match s.read_reg(0x2b5, &[sub]) {
            Ok(b) => b,
            Err(e) if vacant(&e) => continue,
            Err(e) => return Err(e),
        };
        let identity = if family == Family::Bolt {
            info.get(2..8)
        } else {
            info.get(3..5)
        }
        .ok_or(Error::Malformed)?
        .to_vec();
        if identity.iter().all(|n| *n == 0) {
            continue;
        }
        let name_sub = if family == Family::Bolt {
            vec![0x60 + slot, 1]
        } else {
            vec![0x40 + slot - 1]
        };
        let name = match s.read_reg(0x2b5, &name_sub) {
            Ok(b) => decode_name(&b, family).unwrap_or_else(|| format!("Device in slot {slot}")),
            Err(_) => format!("Device in slot {slot}"),
        };
        devices.push(Device {
            slot,
            name,
            identity,
        });
    }
    let count = s.read_reg(0x02, &[])?;
    let expected = usize::from(*count.get(1).ok_or(Error::Malformed)?);
    if expected != devices.len() {
        return Err(Error::Io(format!(
            "Receiver reports {expected} paired devices but {} slots could be read. Reconnect it and retry.",
            devices.len()
        )));
    }
    Ok(Inventory { devices, capacity })
}
fn decode_name(b: &[u8], f: Family) -> Option<String> {
    let (start, n) = if f == Family::Bolt {
        (3, usize::from(*b.get(2)?).min(14))
    } else {
        (2, usize::from(*b.get(1)?))
    };
    let text = String::from_utf8_lossy(b.get(start..start + n)?)
        .trim_matches(char::from(0))
        .to_owned();
    (!text.is_empty()).then_some(text)
}
pub fn added(before: &Inventory, after: &Inventory) -> Option<Device> {
    after
        .devices
        .iter()
        .find(|d| {
            !before
                .devices
                .iter()
                .any(|b| b.slot == d.slot && b.identity == d.identity)
        })
        .cloned()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_receivers_can_pair() {
        assert_eq!(Family::from_pid(0xc548), Family::Bolt);
        assert_eq!(Family::from_pid(0xc52b), Family::Unifying);
        assert_eq!(Family::from_pid(0xc52f), Family::Other);
        assert_eq!(Family::from_pid(0xc539), Family::Other);
    }
    #[test]
    fn readback_must_contain_new_identity() {
        let a = Inventory {
            devices: vec![Device {
                slot: 1,
                name: "Mouse".into(),
                identity: vec![1, 2],
            }],
            capacity: 6,
        };
        assert!(added(&a, &a).is_none());
        let mut b = a.clone();
        b.devices[0].identity = vec![3, 4];
        assert!(added(&a, &b).is_some());
    }
    #[test]
    fn bounds_checked_names() {
        assert!(decode_name(&[0x40, 50, 65], Family::Unifying).is_none());
        assert_eq!(
            decode_name(&[0x40, 3, 75, 56, 48], Family::Unifying).as_deref(),
            Some("K80")
        );
    }
}
