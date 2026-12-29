use crate::{
    protocol::{Error, Result, Session, Transport},
    receiver::{self, Family, Inventory, Receiver},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver as Inbox, Sender},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub enum Event {
    Status(String),
    Candidate(String),
    Challenge(String),
    Finished(std::result::Result<Inventory, String>),
}
#[derive(Debug, Default)]
struct Discovery {
    counter: Option<u16>,
    address: Option<[u8; 6]>,
    auth: u8,
    kind: u8,
    name: Option<String>,
}
impl Discovery {
    fn accept(&mut self, p: &[u8]) -> Result<()> {
        if p.len() != 20 {
            return Err(Error::Malformed);
        }
        let d = &p[4..];
        let counter = u16::from_le_bytes([p[3], d[0]]);
        if self.counter.is_some_and(|n| n != counter) {
            return Ok(());
        }
        self.counter = Some(counter);
        match d[1] {
            0 => {
                self.address = Some(d[6..12].try_into().map_err(|_| Error::Malformed)?);
                self.auth = d[14];
                self.kind = d[3];
            }
            1 => {
                let n = usize::from(d[2]);
                let name = d.get(3..3 + n).ok_or(Error::Malformed)?;
                self.name = Some(String::from_utf8_lossy(name).into_owned());
            }
            _ => {}
        }
        Ok(())
    }
    fn ready(&self) -> bool {
        self.address.is_some() && self.name.is_some()
    }
}
fn challenge(auth: u8, key: &[u8]) -> Result<String> {
    let key = std::str::from_utf8(key).map_err(|_| Error::Malformed)?;
    if key.len() != 6 || !key.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Error::Malformed);
    }
    if auth & 1 != 0 {
        Ok(format!(
            "On the NEW keyboard, type {key}, then press Return."
        ))
    } else {
        let n: u16 = key.parse().map_err(|_| Error::Malformed)?;
        if n > 1023 {
            return Err(Error::Malformed);
        }
        let clicks = (0..10)
            .rev()
            .map(|bit| if n & (1 << bit) != 0 { "Right" } else { "Left" })
            .collect::<Vec<_>>()
            .join(" > ");
        Ok(format!(
            "On the NEW mouse, click:\n{clicks}\nThen press the left and right buttons together."
        ))
    }
}
pub fn run(r: Receiver, events: Sender<Event>, approval: Inbox<()>, cancel: Arc<AtomicBool>) {
    let result = receiver::open(&r)
        .and_then(|mut s| run_session(&mut s, r.family, &events, &approval, &cancel));
    let _ = events.send(Event::Finished(result.map_err(|e| e.to_string())));
}
fn run_session<T: Transport>(
    s: &mut Session<T>,
    family: Family,
    events: &Sender<Event>,
    approval: &Inbox<()>,
    cancel: &AtomicBool,
) -> Result<Inventory> {
    let before = receiver::inventory(s, family)?;
    if before.devices.len() >= usize::from(before.capacity) {
        return Err(Error::Io(
            "Receiver is full. Use another receiver or remove an old device with Logitech's tool."
                .into(),
        ));
    }
    let flags = s.read_reg(0, &[])?;
    let original: [u8; 3] = flags
        .get(..3)
        .ok_or(Error::Malformed)?
        .try_into()
        .map_err(|_| Error::Malformed)?;
    let mut enabled = original;
    enabled[1] |= 0x09;
    if let Err(error) = s.write_reg(0, &enabled) {
        let _ = s.write_reg(0, &original);
        return Err(error);
    }
    let paired = pair(s, family, events, approval, cancel);
    // A completion notification confirms the lock closed. Interrupted sessions
    // need explicit cleanup; both Bolt locks are attempted even if one fails.
    let cleanup = if paired.is_err() {
        close(s, family)
    } else {
        Ok(())
    };
    let restored = s.write_reg(0, &original);
    if let Err(e) = cleanup {
        return Err(Error::Io(format!(
            "Pairing ended; closing pairing mode could not be confirmed: {e}. Unplug/replug the receiver."
        )));
    }
    if let Err(e) = restored {
        return Err(Error::Io(format!(
            "Could not restore receiver notification flags: {e}. Unplug/replug the receiver."
        )));
    }
    let slot = paired?;
    let after = receiver::inventory(s, family)?;
    let new = receiver::added(&before, &after).ok_or_else(|| Error::Io("Pairing ended without a new device in the receiver's pairing table. No success was recorded; refresh and retry.".into()))?;
    if slot.is_some_and(|slot| new.slot != slot) {
        return Err(Error::Io(
            "Pairing event and receiver readback disagree. Refresh before retrying.".into(),
        ));
    }
    let _ = events.send(Event::Status(format!(
        "Paired {}. Verified in receiver slot {}. Move the mouse or type to check input.",
        new.name, new.slot
    )));
    Ok(after)
}

fn close<T: Transport>(s: &mut Session<T>, f: Family) -> Result<()> {
    if f == Family::Bolt {
        let a = s.write_reg(0xc0, &[0, 2]);
        let b = s.write_reg(0x2c1, &[2]);
        a.and(b)
    } else {
        s.write_reg(0xb2, &[2, 0, 0])
    }
}
fn pair<T: Transport>(
    s: &mut Session<T>,
    f: Family,
    events: &Sender<Event>,
    approval: &Inbox<()>,
    cancel: &AtomicBool,
) -> Result<Option<u8>> {
    if f == Family::Other {
        return Err(Error::Io("Unsupported receiver".into()));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    if f == Family::Bolt {
        s.write_reg(0xc0, &[60, 1])?;
    } else {
        s.write_reg(0xb2, &[1, 0, 60])?;
    }
    let _ = events.send(Event::Status(if f == Family::Bolt {
        "Put the device in pairing mode: select an Easy-Switch channel and hold it for 3 seconds until it blinks quickly."
    } else {"Turn the Unifying device off, then on. For Easy-Switch models, select the intended channel and enter pairing mode."}.into()));
    let end = Instant::now() + Duration::from_secs(65);
    let mut discovery = Discovery::default();
    let mut candidate_sent = false;
    let mut pair_started = false;
    let mut unifying_slot = None;
    while Instant::now() < end {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if candidate_sent && !pair_started && approval.try_recv().is_ok() {
            let mut params = vec![1, 0];
            params.extend(discovery.address.ok_or(Error::Malformed)?);
            params.extend([discovery.auth, if discovery.kind == 1 { 20 } else { 10 }]);
            // Stop discovery before authentication; retained notifications are processed below.
            s.write_reg(0xc0, &[0, 2])?;
            s.write_reg(0x2c1, &params)?;
            pair_started = true;
            let _ = events.send(Event::Status(
                "Authenticating the selected device. Follow any challenge below.".into(),
            ));
        }
        let Some(p) = s.notification()? else { continue };
        if f == Family::Unifying {
            if p[2] == 0x41 && (1..=6).contains(&p[1]) {
                unifying_slot = Some(p[1]);
            }
            if p[1] == 0xff && p[2] == 0x4a {
                if p[4] != 0 {
                    return Err(Error::Io(format!(
                        "Unifying pairing failed (0x{:02X}).",
                        p[4]
                    )));
                }
                if p[3] & 1 == 0 {
                    return Ok(unifying_slot);
                }
            }
        } else if p[1] == 0xff {
            match p[2] {
                0x4f if !candidate_sent => {
                    discovery.accept(&p)?;
                    if discovery.ready() {
                        candidate_sent = true;
                        let _ = events
                            .send(Event::Candidate(discovery.name.clone().unwrap_or_default()));
                    }
                }
                0x4d if pair_started => {
                    let _ = events.send(Event::Challenge(challenge(
                        discovery.auth,
                        p.get(4..10).ok_or(Error::Malformed)?,
                    )?));
                }
                0x53 | 0x54 if p[4] != 0 => {
                    return Err(Error::Io(format!("Bolt pairing failed (0x{:02X}).", p[4])));
                }
                0x54 if p[3] == 2 && pair_started => {
                    let slot = *p.get(11).ok_or(Error::Malformed)?;
                    if !(1..=6).contains(&slot) {
                        return Err(Error::Malformed);
                    }
                    return Ok(Some(slot));
                }
                _ => {}
            }
        }
    }
    Err(Error::Io(
        "Pairing timed out. Check the device's receiver logo and try again.".into(),
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bolt_challenge_preserves_leading_zeroes() {
        assert!(challenge(1, b"001234").unwrap().contains("001234"));
        assert!(challenge(0, b"000001").unwrap().contains("Left > Right"));
        assert!(challenge(0, b"999999").is_err());
        assert!(challenge(1, b"oops!!").is_err());
    }
    #[test]
    fn discovery_does_not_mix_devices() {
        let mut d = Discovery::default();
        let mut p = vec![0; 20];
        p[3] = 1;
        p[5] = 0;
        p[10..16].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        d.accept(&p).unwrap();
        assert!(!d.ready());
        p[3] = 2;
        p[5] = 1;
        p[6] = 3;
        p[7..10].copy_from_slice(b"MX3");
        d.accept(&p).unwrap();
        assert!(!d.ready());
        p[3] = 1;
        d.accept(&p).unwrap();
        assert!(d.ready());
        p[6] = 99;
        assert_eq!(d.accept(&p), Err(Error::Malformed));
    }
    use std::{
        cell::{Cell, RefCell},
        collections::VecDeque,
        sync::mpsc,
    };
    struct SimulatedReceiver {
        queue: RefCell<VecDeque<Vec<u8>>>,
        writes: RefCell<Vec<Vec<u8>>>,
        notifications: RefCell<VecDeque<Vec<u8>>>,
        paired: Cell<bool>,
        persist: bool,
    }
    impl SimulatedReceiver {
        fn new(notes: Vec<Vec<u8>>, persist: bool) -> Self {
            Self {
                queue: RefCell::new(VecDeque::new()),
                writes: RefCell::new(vec![]),
                notifications: RefCell::new(notes.into()),
                paired: Cell::new(false),
                persist,
            }
        }
    }
    impl Transport for SimulatedReceiver {
        fn write(&self, p: &[u8]) -> Result<()> {
            self.writes.borrow_mut().push(p.to_vec());
            let request = u16::from_be_bytes([p[2], p[3]]);
            let mut reply = vec![0; 20];
            reply[..4].copy_from_slice(&[0x11, 0xff, p[2], p[3]]);
            match request {
                0x83b5 => {
                    reply[4] = p[4];
                    match p[4] {
                        3 => reply[10] = 6,
                        0x20 | 0x51 if self.paired.get() => {
                            reply[6] = 0x12;
                            reply[7] = 0x34;
                            reply[8] = 0x56;
                        }
                        0x40 => {
                            reply[5] = 3;
                            reply[6..9].copy_from_slice(b"MX3");
                        }
                        0x61 => {
                            reply[6] = 3;
                            reply[7..10].copy_from_slice(b"MX3");
                        }
                        _ => {
                            self.queue
                                .borrow_mut()
                                .push_front(vec![0x10, 0xff, 0x8f, p[2], p[3], 2, 0]);
                            return Ok(());
                        }
                    }
                }
                0x8102 => reply[5] = u8::from(self.paired.get()),
                0x8100 => reply[4..7].copy_from_slice(&[0, 2, 4]),
                _ => {}
            }
            self.queue.borrow_mut().push_front(reply);
            Ok(())
        }
        fn read(&self, _: i32) -> Result<Option<Vec<u8>>> {
            if let Some(p) = self.queue.borrow_mut().pop_front() {
                return Ok(Some(p));
            }
            let next = self.notifications.borrow_mut().pop_front();
            if next
                .as_ref()
                .is_some_and(|p| p[2] == 0x54 && p[3] == 2 || p[2] == 0x4a && p[3] == 0)
                && self.persist
            {
                self.paired.set(true)
            }
            Ok(next)
        }
    }
    #[test]
    fn cancellation_closes_both_bolt_locks_and_restores_flags() {
        let mut s = Session::new(SimulatedReceiver::new(vec![], false));
        let (tx, _) = mpsc::channel();
        let (_, approval) = mpsc::channel();
        assert!(matches!(
            run_session(&mut s, Family::Bolt, &tx, &approval, &AtomicBool::new(true)),
            Err(Error::Cancelled)
        ));
        let writes = s.io.writes.borrow();
        assert!(writes.iter().any(|p| p[2..6] == [0x80, 0xc0, 0, 2]));
        assert!(writes.iter().any(|p| p[2..5] == [0x82, 0xc1, 2]));
        assert_eq!(&writes.last().unwrap()[2..7], &[0x80, 0, 0, 2, 4]);
    }
    #[test]
    fn unifying_success_requires_persistent_pairing_table_readback() {
        let notes = vec![
            vec![0x10, 1, 0x41, 0, 0, 0, 0],
            vec![0x10, 0xff, 0x4a, 0, 0, 0, 0],
        ];
        let (tx, _) = mpsc::channel();
        let (_, approval) = mpsc::channel();
        let mut s = Session::new(SimulatedReceiver::new(notes.clone(), true));
        let result = run_session(
            &mut s,
            Family::Unifying,
            &tx,
            &approval,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result.devices[0].name, "MX3");
        let mut s = Session::new(SimulatedReceiver::new(notes, false));
        assert!(
            run_session(
                &mut s,
                Family::Unifying,
                &tx,
                &approval,
                &AtomicBool::new(false)
            )
            .is_err()
        );
    }
    #[test]
    fn bolt_discovers_approved_device_authenticates_and_reads_back() {
        let mut info = vec![0; 20];
        info[..4].copy_from_slice(&[0x11, 0xff, 0x4f, 1]);
        info[7] = 1;
        info[10..16].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        info[18] = 1;
        let mut name = vec![0; 20];
        name[..7].copy_from_slice(&[0x11, 0xff, 0x4f, 1, 0, 1, 3]);
        name[7..10].copy_from_slice(b"MX3");
        let mut pass = vec![0; 20];
        pass[..4].copy_from_slice(&[0x11, 0xff, 0x4d, 0]);
        pass[4..10].copy_from_slice(b"001234");
        let mut done = vec![0; 20];
        done[..4].copy_from_slice(&[0x11, 0xff, 0x54, 2]);
        done[11] = 1;
        let mut s = Session::new(SimulatedReceiver::new(vec![info, name, pass, done], true));
        let (tx, events) = mpsc::channel();
        let (approve, approval) = mpsc::channel();
        approve.send(()).unwrap();
        let result = run_session(
            &mut s,
            Family::Bolt,
            &tx,
            &approval,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result.devices.len(), 1);
        let events: Vec<_> = events.try_iter().collect();
        assert!(
            events
                .iter()
                .any(|e| matches!(e,Event::Candidate(n) if n=="MX3"))
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e,Event::Challenge(n) if n.contains("001234")))
        );
        assert!(
            s.io.writes
                .borrow()
                .iter()
                .any(|p| p.get(2..14)
                    == Some([0x82, 0xc1, 1, 0, 1, 2, 3, 4, 5, 6, 1, 20].as_slice()))
        );
    }
}
