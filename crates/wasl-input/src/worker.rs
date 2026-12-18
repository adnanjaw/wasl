//! One remapped device: grabbed, so the desktop no longer reads it, and passed on through a
//! virtual copy with the remaps applied. If this process ends, the kernel releases the grab.

use std::io;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use evdev::uinput::VirtualDevice;
use evdev::{AbsInfo, AttributeSet, Device, EventType, InputEvent, KeyCode, RelativeAxisCode, UinputAbsSetup};
use tokio::sync::{mpsc::UnboundedSender, oneshot};

use crate::devices::{InputDevice, OWN_PREFIX};
use crate::remap::{self, HeldScrolls, Out, Remaps};

/// Wait at most this long for keys to be released before grabbing: a key held while grabbing
/// would stay pressed for the desktop.
const RELEASE_WAIT: Duration = Duration::from_secs(3);
const POLL_MS: i32 = 500;

/// Who asked for the next key press, for "press the key you want to change".
pub type CaptureSlot = Arc<Mutex<Option<oneshot::Sender<u16>>>>;

pub struct Worker {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    pub capture: CaptureSlot,
}

impl Worker {
    pub fn spawn(device: &InputDevice, remaps: Remaps, signals: UnboundedSender<(String, u16)>) -> io::Result<Self> {
        let mut source = Device::open(&device.path)?;
        let virtual_device = copy_of(&source, &remaps)?;
        wait_for_release(&source);
        source.grab()?;
        source.set_nonblocking(true)?;

        let stop = Arc::new(AtomicBool::new(false));
        let capture: CaptureSlot = Arc::default();
        let thread = std::thread::spawn({
            let (stop, capture, id) = (Arc::clone(&stop), Arc::clone(&capture), device.id.clone());
            move || run(source, virtual_device, &remaps, &signals, &id, &stop, &capture)
        });
        eprintln!("remapping {}", device.name);
        Ok(Self { stop, thread, capture })
    }

    pub fn is_running(&self) -> bool {
        !self.thread.is_finished()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // The thread ends within POLL_MS, closing the device: that releases the grab
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A virtual device that can send everything the real one can, and what the remaps send: a
/// trackball without a wheel gets one when a button scrolls.
fn copy_of(source: &Device, remaps: &Remaps) -> io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for key in source.supported_keys().into_iter().flat_map(|k| k.iter()) {
        keys.insert(key);
    }
    // Any ordinary key can be the target of a remap
    for code in (1..=255).chain(remap::output_codes(remaps)) {
        keys.insert(KeyCode::new(code));
    }
    let name = format!("{OWN_PREFIX}{}", source.name().unwrap_or("device"));
    let name: String = name.chars().take(79).collect();
    let mut builder = VirtualDevice::builder()?
        .name(&name)
        .input_id(source.input_id())
        .with_properties(source.properties())?
        .with_keys(&keys)?;
    let mut axes = AttributeSet::<RelativeAxisCode>::new();
    for axis in source.supported_relative_axes().into_iter().flat_map(|a| a.iter()) {
        axes.insert(axis);
    }
    // Not the smooth wheel too: the desktop would then ignore the notches of a real wheel that
    // has none. Smooth turns the remaps send are dropped on a device without it.
    if remap::scrolls(remaps) {
        axes.insert(RelativeAxisCode::REL_WHEEL);
    }
    if axes.iter().next().is_some() {
        builder = builder.with_relative_axes(&axes)?;
    }
    if let Some(axes) = source.supported_absolute_axes() {
        let state = source.get_abs_state()?;
        for axis in axes.iter() {
            let i = state[axis.0 as usize];
            let info = AbsInfo::new(i.value, i.minimum, i.maximum, i.fuzz, i.flat, i.resolution);
            builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, info))?;
        }
    }
    if let Some(misc) = source.misc_properties() {
        builder = builder.with_msc(misc)?;
    }
    builder.build()
}

fn wait_for_release(source: &Device) {
    let start = Instant::now();
    while start.elapsed() < RELEASE_WAIT {
        if source.get_key_state().map_or(true, |held| held.iter().next().is_none()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `Ok(false)` after a quiet `timeout`, `Err` once the device is gone.
fn wait_readable(fd: i32, timeout_ms: i32) -> io::Result<bool> {
    let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    match unsafe { libc::poll(&mut pfd, 1, timeout_ms) } {
        rc if rc < 0 => {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(e) }
        }
        0 => Ok(false),
        _ if pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 => Err(io::ErrorKind::NotConnected.into()),
        _ => Ok(true),
    }
}

fn run(
    mut source: Device,
    mut out: VirtualDevice,
    remaps: &Remaps,
    signals: &UnboundedSender<(String, u16)>,
    id: &str,
    stop: &AtomicBool,
    capture: &CaptureSlot,
) {
    let fd = source.as_raw_fd();
    let mut frame: Vec<(u16, u16, i32)> = Vec::new();
    let mut held = HeldScrolls::default();
    while !stop.load(Ordering::Relaxed) {
        // A held scroll button wakes us when it is to scroll again
        let wait = held.wait(Instant::now()).map_or(POLL_MS, |d| d.as_millis().min(POLL_MS as u128) as i32);
        let readable = match wait_readable(fd, wait) {
            Ok(readable) => readable,
            Err(_) => break,
        };
        let scrolls: Vec<InputEvent> = held.due(Instant::now()).into_iter().filter_map(event_of).collect();
        if !scrolls.is_empty() && out.emit(&scrolls).is_err() {
            return;
        }
        if !readable {
            continue;
        }
        let events: Vec<InputEvent> = match source.fetch_events() {
            Ok(events) => events.collect(),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(_) => break,
        };
        for event in events {
            if event.event_type() != EventType::SYNCHRONIZATION {
                frame.push((event.event_type().0, event.code(), event.value()));
                continue;
            }
            if event.code() != 0 {
                continue; // only SYN_REPORT ends a frame
            }
            let frame = std::mem::take(&mut frame);
            if captured(capture, &frame) {
                continue;
            }
            held.update(remaps, &frame, Instant::now());
            let mut batch = Vec::new();
            for o in remap::translate_frame(remaps, &frame) {
                match o {
                    Out::Event { type_, code, value } => batch.push(InputEvent::new(type_, code, value)),
                    Out::Signal(code) => {
                        let _ = signals.send((id.to_string(), code));
                    }
                }
            }
            if !batch.is_empty() && out.emit(&batch).is_err() {
                return;
            }
        }
    }
}

fn event_of(out: Out) -> Option<InputEvent> {
    match out {
        Out::Event { type_, code, value } => Some(InputEvent::new(type_, code, value)),
        Out::Signal(_) => None,
    }
}

/// While someone waits for a key, the first key press goes to them instead of the desktop.
fn captured(capture: &CaptureSlot, frame: &[(u16, u16, i32)]) -> bool {
    let Some(&(_, code, _)) = frame.iter().find(|&&(t, _, v)| t == remap::EV_KEY && v == 1) else {
        return false;
    };
    let Some(waiting) = capture.lock().unwrap().take() else {
        return false;
    };
    let _ = waiting.send(code);
    true
}

/// The next key pressed on a device that is not grabbed. The press also reaches the desktop.
pub fn capture_once(device: &InputDevice, timeout: Duration) -> io::Result<Option<u16>> {
    let mut source = Device::open(&device.path)?;
    source.set_nonblocking(true)?;
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if !wait_readable(source.as_raw_fd(), POLL_MS)? {
            continue;
        }
        let events = match source.fetch_events() {
            Ok(events) => events.collect::<Vec<_>>(),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e),
        };
        if let Some(e) = events.iter().find(|e| e.event_type() == EventType::KEY && e.value() == 1) {
            return Ok(Some(e.code()));
        }
    }
    Ok(None)
}
