// Win32 serial port layer for CW Inject by W1VE.
//
// Ports are opened with only Win32 calls (no extra crates):
//   radio  : 115200 8N1, DTR and RTS under app control
//   CAT app: 115200 8N1, no handshake
//   CW key : 115200 8N1, read only; the peer's RTS shows as CTS, its DTR as DSR
//
// The app relays CAT bytes both ways, and copies the key peer's DTR/RTS to the
// DTR/RTS lines of the radio port.

#![allow(non_snake_case, dead_code)]

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

type HANDLE = *mut c_void;
type HDC = *mut c_void;
type HGDIOBJ = *mut c_void;
type HBITMAP = *mut c_void;
type HFONT = *mut c_void;
type HKEY = *mut c_void;

use std::ffi::c_void as CVoid;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;
const PURGE_RXCLEAR: u32 = 0x0008;
const PURGE_TXCLEAR: u32 = 0x0004;
const MS_CTS_ON: u32 = 0x0010;
const MS_DSR_ON: u32 = 0x0020;
const SETRTS: u32 = 3;
const CLRRTS: u32 = 4;
const SETDTR: u32 = 5;
const CLRDTR: u32 = 6;

const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const EV_CTS: u32 = 0x0008;
const EV_DSR: u32 = 0x0010;
const ERROR_IO_PENDING: u32 = 997;
const ERROR_OPERATION_ABORTED: u32 = 995;
const WAIT_TIMEOUT: u32 = 258;
const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
const KEY_WAIT_MS: u32 = 200;

const DTR_DISABLE: u32 = 0;
const DTR_ENABLE: u32 = 1;
const RTS_DISABLE: u32 = 0;
const RTS_ENABLE: u32 = 1;

const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002u32 as isize as HKEY;
const KEY_READ: u32 = 0x0002_0019;
const REG_SZ: u32 = 1;

const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x0000_1000;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x0000_0200;

#[repr(C)]
#[derive(Clone, Copy)]
struct Dcb {
    dcblength: u32,
    baudrate: u32,
    flags: u32,
    wreserved: u16,
    xonlim: u16,
    xofflim: u16,
    byte_size: u8,
    parity: u8,
    stop_bits: u8,
    xon_char: u8,
    xoff_char: u8,
    error_char: u8,
    eof_char: u8,
    evt_char: u8,
    ev_flags: u16,
}

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: HANDLE,
}

#[repr(C)]
struct CommTimeouts {
    read_interval_timeout: u32,
    read_total_multiplier: u32,
    read_total_constant: u32,
    write_total_multiplier: u32,
    write_total_constant: u32,
}

#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels: i32,
    y_pels: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 3],
}

#[repr(C)]
struct SizeOf {
    cx: i32,
    cy: i32,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: HANDLE,
    ) -> HANDLE;
    fn ReadFile(f: HANDLE, buf: *mut u8, len: u32, read: *mut u32, ov: *mut c_void) -> i32;
    fn WriteFile(f: HANDLE, buf: *const u8, len: u32, written: *mut u32, ov: *mut c_void) -> i32;
    fn CloseHandle(o: HANDLE) -> i32;
    fn GetCommState(f: HANDLE, dcb: *mut Dcb) -> i32;
    fn SetCommState(f: HANDLE, dcb: *const Dcb) -> i32;
    fn BuildCommDCBW(def: *const u16, dcb: *mut Dcb) -> i32;
    fn SetCommTimeouts(f: HANDLE, t: *const CommTimeouts) -> i32;
    fn SetupComm(f: HANDLE, in_size: u32, out_size: u32) -> i32;
    fn PurgeComm(f: HANDLE, flags: u32) -> i32;
    fn GetCommModemStatus(f: HANDLE, status: *mut u32) -> i32;
    fn EscapeCommFunction(f: HANDLE, func: u32) -> i32;
    fn GetLastError() -> u32;
    fn FormatMessageW(
        flags: u32,
        source: *const c_void,
        id: u32,
        lang: u32,
        buf: *mut u16,
        size: u32,
        args: *const c_void,
    ) -> u32;
    fn RegOpenKeyExW(key: HKEY, sub: *const u16, opts: u32, access: u32, out: *mut HKEY) -> i32;
    fn RegEnumValueW(
        key: HKEY,
        index: u32,
        name: *mut u16,
        name_len: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        data_len: *mut u32,
    ) -> i32;
    fn RegCloseKey(key: HKEY) -> i32;
    fn GetLocalTime(t: *mut SystemTime);
    fn CreateMutexW(attrs: *mut c_void, owner: i32, name: *const u16) -> HANDLE;
    fn SetCommMask(f: HANDLE, mask: u32) -> i32;
    fn WaitCommEvent(f: HANDLE, mask: *mut u32, ov: *mut Overlapped) -> i32;
    fn GetOverlappedResult(f: HANDLE, ov: *mut Overlapped, done: *mut u32, wait: i32) -> i32;
    fn CreateEventW(attrs: *mut c_void, manual: i32, initial: i32, name: *const u16) -> HANDLE;
    fn ResetEvent(h: HANDLE) -> i32;
    fn CancelIoEx(f: HANDLE, ov: *mut Overlapped) -> i32;
    fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32;
    fn GetCurrentThread() -> HANDLE;
    fn SetThreadPriority(h: HANDLE, p: i32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut c_void,
        op: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> *mut c_void;
}

#[link(name = "winmm")]
extern "system" {
    /// Raise the timer rate to 1 ms. Windows sleeps in 15.6 ms steps by default.
    fn timeBeginPeriod(period: u32) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn GetDC(hwnd: *mut c_void) -> HDC;
    fn ReleaseDC(hwnd: *mut c_void, dc: HDC) -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
    fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
    fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: HDC) -> HDC;
    fn DeleteDC(dc: HDC) -> i32;
    fn CreateDIBSection(
        dc: HDC,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut CVoid,
        section: HANDLE,
        offset: u32,
    ) -> HBITMAP;
    fn SelectObject(dc: HDC, obj: HGDIOBJ) -> HGDIOBJ;
    fn DeleteObject(obj: HGDIOBJ) -> i32;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_family: u32,
        face: *const u16,
    ) -> HFONT;
    fn SetBkMode(dc: HDC, mode: i32) -> i32;
    fn SetTextColor(dc: HDC, color: u32) -> u32;
    fn TextOutW(dc: HDC, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn GetTextExtentPoint32W(dc: HDC, text: *const u16, count: i32, size: *mut SizeOf) -> i32;
}

// --------------------------------------------------------------- small helpers

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn err_text(code: u32) -> String {
    if code == 0 {
        return "timeout".to_string();
    }
    let mut buf = [0u16; 512];
    let n = FormatMessageW(
        FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
        null(),
        code,
        0,
        buf.as_mut_ptr(),
        buf.len() as u32,
        null(),
    );
    if n == 0 {
        return format!("error {}", code);
    }
    let s: String = String::from_utf16_lossy(&buf[..n as usize]);
    let s = s.trim().replace(['\r', '\n'], "");
    format!("{} ({})", s, code)
}

pub fn timestamp() -> String {
    unsafe {
        let mut t: SystemTime = zeroed();
        GetLocalTime(&mut t);
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            t.hour, t.minute, t.second, t.milliseconds
        )
    }
}

/// A log sink. The app sends each line to the log box in the window.
pub type LogFn = Arc<dyn Fn(String) + Send + Sync>;

/// Called with true when the key is made, and with false when it is released.
pub type KeyFn = Arc<dyn Fn(bool) + Send + Sync>;

fn say(log: &LogFn, text: &str) {
    log(format!("[{}] {}", timestamp(), text));
}

// --------------------------------------------------------------------- ports

#[derive(Clone, Copy)]
struct Port(HANDLE);

unsafe impl Send for Port {}
unsafe impl Sync for Port {}

fn port_num(name: &str) -> Option<u32> {
    name.strip_prefix("COM")
        .and_then(|n| n.trim().parse::<u32>().ok())
}

/// List the COM ports that Windows knows about, in port-number order.
pub fn list_ports() -> Vec<String> {
    let mut ports: Vec<String> = Vec::new();
    unsafe {
        let mut key: HKEY = null_mut();
        let sub = wide("HARDWARE\\DEVICEMAP\\SERIALCOMM");
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, sub.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return ports;
        }
        let mut index = 0u32;
        loop {
            let mut name = [0u16; 256];
            let mut name_len = name.len() as u32;
            let mut data = [0u8; 512];
            let mut data_len = data.len() as u32;
            let mut kind = 0u32;
            let rc = RegEnumValueW(
                key,
                index,
                name.as_mut_ptr(),
                &mut name_len,
                null_mut(),
                &mut kind,
                data.as_mut_ptr(),
                &mut data_len,
            );
            if rc != 0 {
                break; // ERROR_NO_MORE_ITEMS or a real error: stop here
            }
            index += 1;
            if kind != REG_SZ || data_len < 4 {
                continue;
            }
            let units: Vec<u16> = data[..data_len as usize]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|c| *c != 0)
                .collect();
            let name = String::from_utf16_lossy(&units);
            if name.starts_with("COM") && port_num(&name).is_some() {
                ports.push(name);
            }
        }
        RegCloseKey(key);
    }
    ports.sort_by_key(|p| (port_num(p).unwrap_or(u32::MAX), p.clone()));
    ports.dedup();
    ports
}

unsafe fn open_port(name: &str, dtr: u32, rts: u32, baud: u32) -> Result<Port, String> {
    open_port_flags(name, dtr, rts, baud, 0)
}

unsafe fn open_port_flags(
    name: &str,
    dtr: u32,
    rts: u32,
    baud: u32,
    file_flags: u32,
) -> Result<Port, String> {
    let path = wide(&format!("\\\\.\\{}", name));
    let handle = CreateFileW(
        path.as_ptr(),
        GENERIC_READ | GENERIC_WRITE,
        0,
        null_mut(),
        OPEN_EXISTING,
        file_flags,
        null_mut(),
    );
    if handle == null_mut() || handle == (-1isize) as HANDLE {
        return Err(format!(
            "cannot open {}: {}",
            name,
            err_text(GetLastError())
        ));
    }

    let mut dcb: Dcb = zeroed();
    let def = wide(&format!("{},n,8,1", baud));
    if BuildCommDCBW(def.as_ptr(), &mut dcb) == 0 {
        let e = GetLastError();
        CloseHandle(handle);
        return Err(format!("cannot build settings for {}: {}", name, err_text(e)));
    }
    let mut f = dcb.flags;
    f |= 1; // fBinary
    f &= !(1 << 1); // fParity off
    f &= !(1 << 2); // fOutxCtsFlow off
    f &= !(1 << 3); // fOutxDsrFlow off
    f &= !(3 << 4);
    f |= (dtr & 3) << 4; // fDtrControl
    f &= !(1 << 6); // fDsrSensitivity off
    f &= !(1 << 8); // fOutX off
    f &= !(1 << 9); // fInX off
    f &= !(3 << 12);
    f |= (rts & 3) << 12; // fRtsControl
    f &= !(1 << 14); // fAbortOnError off
    dcb.flags = f;

    if SetCommState(handle, &dcb) == 0 {
        let e = GetLastError();
        CloseHandle(handle);
        return Err(format!("cannot set {}: {}", name, err_text(e)));
    }
    SetupComm(handle, 8192, 8192);
    let timeouts = CommTimeouts {
        read_interval_timeout: 0xFFFF_FFFF, // read returns at once
        read_total_multiplier: 0,
        read_total_constant: 0,
        write_total_multiplier: 0,
        write_total_constant: 400,
    };
    if SetCommTimeouts(handle, &timeouts) == 0 {
        let e = GetLastError();
        CloseHandle(handle);
        return Err(format!(
            "cannot set timeouts on {}: {}",
            name,
            err_text(e)
        ));
    }
    PurgeComm(handle, PURGE_RXCLEAR | PURGE_TXCLEAR);
    Ok(Port(handle))
}

unsafe fn port_baud(port: Port) -> u32 {
    let mut dcb: Dcb = zeroed();
    if GetCommState(port.0, &mut dcb) != 0 {
        dcb.baudrate
    } else {
        0
    }
}

unsafe fn read_avail(port: Port, buf: &mut [u8]) -> Result<usize, u32> {
    let mut read = 0u32;
    if ReadFile(port.0, buf.as_mut_ptr(), buf.len() as u32, &mut read, null_mut()) != 0 {
        Ok(read as usize)
    } else {
        Err(GetLastError())
    }
}

unsafe fn write_all(port: Port, data: &[u8]) -> Result<(), u32> {
    let mut done = 0usize;
    while done < data.len() {
        let mut written = 0u32;
        if WriteFile(
            port.0,
            data[done..].as_ptr(),
            (data.len() - done) as u32,
            &mut written,
            null_mut(),
        ) == 0
        {
            return Err(GetLastError());
        }
        if written == 0 {
            return Err(0);
        }
        done += written as usize;
    }
    Ok(())
}

// -------------------------------------------------------------------- engine

pub struct Engine {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    handles: Vec<Port>,
}

impl Engine {
    pub fn stop_now(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        for h in self.handles.drain(..) {
            unsafe {
                CloseHandle(h.0);
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_now();
    }
}

fn spawn_relay(
    log: LogFn,
    stop: Arc<AtomicBool>,
    src: Port,
    dst: Port,
    label: &'static str,
) -> JoinHandle<()> {
    thread::spawn(move || unsafe {
        let (src, dst) = (src, dst); // capture the whole Port, not its field
        let mut buf = vec![0u8; 4096];
        let mut total: u64 = 0;
        let mut pending: u64 = 0;
        let mut last_report = Instant::now();
        let mut last_err = u32::MAX;
        let mut last_err_at = Instant::now() - Duration::from_secs(10);
        while !stop.load(Ordering::SeqCst) {
            match read_avail(src, &mut buf) {
                Ok(0) => thread::sleep(Duration::from_millis(2)),
                Ok(n) => match write_all(dst, &buf[..n]) {
                    Ok(()) => {
                        total += n as u64;
                        pending += n as u64;
                    }
                    Err(e) => {
                        if e != last_err || last_err_at.elapsed() > Duration::from_secs(3) {
                            say(&log, &format!("{}: write failed: {}", label, err_text(e)));
                            last_err = e;
                            last_err_at = Instant::now();
                        }
                    }
                },
                Err(e) => {
                    say(
                        &log,
                        &format!("{}: read failed: {} - link thread ended", label, err_text(e)),
                    );
                    break;
                }
            }
            if last_report.elapsed() >= Duration::from_secs(2) {
                if pending > 0 {
                    say(
                        &log,
                        &format!("{}: {} bytes forwarded (total {})", label, pending, total),
                    );
                    pending = 0;
                }
                last_report = Instant::now();
            }
        }
        if total > 0 {
            say(&log, &format!("{}: stopped, {} bytes total", label, total));
        }
    })
}

/// Copy the peer's DTR/RTS from the key port to the radio port.
/// On the key port the peer's RTS shows as CTS and its DTR shows as DSR.
///
/// The thread does not poll. It blocks in WaitCommEvent until Windows reports
/// a change on CTS or DSR, so an edge reaches the radio at once. A poll would
/// add the timer step (15.6 ms by default) to every dot and dash.
fn spawn_key(
    log: LogFn,
    stop: Arc<AtomicBool>,
    key: Port,
    radio: Port,
    key_state: Option<KeyFn>,
) -> JoinHandle<()> {
    thread::spawn(move || unsafe {
        let (key, radio) = (key, radio);
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);

        let mut last: Option<(bool, bool)> = None;
        let mut last_edge = Instant::now();
        let mut edges: u32 = 0;

        // Copy the state that the lines have now, before the first element.
        copy_key_state(&log, key, radio, &mut last, &mut last_edge);

        // Watch the lines. If that fails, fall back to a check every 1 ms,
        // which the 1 ms timer makes nearly as sharp.
        let evt = CreateEventW(null_mut(), 1, 0, null());
        let mut watching = if evt.is_null() {
            say(
                &log,
                &format!(
                    "KEY: cannot make an event, checking every 1 ms instead: {}",
                    err_text(GetLastError())
                ),
            );
            false
        } else if SetCommMask(key.0, EV_CTS | EV_DSR) == 0 {
            say(
                &log,
                &format!(
                    "KEY: cannot watch the key lines, checking every 1 ms instead: {}",
                    err_text(GetLastError())
                ),
            );
            false
        } else {
            true
        };

        while watching && !stop.load(Ordering::SeqCst) {
            let mut mask = 0u32;
            let mut ov: Overlapped = zeroed();
            ov.event = evt;
            ResetEvent(evt);
            let mut done = 0u32;
            if WaitCommEvent(key.0, &mut mask, &mut ov) == 0 {
                let e = GetLastError();
                if e == ERROR_IO_PENDING {
                    if WaitForSingleObject(evt, KEY_WAIT_MS) == WAIT_TIMEOUT {
                        // Stop waiting for this edge, so that Stop is not held up.
                        CancelIoEx(key.0, &mut ov);
                        if WaitForSingleObject(evt, 1000) == WAIT_TIMEOUT {
                            say(
                                &log,
                                "KEY: the line watch did not stop, checking every 1 ms instead",
                            );
                            watching = false;
                            break;
                        }
                        GetOverlappedResult(key.0, &mut ov, &mut done, 0);
                        continue;
                    }
                    if GetOverlappedResult(key.0, &mut ov, &mut done, 0) == 0 {
                        continue;
                    }
                } else if e != ERROR_OPERATION_ABORTED {
                    say(&log, &format!("KEY: watch failed: {}", err_text(e)));
                    thread::sleep(Duration::from_millis(20));
                    continue;
                } else {
                    continue;
                }
            }
            if stop.load(Ordering::SeqCst) {
                break;
            }
            if copy_key_state(&log, key, radio, &mut last, &mut last_edge) {
                edges += 1;
                report_key(&key_state, last);
            }
        }

        if !watching {
            while !stop.load(Ordering::SeqCst) {
                if copy_key_state(&log, key, radio, &mut last, &mut last_edge) {
                    edges += 1;
                    report_key(&key_state, last);
                }
                thread::sleep(Duration::from_millis(1));
            }
        }

        EscapeCommFunction(radio.0, CLRDTR);
        EscapeCommFunction(radio.0, CLRRTS);
        report_key(&key_state, Some((false, false)));
        say(
            &log,
            &format!("KEY: monitor stopped after {} edges, radio DTR/RTS released", edges),
        );
    })
}

/// Tell the window when the key is made (DTR or RTS high) or released.
fn report_key(key_state: &Option<KeyFn>, state: Option<(bool, bool)>) {
    if let (Some(cb), Some((dtr, rts))) = (key_state, state) {
        cb(dtr || rts);
    }
}

/// Read the key lines and put them on the radio. Returns true on a new edge.
unsafe fn copy_key_state(
    log: &LogFn,
    key: Port,
    radio: Port,
    last: &mut Option<(bool, bool)>,
    last_edge: &mut Instant,
) -> bool {
    let mut status = 0u32;
    if GetCommModemStatus(key.0, &mut status) == 0 {
        let e = GetLastError();
        say(log, &format!("key port status failed: {}", err_text(e)));
        return false;
    }
    let dtr = status & MS_DSR_ON != 0;
    let rts = status & MS_CTS_ON != 0;
    if *last == Some((dtr, rts)) {
        return false;
    }
    EscapeCommFunction(radio.0, if dtr { SETDTR } else { CLRDTR });
    EscapeCommFunction(radio.0, if rts { SETRTS } else { CLRRTS });
    let gap = last_edge.elapsed();
    *last_edge = Instant::now();
    say(
        log,
        &format!(
            "KEY DTR={} RTS={} (+{:.1} ms)",
            dtr as u8,
            rts as u8,
            gap.as_secs_f64() * 1000.0
        ),
    );
    *last = Some((dtr, rts));
    true
}

pub fn start(
    radio: &str,
    cat: &str,
    key: &str,
    radio_baud: u32,
    log: LogFn,
    key_state: Option<KeyFn>,
) -> Result<Engine, String> {
    unsafe {
        // 1 ms timer steps: sleeps and driver waits become sharp. The 15.6 ms
        // default would add its length to every key edge.
        timeBeginPeriod(1);

        // Radio port: we drive DTR and RTS ourselves. The speed must match the
        // radio, because this port goes to the radio, not to a virtual pair.
        let radio_port = match open_port(radio, DTR_ENABLE, RTS_ENABLE, radio_baud) {
            Ok(p) => p,
            Err(e) => {
                say(&log, &e);
                return Err(e);
            }
        };
        say(
            &log,
            &format!(
                "{} opened at {} baud (DTR/RTS under app control)",
                radio, radio_baud
            ),
        );

        // CAT app port: no handshake at all.
        let cat_port = match open_port(cat, DTR_DISABLE, RTS_DISABLE, CAT_BAUD) {
            Ok(p) => p,
            Err(e) => {
                CloseHandle(radio_port.0);
                say(&log, &e);
                return Err(e);
            }
        };
        say(&log, &format!("{} opened", cat));

        // Key port: read only. Our own DTR/RTS stay inactive. Overlapped, so
        // that the thread can wait on a line change instead of polling.
        let key_port = match open_port_flags(
            key,
            DTR_DISABLE,
            RTS_DISABLE,
            CAT_BAUD,
            FILE_FLAG_OVERLAPPED,
        ) {
            Ok(p) => p,
            Err(e) => {
                CloseHandle(radio_port.0);
                CloseHandle(cat_port.0);
                say(&log, &e);
                return Err(e);
            }
        };
        let mut status = 0u32;
        if GetCommModemStatus(key_port.0, &mut status) != 0 {
            say(
                &log,
                &format!(
                    "{} opened (DTR/RTS only), key lines now: peer RTS={} peer DTR={}",
                    key,
                    ((status & MS_CTS_ON) != 0) as u8,
                    ((status & MS_DSR_ON) != 0) as u8
                ),
            );
        } else {
            say(
                &log,
                &format!(
                    "{} opened, but key line status is not available: {}",
                    key,
                    err_text(GetLastError())
                ),
            );
        }

        // Start with the key lines released.
        EscapeCommFunction(radio_port.0, CLRDTR);
        EscapeCommFunction(radio_port.0, CLRRTS);

        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        threads.push(spawn_relay(
            log.clone(),
            stop.clone(),
            radio_port,
            cat_port,
            "Radio->CAT app",
        ));
        threads.push(spawn_relay(
            log.clone(),
            stop.clone(),
            cat_port,
            radio_port,
            "CAT app->Radio",
        ));
        threads.push(spawn_key(
            log.clone(),
            stop.clone(),
            key_port,
            radio_port,
            key_state,
        ));

        say(&log, "Link started");
        Ok(Engine {
            stop,
            threads,
            handles: vec![radio_port, cat_port, key_port],
        })
    }
}

// ------------------------------------------------------------------ settings

/// %APPDATA%\cw-inject\settings.txt
fn settings_path() -> Option<std::path::PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let mut path = std::path::PathBuf::from(appdata);
    path.push("cw-inject");
    path.push("settings.txt");
    Some(path)
}

/// Read the saved ports. Each line looks like "radio=COM3".
pub fn load_settings() -> [Option<String>; 3] {
    let mut saved: [Option<String>; 3] = [None, None, None];
    let path = match settings_path() {
        Some(p) => p,
        None => return saved,
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return saved,
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = match line.split_once('=') {
            Some(pair) => pair,
            None => continue,
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let index = match key.trim() {
            "radio" => 0,
            "cat" => 1,
            "key" => 2,
            _ => continue,
        };
        saved[index] = Some(value.to_string());
    }
    saved
}

/// The speed used on the two virtual ports. A virtual pair passes the bytes
/// as they are, so this number only has to be a value the driver accepts.
const CAT_BAUD: u32 = 115200;

/// The radio speed saved last time.
pub fn load_baud() -> u32 {
    let path = match settings_path() {
        Some(p) => p,
        None => return 115200,
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return 115200,
    };
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("radio_baud=") {
            if let Ok(baud) = rest.trim().parse::<u32>() {
                if baud >= 300 && baud <= 921600 {
                    return baud;
                }
            }
        }
    }
    115200
}

/// Write the three ports and the radio speed. The folder is created when it is
/// missing.
pub fn save_settings(selected: &[Option<String>; 3], radio_baud: u32) {
    let path = match settings_path() {
        Some(p) => p,
        None => return,
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut text = String::from("# CW Inject settings, written when Start is pressed\r\n");
    for (index, key) in ["radio", "cat", "key"].iter().enumerate() {
        if let Some(name) = &selected[index] {
            text.push_str(&format!("{}={}\r\n", key, name));
        }
    }
    text.push_str(&format!("radio_baud={}\r\n", radio_baud));
    let _ = std::fs::write(&path, text);
}

/// Open a web or mail link in the program Windows uses for it.
pub fn open_link(url: &str) -> bool {
    unsafe {
        let op = wide("open");
        let target = wide(url);
        let r = ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            5, // SW_SHOW
        );
        (r as isize) > 32
    }
}

// ----------------------------------------------------------- one instance

const ERROR_ALREADY_EXISTS: u32 = 183;
const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;

/// Take a named mutex, so that only one copy of the app runs. Returns false
/// when another copy already holds the name.
pub fn take_single_instance(name: &str) -> bool {
    unsafe {
        let wide_name = wide(name);
        let handle = CreateMutexW(null_mut(), 0, wide_name.as_ptr());
        let err = GetLastError();
        if handle.is_null() {
            // Without a mutex we cannot tell. Do not stop the app.
            return true;
        }
        // The handle stays open for the life of the process, so the name stays
        // taken until the app exits. Windows closes it at exit.
        err != ERROR_ALREADY_EXISTS
    }
}

/// Show the window of the copy that is already running, and put it in front.
pub fn restore_window(title: &str) -> bool {
    unsafe {
        let wide_title = wide(title);
        let hwnd = FindWindowW(std::ptr::null(), wide_title.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
        true
    }
}

// ---------------------------------------------------------------------- icon

/// Blue square with white "CW", drawn at run time, as RGBA bytes.
/// The square is red while the key is down.
pub fn make_cw_rgba(size: u32, keyed: bool) -> Vec<u8> {
    let size = size as i32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    unsafe {
        let screen = GetDC(null_mut());
        if screen == null_mut() {
            return out;
        }
        let mut info: BitmapInfo = zeroed();
        info.header.size = size_of::<BitmapInfoHeader>() as u32;
        info.header.width = size;
        info.header.height = -size; // top-down
        info.header.planes = 1;
        info.header.bit_count = 32;
        info.header.compression = 0; // BI_RGB

        let mut bits: *mut CVoid = null_mut();
        let color = CreateDIBSection(screen, &info, 0, &mut bits, null_mut(), 0);
        let mem = CreateCompatibleDC(screen);
        if color == null_mut() || mem == null_mut() || bits.is_null() {
            DeleteObject(color as HGDIOBJ);
            DeleteDC(mem);
            ReleaseDC(null_mut(), screen);
            return out;
        }

        let old_bitmap = SelectObject(mem, color as HGDIOBJ);
        // Stored as 0xAARRGGBB in a little-endian u32: 0B57D0 blue, E53935 red.
        let fill: u32 = if keyed { 0xFFE5_3935 } else { 0xFF0B_57D0 };
        let px = bits as *mut u32;
        for i in 0..(size * size) as isize {
            *px.offset(i) = fill;
        }

        let face = wide("Arial Black");
        let height = -((size as f32 * 0.60) as i32);
        let font = CreateFontW(height, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 4, 0, face.as_ptr());
        let old_font = SelectObject(mem, font as HGDIOBJ);
        SetBkMode(mem, 1); // TRANSPARENT
        SetTextColor(mem, 0x00FF_FFFF); // white
        let text = wide("CW");
        let mut extent = SizeOf { cx: 0, cy: 0 };
        GetTextExtentPoint32W(mem, text.as_ptr(), 2, &mut extent);
        TextOutW(
            mem,
            (size - extent.cx) / 2,
            (size - extent.cy) / 2,
            text.as_ptr(),
            2,
        );
        SelectObject(mem, old_font);
        DeleteObject(font as HGDIOBJ);

        for i in 0..(size * size) as isize {
            let p = *px.offset(i);
            let o = (i as usize) * 4;
            out[o] = ((p >> 16) & 0xFF) as u8; // R
            out[o + 1] = ((p >> 8) & 0xFF) as u8; // G
            out[o + 2] = (p & 0xFF) as u8; // B
            out[o + 3] = 0xFF; // A
        }

        SelectObject(mem, old_bitmap);
        DeleteObject(color as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
    }
    out
}
