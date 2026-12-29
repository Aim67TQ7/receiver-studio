mod pairing;
mod protocol;
mod receiver;
use eframe::egui::{self, Color32, RichText};
use receiver::{Family, Inventory, Receiver};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver as Inbox, Sender},
    },
    thread,
    time::Duration,
};

enum Message {
    Scan(Result<Vec<Receiver>, String>),
    Inspect(Result<Inventory, String>),
    Pair(pairing::Event),
}
struct Studio {
    receivers: Vec<Receiver>,
    selected: Option<usize>,
    inventory: Option<Inventory>,
    tx: Sender<Message>,
    rx: Inbox<Message>,
    busy: bool,
    pairing: bool,
    status: String,
    error: Option<String>,
    candidate: Option<String>,
    challenge: Option<String>,
    approval: Option<Sender<()>>,
    cancel: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Studio {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(12., 12.);
        style.spacing.button_padding = egui::vec2(16., 10.);
        cc.egui_ctx.set_style(style);
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            receivers: vec![],
            selected: None,
            inventory: None,
            tx,
            rx,
            busy: false,
            pairing: false,
            status: "".into(),
            error: None,
            candidate: None,
            challenge: None,
            approval: None,
            cancel: Arc::new(AtomicBool::new(false)),
            worker: None,
        };
        app.scan();
        app
    }
    fn scan(&mut self) {
        self.busy = true;
        self.status = "Scanning Logitech USB HID interfaces…".into();
        self.error = None;
        self.inventory = None;
        self.selected = None;
        let tx = self.tx.clone();
        self.worker = Some(thread::spawn(move || {
            let _ = tx.send(Message::Scan(
                receiver::enumerate().map_err(|e| e.to_string()),
            ));
        }));
    }
    fn inspect(&mut self, index: usize) {
        self.selected = Some(index);
        self.inventory = None;
        self.error = None;
        let r = self.receivers[index].clone();
        if r.family == Family::Other {
            self.status="This HID device is not on the native receiver allowlist. Use Logitech's model-specific pairing tool.".into();
            return;
        }
        self.busy = true;
        self.status = "Reading the receiver's pairing table…".into();
        let tx = self.tx.clone();
        self.worker = Some(thread::spawn(move || {
            let result = receiver::open(&r).and_then(|mut s| receiver::inventory(&mut s, r.family));
            let _ = tx.send(Message::Inspect(result.map_err(|e| e.to_string())));
        }));
    }
    fn start(&mut self) {
        let Some(index) = self.selected else { return };
        self.busy = true;
        self.pairing = true;
        self.error = None;
        self.challenge = None;
        self.candidate = None;
        self.cancel = Arc::new(AtomicBool::new(false));
        let (approve, approval) = mpsc::channel();
        self.approval = Some(approve);
        let (events, inbox) = mpsc::channel();
        let tx = self.tx.clone();
        // The relay only forwards events; all HID work runs serially on one thread.
        thread::spawn(move || {
            for event in inbox {
                if tx.send(Message::Pair(event)).is_err() {
                    break;
                }
            }
        });
        let r = self.receivers[index].clone();
        let cancel = self.cancel.clone();
        self.worker = Some(thread::spawn(move || {
            pairing::run(r, events, approval, cancel)
        }));
    }
    fn receive(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Scan(result) => {
                    self.busy = false;
                    match result {
                        Ok(receivers) => {
                            self.receivers = receivers;
                            self.status = format!(
                                "{} Logitech HID interface(s) found. Select a receiver to inspect it.",
                                self.receivers.len()
                            );
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                Message::Inspect(result) => {
                    self.busy = false;
                    match result {
                        Ok(i) => {
                            self.status="Receiver read complete. Paired does not necessarily mean powered on.".into();
                            self.inventory = Some(i)
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                Message::Pair(event) => {
                    match event {
                        pairing::Event::Status(s) => self.status = s,
                        pairing::Event::Candidate(s) => self.candidate = Some(s),
                        pairing::Event::Challenge(s) => {
                            self.candidate = None;
                            self.challenge = Some(s)
                        }
                        pairing::Event::Finished(result) => {
                            self.busy = false;
                            self.pairing = false;
                            self.candidate = None;
                            self.challenge = None;
                            self.approval = None;
                            match result {
                                Ok(i) => self.inventory = Some(i),
                                Err(e) => {
                                    self.error = Some(e);
                                    self.inventory = None;
                                    self.status="Pairing stopped. Refresh the receiver before another attempt.".into();
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    fn open(&mut self, target: &str) {
        if let Err(e) = std::process::Command::new("/usr/bin/open")
            .arg(target)
            .spawn()
        {
            self.error = Some(format!("Could not open settings/link: {e}"));
        }
    }
}
impl Drop for Studio {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        ctx.request_repaint_after(Duration::from_millis(100));
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(10.);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.heading("Receiver Studio");
                    ui.label("Pair your Logitech devices with a compatible dongle.");
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!self.busy, egui::Button::new("Refresh USB"))
                        .clicked()
                    {
                        self.scan();
                    }
                });
            });
            ui.add_space(10.);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                if self.busy {
                    ui.spinner();
                }
                ui.label(&self.status);
            });
            if let Some(error) = &self.error {
                ui.colored_label(Color32::from_rgb(255, 160, 130), error);
            }
            ui.add_space(8.);
        });
        egui::SidePanel::left("receivers")
            .default_width(260.)
            .show(ctx, |ui| {
                ui.add_space(14.);
                ui.label(
                    RichText::new("USB RECEIVERS")
                        .strong()
                        .color(Color32::from_rgb(112, 206, 195)),
                );
                ui.separator();
                if self.receivers.is_empty() {
                    ui.label("Connect a Logitech USB receiver, then click Refresh USB.");
                    ui.small("Bluetooth-only devices appear in macOS Bluetooth settings.");
                }
                let mut clicked = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (i, r) in self.receivers.iter().enumerate() {
                        let title = format!(
                            "{}\n{} · 046D:{:04X}\nInterface {}",
                            r.name,
                            r.family.label(),
                            r.pid,
                            i + 1
                        );
                        if ui
                            .add_enabled(
                                !self.busy,
                                egui::Button::new(title)
                                    .selected(self.selected == Some(i))
                                    .min_size(egui::vec2(230., 80.)),
                            )
                            .clicked()
                        {
                            clicked = Some(i);
                        }
                    }
                });
                if let Some(i) = clicked {
                    self.inspect(i);
                }
            });
        egui::CentralPanel::default().show(ctx,|ui| {
            ui.add_space(14.);
            egui::ScrollArea::vertical().show(ui,|ui| {
                if let Some(i)=self.selected {
                    let r=self.receivers[i].clone();
                    ui.heading(r.family.label());ui.label(&r.name);
                    ui.collapsing("Receiver identity",|ui| {ui.monospace(format!("USB 046D:{:04X}\n{}",r.pid,r.path.to_string_lossy()));});
                    ui.separator();ui.label(RichText::new("Paired devices").size(18.).strong());
                    if let Some(inv)=&self.inventory {
                        ui.label(format!("{} of {} slots occupied",inv.devices.len(),inv.capacity));
                        if inv.devices.is_empty(){ui.label("No devices are stored on this receiver.");}
                        for d in &inv.devices {
                            egui::Frame::group(ui.style()).show(ui,|ui| {ui.horizontal(|ui|{ui.monospace(format!("{:02}",d.slot));ui.label(RichText::new(&d.name).strong());ui.label("Stored pairing");});});
                        }
                    } else {ui.label("Pairing table has not been read successfully.");}
                    ui.add_space(12.);
                    let enabled=!self.busy && r.family!=Family::Other && self.inventory.as_ref().is_some_and(|inv|inv.devices.len()<usize::from(inv.capacity));
                    ui.horizontal(|ui| {
                        if ui.add_enabled(enabled,egui::Button::new("Pair a device").fill(Color32::from_rgb(30,115,105))).clicked(){self.start();}
                        if ui.add_enabled(self.pairing,egui::Button::new("Cancel pairing")).clicked(){self.cancel.store(true,Ordering::Relaxed);self.status="Cancelling and closing pairing mode…".into();}
                        if ui.add_enabled(!self.busy,egui::Button::new("Read receiver")).clicked(){self.inspect(i);}
                    });
                    if let Some(name)=self.candidate.clone() {
                        ui.add_space(16.);egui::Frame::group(ui.style()).show(ui,|ui| {
                            ui.heading(format!("Found: {name}"));ui.label("Confirm this is the device you put into pairing mode.");
                            if ui.button("Pair this device").clicked(){if let Some(tx)=&self.approval{let _=tx.send(());}self.candidate=None;}
                        });
                    }
                    if let Some(challenge)=&self.challenge {ui.add_space(16.);ui.colored_label(Color32::from_rgb(119,225,201),RichText::new(challenge).size(20.));}
                } else {
                    ui.heading("One place for your receivers");ui.label("Choose a USB receiver on the left to see its stored devices and pair another one.");
                }
                ui.add_space(24.);ui.separator();ui.heading("Choose the matching connection");
                ui.label("Unifying: orange Unifying logo on both device and receiver.\nLogi Bolt: Bolt logo on both device and receiver.\nBluetooth: pair through macOS, without a Logitech receiver.");
                ui.label("The hardware must support the receiver family. Nano and Lightspeed pairing is model-specific and is disabled in this version.");
                ui.add_space(8.);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Bluetooth settings").clicked(){self.open("x-apple.systempreferences:com.apple.BluetoothSettings");}
                    if ui.button("Input Monitoring").clicked(){self.open("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent");}
                    if ui.button("Logitech pairing help").clicked(){self.open("https://support.logi.com/hc/en-us/articles/1500007354982");}
                });
                ui.small("Native pairing is experimental until tested with your physical receivers. A successful USB command alone is never shown as a completed pairing.");
            });
        });
    }
}
fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args().collect();
    if args.iter().any(|a| a == "--diagnose") {
        match receiver::enumerate() {
            Ok(rs) => {
                for r in &rs {
                    println!(
                        "{} | {} | 046D:{:04X} | {}",
                        r.name,
                        r.family.label(),
                        r.pid,
                        r.path.to_string_lossy()
                    );
                }
                println!(
                    "{} Logitech vendor HID interface(s). Read-only scan; no pairing commands sent.",
                    rs.len()
                );
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
        return Ok(());
    }
    eframe::run_native(
        "Receiver Studio",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1020., 740.])
                .with_min_inner_size([820., 600.]),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(Studio::new(cc)))),
    )
}
