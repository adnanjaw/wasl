use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::io::AsRawFd;

use wasl_hidpp::profiles::RemapAction;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const SYN_REPORT: u16 = 0x00;

// Linux <linux/uinput.h> ioctls
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

#[repr(C)]
struct InputEvent {
    time: libc::timeval,
    type_: u16,
    code: u16,
    value: i32,
}

#[repr(C)]
struct UinputUserDev {
    name: [u8; 80],
    id_bustype: u16,
    id_vendor: u16,
    id_product: u16,
    id_version: u16,
    ff_effects_max: u32,
    absmax: [i32; 64],
    absmin: [i32; 64],
    absfuzz: [i32; 64],
    absflat: [i32; 64],
}

pub struct VirtualInput {
    file: File,
}

impl VirtualInput {
    pub fn open() -> std::io::Result<Self> {
        let file = OpenOptions::new().write(true).open("/dev/uinput")?;
        let fd = file.as_raw_fd();

        unsafe {
            libc::ioctl(fd, UI_SET_EVBIT, EV_KEY as libc::c_int);
            for code in 1..=255 {
                libc::ioctl(fd, UI_SET_KEYBIT, code as libc::c_int);
            }
            for code in [0x110, 0x111, 0x112, 0x113, 0x114] {
                libc::ioctl(fd, UI_SET_KEYBIT, code as libc::c_int);
            }

            let mut dev: UinputUserDev = std::mem::zeroed();
            let label = b"Wasl Virtual Input";
            dev.name[..label.len()].copy_from_slice(label);
            dev.id_bustype = 0x03; // BUS_USB
            dev.id_vendor = 0x046D;
            dev.id_product = 0xFFFF;
            dev.id_version = 1;

            let dev_bytes = std::slice::from_raw_parts(
                (&dev as *const UinputUserDev).cast::<u8>(),
                std::mem::size_of::<UinputUserDev>(),
            );
            (&file).write_all(dev_bytes)?;
            libc::ioctl(fd, UI_DEV_CREATE);
        }

        Ok(Self { file })
    }

    fn emit(&mut self, type_: u16, code: u16, value: i32) -> std::io::Result<()> {
        let ev = InputEvent {
            time: libc::timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            type_,
            code,
            value,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&ev as *const InputEvent).cast::<u8>(),
                std::mem::size_of::<InputEvent>(),
            )
        };
        self.file.write_all(bytes)
    }

    pub fn send_combo(&mut self, keys: &[String]) -> std::io::Result<()> {
        let codes: Vec<u16> = keys.iter().filter_map(|k| key_name_to_code(k)).collect();
        if codes.is_empty() {
            return Ok(());
        }
        for &c in &codes {
            self.emit(EV_KEY, c, 1)?;
        }
        self.emit(EV_SYN, SYN_REPORT, 0)?;
        for &c in codes.iter().rev() {
            self.emit(EV_KEY, c, 0)?;
        }
        self.emit(EV_SYN, SYN_REPORT, 0)?;
        Ok(())
    }

    pub fn execute_action(&mut self, action: &RemapAction) {
        match action {
            // Scroll is only offered for keyboards and mice of any brand: their helper scrolls
            RemapAction::Default | RemapAction::Disabled | RemapAction::Scroll { .. } => {}
            RemapAction::KeyCombo { keys } => {
                let _ = self.send_combo(keys);
            }
            RemapAction::Command { cmd } => run_command(cmd),
        }
    }
}

/// Start a shell command without waiting for it.
pub fn run_command(cmd: &str) {
    match std::process::Command::new("sh").arg("-c").arg(cmd).spawn() {
        Ok(mut child) => {
            // Collect the exit status, otherwise every command leaves a zombie process
            std::thread::spawn(move || child.wait());
        }
        Err(e) => eprintln!("cannot run `{cmd}`: {e}"),
    }
}

impl Drop for VirtualInput {
    fn drop(&mut self) {
        unsafe {
            libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

pub fn key_name_to_code(name: &str) -> Option<u16> {
    match name.trim().to_ascii_lowercase().as_str() {
        "esc" | "escape" => Some(1),
        "tab" => Some(15),
        "enter" | "return" => Some(28),
        "ctrl" | "lctrl" => Some(29),
        "shift" | "lshift" => Some(42),
        "alt" | "lalt" => Some(56),
        "space" => Some(57),
        "super" | "meta" | "win" => Some(125),
        "a" => Some(30),
        "b" => Some(48),
        "c" => Some(46),
        "d" => Some(32),
        "e" => Some(18),
        "f" => Some(33),
        "g" => Some(34),
        "h" => Some(35),
        "i" => Some(23),
        "j" => Some(36),
        "k" => Some(37),
        "l" => Some(38),
        "m" => Some(50),
        "n" => Some(49),
        "o" => Some(24),
        "p" => Some(25),
        "q" => Some(16),
        "r" => Some(19),
        "s" => Some(31),
        "t" => Some(20),
        "u" => Some(22),
        "v" => Some(47),
        "w" => Some(17),
        "x" => Some(45),
        "y" => Some(21),
        "z" => Some(44),
        "up" => Some(103),
        "left" => Some(105),
        "right" => Some(106),
        "down" => Some(108),
        "mute" => Some(113),
        "volumedown" => Some(114),
        "volumeup" => Some(115),
        "nextsong" | "next" => Some(163),
        "playpause" => Some(164),
        "previoussong" | "prev" => Some(165),
        "print" | "sysrq" => Some(99),
        "brightnessdown" => Some(224),
        "brightnessup" => Some(225),
        "back" => Some(158),
        "forward" => Some(159),
        _ => None,
    }
}
