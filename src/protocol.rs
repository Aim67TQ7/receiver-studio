//! HID++ receiver transport. Protocol references are documented in README.md.
use std::{
    collections::VecDeque,
    fmt,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Io(String),
    Timeout,
    Device(u8),
    Malformed,
    Cancelled,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(s) => write!(f, "{s}"),
            Self::Timeout => write!(
                f,
                "Receiver did not reply. Reconnect it and close other pairing tools."
            ),
            Self::Device(n) => write!(f, "Receiver rejected the command (HID++ error 0x{n:02X})."),
            Self::Malformed => write!(f, "Receiver returned an incomplete or invalid report."),
            Self::Cancelled => write!(f, "Pairing cancelled."),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;
pub trait Transport {
    fn write(&self, packet: &[u8]) -> Result<()>;
    fn read(&self, timeout_ms: i32) -> Result<Option<Vec<u8>>>;
}
impl Transport for hidapi::HidDevice {
    fn write(&self, p: &[u8]) -> Result<()> {
        let n = hidapi::HidDevice::write(self, p).map_err(|e| Error::Io(e.to_string()))?;
        if n != p.len() {
            return Err(Error::Io("Incomplete USB write".into()));
        }
        Ok(())
    }
    fn read(&self, ms: i32) -> Result<Option<Vec<u8>>> {
        let mut b = [0; 64];
        let n = self
            .read_timeout(&mut b, ms)
            .map_err(|e| Error::Io(e.to_string()))?;
        Ok((n > 0).then(|| b[..n].to_vec()))
    }
}
pub fn packet(request: u16, params: &[u8]) -> Result<Vec<u8>> {
    if params.len() > 16 {
        return Err(Error::Malformed);
    }
    let long = request & 0x0200 != 0 || params.len() > 3;
    let mut p = vec![0; if long { 20 } else { 7 }];
    p[..4].copy_from_slice(&[
        if long { 0x11 } else { 0x10 },
        0xff,
        (request >> 8) as u8,
        request as u8,
    ]);
    p[4..4 + params.len()].copy_from_slice(params);
    Ok(p)
}
pub fn valid(p: &[u8]) -> bool {
    matches!(p.first(), Some(0x10)) && p.len() == 7
        || matches!(p.first(), Some(0x11)) && p.len() == 20
}
pub struct Session<T> {
    pub io: T,
    pending: VecDeque<Vec<u8>>,
}
impl<T: Transport> Session<T> {
    pub fn new(io: T) -> Self {
        Self {
            io,
            pending: VecDeque::new(),
        }
    }
    pub fn request(&mut self, request: u16, params: &[u8]) -> Result<Vec<u8>> {
        self.io.write(&packet(request, params)?)?;
        let end = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < end {
            let Some(p) = self.io.read(100)? else {
                continue;
            };
            if !valid(&p) {
                continue;
            }
            if p[1] == 0xff {
                if p[2] == 0x8f && p[3] == (request >> 8) as u8 && p[4] == request as u8 {
                    return Err(Error::Device(p[5]));
                }
                if p[2] == (request >> 8) as u8 && p[3] == request as u8 {
                    if request == 0x83b5 && p.get(4) != params.first() {
                        continue;
                    }
                    return Ok(p[4..].to_vec());
                }
            }
            if p[2] < 0x80 {
                if self.pending.len() == 128 {
                    self.pending.pop_front();
                }
                self.pending.push_back(p);
            }
        }
        Err(Error::Timeout)
    }
    pub fn notification(&mut self) -> Result<Option<Vec<u8>>> {
        if let Some(p) = self.pending.pop_front() {
            return Ok(Some(p));
        }
        Ok(self.io.read(100)?.filter(|p| valid(p)))
    }
    pub fn read_reg(&mut self, r: u16, params: &[u8]) -> Result<Vec<u8>> {
        self.request(0x8100 | (r & 0x2ff), params)
    }
    pub fn write_reg(&mut self, r: u16, params: &[u8]) -> Result<()> {
        self.request(0x8000 | (r & 0x2ff), params).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Fake(RefCell<VecDeque<Vec<u8>>>);
    impl Transport for Fake {
        fn write(&self, _: &[u8]) -> Result<()> {
            Ok(())
        }
        fn read(&self, _: i32) -> Result<Option<Vec<u8>>> {
            Ok(self.0.borrow_mut().pop_front())
        }
    }
    #[test]
    fn reports_have_required_lengths_and_register_bits() {
        assert_eq!(
            packet(0x80b2, &[1, 0, 60]).unwrap(),
            [0x10, 0xff, 0x80, 0xb2, 1, 0, 60]
        );
        let p = packet(0x82c1, &[1; 10]).unwrap();
        assert_eq!(p.len(), 20);
        assert_eq!(&p[..4], &[0x11, 0xff, 0x82, 0xc1]);
        assert!(packet(0x82c1, &[0; 17]).is_err());
    }
    #[test]
    fn preserves_interleaved_notifications_and_matches_subregister() {
        let mut wrong = vec![0; 20];
        wrong[..5].copy_from_slice(&[0x11, 0xff, 0x83, 0xb5, 0x21]);
        let mut right = wrong.clone();
        right[4] = 0x20;
        let note = vec![0x10, 1, 0x41, 0, 0, 0, 0];
        let mut s = Session::new(Fake(RefCell::new(VecDeque::from([
            note.clone(),
            wrong,
            right,
        ]))));
        assert_eq!(s.read_reg(0x2b5, &[0x20]).unwrap()[0], 0x20);
        assert_eq!(s.notification().unwrap(), Some(note));
    }
    #[test]
    fn rejects_receiver_errors_and_short_reports() {
        let mut s = Session::new(Fake(RefCell::new(VecDeque::from([vec![
            0x10, 0xff, 0x8f, 0x80, 0xb2, 7, 0,
        ]]))));
        assert_eq!(s.write_reg(0xb2, &[1, 0, 60]), Err(Error::Device(7)));
        assert!(!valid(&[0x11, 0xff, 0x54]));
    }
}
