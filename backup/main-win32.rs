// CW-Inject
// CAT relay with DTR/RTS CW-key injection for Icom radios.
//
//   Radio  (Icom CAT + DTR/RTS out)  <-- pair -->  [this app]  <-- pair -->  CAT app (radio program)
//   Key source (DTR/RTS only)        <-- pair -->  [this app]
//
// The app relays CAT bytes both ways between the radio port and the CAT app port.
// It reads the DTR/RTS state that the peer sets on the key port (Windows shows it
// as DSR/CTS) and copies it to the DTR/RTS outputs of the radio port.
//
// Single file, no dependencies: only Win32 calls.

#![windows_subsystem = "windows"]
#![allow(non_snake_case, dead_code, clippy::upper_case_acronyms)]

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- Win32 types

type HANDLE = *mut c_void;
type HWND = *mut c_void;
type HINSTANCE = *mut c_void;
type HMENU = *mut c_void;
type HICON = *mut c_void;
type HCURSOR = *mut c_void;
type HBRUSH = *mut c_void;
type HFONT = *mut c_void;
type HGDIOBJ = *mut c_void;
type HBITMAP = *mut c_void;
type HDC = *mut c_void;
type HKEY = *mut c_void;
type WndProc = Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>;

// ------------------------------------------------------------- Win32 constants

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const WS_VSCROLL: u32 = 0x0020_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
const WS_EX_CONTROLPARENT: u32 = 0x0001_0000;

const CS_HREDRAW: u32 = 0x0002;
const CS_VREDRAW: u32 = 0x0001;
const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;
const COLOR_WINDOW_BRUSH: usize = 6;
const IDC_ARROW: *const u16 = 32512 as *const u16;

const WM_DESTROY: u32 = 0x0002;
const WM_CLOSE: u32 = 0x0010;
const WM_SIZE: u32 = 0x0005;
const WM_COMMAND: u32 = 0x0111;
const WM_TIMER: u32 = 0x0113;
const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_NULL: u32 = 0x0000;
const WM_SETFONT: u32 = 0x0030;
const WM_APP: u32 = 0x8000;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;

const SIZE_MINIMIZED: usize = 1;
const SW_HIDE: i32 = 0;
const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;

const GWLP_USERDATA: i32 = -21;
const GWL_STYLE: i32 = -16;

const CBS_DROPDOWNLIST: u32 = 0x0003;
const CB_ADDSTRING: u32 = 0x0143;
const CB_GETCURSEL: u32 = 0x0147;
const CB_GETLBTEXT: u32 = 0x0148;
const CB_GETLBTEXTLEN: u32 = 0x0149;
const CB_RESETCONTENT: u32 = 0x014B;
const CB_SETCURSEL: u32 = 0x014E;
const CB_FINDSTRINGEXACT: u32 = 0x0158;
const CB_GETDROPPEDSTATE: u32 = 0x0157;
const CBN_SELCHANGE: u32 = 1;

const ES_MULTILINE: u32 = 0x0004;
const ES_AUTOVSCROLL: u32 = 0x0040;
const ES_READONLY: u32 = 0x0800;
const ES_NOHIDESEL: u32 = 0x0100;
const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_SCROLLCARET: u32 = 0x00B7;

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

const DTR_DISABLE: u32 = 0;
const DTR_ENABLE: u32 = 1;
const RTS_DISABLE: u32 = 0;
const RTS_ENABLE: u32 = 1;

const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;

const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_BOTTOMALIGN: u32 = 0x0020;
const TPM_RETURNCMD: u32 = 0x0100;
const TPM_NONOTIFY: u32 = 0x0080;

const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002u32 as isize as HKEY;
const KEY_READ: u32 = 0x0002_0019;
const REG_SZ: u32 = 1;

const ERROR_ALREADY_EXISTS: u32 = 183;

const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x0000_1000;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x0000_0200;

// Control ids
const ID_COMBO_RADIO: usize = 100;
const ID_COMBO_CAT: usize = 101;
const ID_COMBO_KEY: usize = 102;
const ID_BTN_START: usize = 103;
const ID_BTN_STOP: usize = 104;
const ID_BTN_REFRESH: usize = 105;
const ID_LOG: usize = 106;
const ID_STATUS: usize = 107;
const ID_TITLE: usize = 108;
const ID_LABEL0: usize = 110;

const WM_LOG: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const TIMER_TICK: usize = 1;
const TRAY_ID: u32 = 1;
const MENU_SHOW: usize = 1;
const MENU_EXIT: usize = 2;

const PORT_NAMES: [&str; 3] = ["Radio", "CAT app", "CW key"];

// --------------------------------------------------------------- Win32 structs

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Msg {
    hwnd: HWND,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
}

#[repr(C)]
struct MinMaxInfo {
    reserved: Point,
    max_size: Point,
    max_position: Point,
    min_track_size: Point,
    max_track_size: Point,
}

#[repr(C)]
struct WndClassW {
    style: u32,
    wnd_proc: WndProc,
    cls_extra: i32,
    wnd_extra: i32,
    instance: HINSTANCE,
    icon: HICON,
    cursor: HCURSOR,
    background: HBRUSH,
    menu_name: *const u16,
    class_name: *const u16,
}

#[repr(C)]
struct Dcb {
    dcblength: u32,
    baudrate: u32,
    flags: u32,
    w_reserved: u16,
    xon_lim: u16,
    xoff_lim: u16,
    byte_size: u8,
    parity: u8,
    stop_bits: u8,
    xon_char: u8,
    xoff_char: u8,
    error_char: u8,
    eof_char: u8,
    evt_char: u8,
    w_reserved1: u16,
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
struct NotifyIconDataW {
    cb_size: u32,
    hwnd: HWND,
    uid: u32,
    flags: u32,
    callback_message: u32,
    hicon: HICON,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    timeout_or_version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid_item: [u8; 16],
    balloon_icon: HICON,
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
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct IconInfo {
    is_icon: i32,
    x_hotspot: i32,
    y_hotspot: i32,
    mask: HBITMAP,
    color: HBITMAP,
}

#[repr(C)]
struct SizeOf {
    cx: i32,
    cy: i32,
}

// ------------------------------------------------------------------ Win32 API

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
    fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
    fn CreateMutexW(attributes: *mut c_void, owner: i32, name: *const u16) -> HANDLE;
    fn Sleep(ms: u32);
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
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(wc: *const WndClassW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: HMENU,
        instance: HINSTANCE,
        param: *mut c_void,
    ) -> HWND;
    fn DefWindowProcW(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize;
    fn DestroyWindow(hwnd: HWND) -> i32;
    fn ShowWindow(hwnd: HWND, cmd: i32) -> i32;
    fn UpdateWindow(hwnd: HWND) -> i32;
    fn GetMessageW(msg: *mut Msg, hwnd: HWND, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn IsDialogMessageW(hwnd: HWND, msg: *mut Msg) -> i32;
    fn PostQuitMessage(code: i32);
    fn PostMessageW(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> i32;
    fn SendMessageW(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize;
    fn SetWindowLongPtrW(hwnd: HWND, index: i32, value: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
    fn LoadCursorW(instance: HINSTANCE, name: *const u16) -> HCURSOR;
    fn SetTimer(hwnd: HWND, id: usize, ms: u32, func: *mut c_void) -> usize;
    fn KillTimer(hwnd: HWND, id: usize) -> i32;
    fn GetClientRect(hwnd: HWND, rc: *mut Rect) -> i32;
    fn MoveWindow(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
    fn EnableWindow(hwnd: HWND, enable: i32) -> i32;
    fn SetWindowTextW(hwnd: HWND, text: *const u16) -> i32;
    fn MessageBoxW(hwnd: HWND, text: *const u16, caption: *const u16, kind: u32) -> i32;
    fn AdjustWindowRectEx(rc: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
    fn SetForegroundWindow(hwnd: HWND) -> i32;
    fn IsWindowVisible(hwnd: HWND) -> i32;
    fn FindWindowW(class: *const u16, name: *const u16) -> HWND;
    fn GetCursorPos(p: *mut Point) -> i32;
    fn CreatePopupMenu() -> HMENU;
    fn AppendMenuW(menu: HMENU, flags: u32, id: usize, text: *const u16) -> i32;
    fn TrackPopupMenu(
        menu: HMENU,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: HWND,
        rc: *const Rect,
    ) -> i32;
    fn DestroyMenu(menu: HMENU) -> i32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn Shell_NotifyIconW(action: u32, data: *mut NotifyIconDataW) -> i32;
    fn GetDC(hwnd: HWND) -> HDC;
    fn ReleaseDC(hwnd: HWND, dc: HDC) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: HDC) -> HDC;
    fn DeleteDC(dc: HDC) -> i32;
    fn CreateDIBSection(
        dc: HDC,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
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
    fn CreateBitmap(w: i32, h: i32, planes: u32, bits_per_pixel: u32, bits: *const c_void)
        -> HBITMAP;
    fn CreateIconIndirect(info: *const IconInfo) -> HICON;
    fn DestroyIcon(icon: HICON) -> i32;
}

// ------------------------------------------------------------------- helpers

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

fn timestamp() -> String {
    unsafe {
        let mut t: SystemTime = zeroed();
        GetLocalTime(&mut t);
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            t.hour, t.minute, t.second, t.milliseconds
        )
    }
}

// Log queue: worker threads push lines, then post a message to the UI thread.
fn log_queue() -> &'static Mutex<Vec<String>> {
    static QUEUE: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(Vec::new()))
}

/// Push one line from any thread and wake the window up.
fn log(hwnd: isize, text: &str) {
    let line = format!("[{}] {}\r\n", timestamp(), text);
    if let Ok(mut q) = log_queue().lock() {
        if q.len() > 20_000 {
            q.clear(); // UI thread is not draining; do not grow without limit
        }
        q.push(line);
    }
    unsafe {
        PostMessageW(hwnd as HWND, WM_LOG, 0, 0);
    }
}

// ------------------------------------------------------------------- ports

#[derive(Clone, Copy)]
struct Port(HANDLE);

unsafe impl Send for Port {}
unsafe impl Sync for Port {}

fn port_num(name: &str) -> Option<u32> {
    name.strip_prefix("COM")
        .and_then(|n| n.trim().parse::<u32>().ok())
}

unsafe fn enum_serial_ports() -> Vec<String> {
    let mut ports: Vec<String> = Vec::new();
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
    ports.sort_by_key(|p| (port_num(p).unwrap_or(u32::MAX), p.clone()));
    ports.dedup();
    ports
}

/// Open and configure one port. dtr/rts are the DCB control modes.
unsafe fn open_port(name: &str, dtr: u32, rts: u32) -> Result<Port, String> {
    let path = wide(&format!("\\\\.\\{}", name));
    let handle = CreateFileW(
        path.as_ptr(),
        GENERIC_READ | GENERIC_WRITE,
        0,
        null_mut(),
        OPEN_EXISTING,
        0,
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
    let def = wide("115200,n,8,1");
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
        return Err(format!("cannot set timeouts on {}: {}", name, err_text(e)));
    }
    PurgeComm(handle, PURGE_RXCLEAR | PURGE_TXCLEAR);
    Ok(Port(handle))
}

/// Read back the settings the driver actually holds.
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

// ------------------------------------------------------------------- engine

struct Engine {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    handles: Vec<Port>,
}

impl Engine {
    fn stop_now(&mut self) {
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
    hwnd: isize,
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
                            log(hwnd, &format!("{}: write failed: {}", label, err_text(e)));
                            last_err = e;
                            last_err_at = Instant::now();
                        }
                    }
                },
                Err(e) => {
                    log(
                        hwnd,
                        &format!("{}: read failed: {} - link thread ended", label, err_text(e)),
                    );
                    break;
                }
            }
            if last_report.elapsed() >= Duration::from_secs(2) {
                if pending > 0 {
                    log(
                        hwnd,
                        &format!("{}: {} bytes forwarded (total {})", label, pending, total),
                    );
                    pending = 0;
                }
                last_report = Instant::now();
            }
        }
        if total > 0 {
            log(hwnd, &format!("{}: stopped, {} bytes total", label, total));
        }
    })
}

/// Poll the peer's DTR/RTS on the key port and copy it to the radio port.
/// On the key port the peer's RTS shows as CTS and its DTR shows as DSR.
fn spawn_key(hwnd: isize, stop: Arc<AtomicBool>, key: Port, radio: Port) -> JoinHandle<()> {
    thread::spawn(move || unsafe {
        let (key, radio) = (key, radio); // capture the whole Port, not its field
        let mut last: Option<(bool, bool)> = None;
        let mut last_err = u32::MAX;
        let mut events: u32 = 0;
        let mut events_at = Instant::now();
        while !stop.load(Ordering::SeqCst) {
            let mut status = 0u32;
            if GetCommModemStatus(key.0, &mut status) != 0 {
                let dtr = status & MS_DSR_ON != 0;
                let rts = status & MS_CTS_ON != 0;
                if last != Some((dtr, rts)) {
                    EscapeCommFunction(radio.0, if dtr { SETDTR } else { CLRDTR });
                    EscapeCommFunction(radio.0, if rts { SETRTS } else { CLRRTS });
                    events += 1;
                    log(
                        hwnd,
                        &format!(
                            "KEY DTR={} RTS={} -> radio DTR={} RTS={}",
                            dtr as u8, rts as u8, dtr as u8, rts as u8
                        ),
                    );
                    last = Some((dtr, rts));
                }
            } else {
                let e = GetLastError();
                if e != last_err {
                    log(hwnd, &format!("key port status failed: {}", err_text(e)));
                    last_err = e;
                }
            }
            if events_at.elapsed() >= Duration::from_secs(5) {
                if events > 0 {
                    log(hwnd, &format!("KEY: {} edges in the last 5 s", events));
                }
                events = 0;
                events_at = Instant::now();
            }
            thread::sleep(Duration::from_millis(3));
        }
        EscapeCommFunction(radio.0, CLRDTR);
        EscapeCommFunction(radio.0, CLRRTS);
        log(hwnd, "KEY: monitor stopped, radio DTR/RTS released");
    })
}

fn start_engine(hwnd: isize, radio: &str, cat: &str, key: &str) -> Result<Engine, String> {
    unsafe {
        // Radio port: we drive DTR and RTS ourselves.
        let radio_port = match open_port(radio, DTR_ENABLE, RTS_ENABLE) {
            Ok(p) => p,
            Err(e) => {
                log(hwnd, &e);
                return Err(e);
            }
        };
        log(
            hwnd,
            &format!(
                "{} opened ({} baud 8N1, DTR/RTS under app control)",
                radio,
                port_baud(radio_port)
            ),
        );

        // CAT app port: no handshake at all.
        let cat_port = match open_port(cat, DTR_DISABLE, RTS_DISABLE) {
            Ok(p) => p,
            Err(e) => {
                CloseHandle(radio_port.0);
                log(hwnd, &e);
                return Err(e);
            }
        };
        log(hwnd, &format!("{} opened ({} baud 8N1)", cat, port_baud(cat_port)));

        // Key port: read only. Our own DTR/RTS stay inactive.
        let key_port = match open_port(key, DTR_DISABLE, RTS_DISABLE) {
            Ok(p) => p,
            Err(e) => {
                CloseHandle(radio_port.0);
                CloseHandle(cat_port.0);
                log(hwnd, &e);
                return Err(e);
            }
        };
        let mut status = 0u32;
        if GetCommModemStatus(key_port.0, &mut status) != 0 {
            log(
                hwnd,
                &format!(
                    "{} opened ({} baud 8N1), key lines now: peer RTS={} peer DTR={}",
                    key,
                    port_baud(key_port),
                    ((status & MS_CTS_ON) != 0) as u8,
                    ((status & MS_DSR_ON) != 0) as u8
                ),
            );
        } else {
            log(
                hwnd,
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
            hwnd,
            stop.clone(),
            radio_port,
            cat_port,
            "Radio->CAT app",
        ));
        threads.push(spawn_relay(
            hwnd,
            stop.clone(),
            cat_port,
            radio_port,
            "CAT app->Radio",
        ));
        threads.push(spawn_key(hwnd, stop.clone(), key_port, radio_port));

        log(hwnd, "Link started");
        Ok(Engine {
            stop,
            threads,
            handles: vec![radio_port, cat_port, key_port],
        })
    }
}

// ----------------------------------------------------------------- tray icon

/// Blue square with white "CW", drawn at run time.
unsafe fn make_cw_icon() -> HICON {
    const SIZE: i32 = 32;
    let screen = GetDC(null_mut());
    if screen == null_mut() {
        return null_mut();
    }
    let mut info: BitmapInfo = zeroed();
    info.header.size = size_of::<BitmapInfoHeader>() as u32;
    info.header.width = SIZE;
    info.header.height = -SIZE; // top-down
    info.header.planes = 1;
    info.header.bit_count = 32;
    info.header.compression = 0; // BI_RGB

    let mut bits: *mut c_void = null_mut();
    let color = CreateDIBSection(screen, &info, 0, &mut bits, null_mut(), 0);
    let mem = CreateCompatibleDC(screen);
    if color == null_mut() || mem == null_mut() || bits.is_null() {
        DeleteObject(color as HGDIOBJ);
        DeleteDC(mem);
        ReleaseDC(null_mut(), screen);
        return null_mut();
    }

    let old_bitmap = SelectObject(mem, color as HGDIOBJ);
    // 0x0B57D0 blue, stored as 0xAARRGGBB in a little-endian u32.
    let px = bits as *mut u32;
    for i in 0..(SIZE * SIZE) as isize {
        *px.offset(i) = 0xFF0B_57D0;
    }

    let face = wide("Arial Black");
    let font = CreateFontW(
        -19, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 4, 0, face.as_ptr(),
    );
    let old_font = SelectObject(mem, font as HGDIOBJ);
    SetBkMode(mem, 1); // TRANSPARENT
    SetTextColor(mem, 0x00FF_FFFF); // white
    let text = wide("CW");
    let mut extent = SizeOf { cx: 0, cy: 0 };
    GetTextExtentPoint32W(mem, text.as_ptr(), 2, &mut extent);
    TextOutW(
        mem,
        (SIZE - extent.cx) / 2,
        (SIZE - extent.cy) / 2,
        text.as_ptr(),
        2,
    );
    SelectObject(mem, old_font);
    DeleteObject(font as HGDIOBJ);

    // The square is fully opaque: GDI leaves the alpha byte at 0.
    for i in 0..(SIZE * SIZE) as isize {
        *px.offset(i) |= 0xFF00_0000;
    }

    SelectObject(mem, old_bitmap);
    DeleteDC(mem);
    ReleaseDC(null_mut(), screen);

    // Mask: all bits clear means "use the colour bitmap".
    let zeros = vec![0u8; (SIZE * SIZE / 8) as usize];
    let mask = CreateBitmap(SIZE, SIZE, 1, 1, zeros.as_ptr() as *const c_void);
    let icon_info = IconInfo {
        is_icon: 1,
        x_hotspot: 0,
        y_hotspot: 0,
        mask,
        color,
    };
    let icon = CreateIconIndirect(&icon_info);
    DeleteObject(mask as HGDIOBJ);
    DeleteObject(color as HGDIOBJ);
    icon
}

fn tray_data(hwnd: HWND, icon: HICON, tip: &str) -> NotifyIconDataW {
    let mut data: NotifyIconDataW = unsafe { zeroed() };
    data.cb_size = size_of::<NotifyIconDataW>() as u32;
    data.hwnd = hwnd;
    data.uid = TRAY_ID;
    data.flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.callback_message = WM_TRAY;
    data.hicon = icon;
    let t = wide(tip);
    let n = (t.len() - 1).min(data.tip.len() - 1);
    data.tip[..n].copy_from_slice(&t[..n]);
    data
}

unsafe fn tray_add(app: &mut App) {
    if app.tray {
        return;
    }
    let tip = if app.running {
        "CW Inject by W1VE - running"
    } else {
        "CW Inject by W1VE - idle"
    };
    let mut data = tray_data(app.hwnd, app.icon, tip);
    if Shell_NotifyIconW(NIM_ADD, &mut data) != 0 {
        app.tray = true;
    }
}

unsafe fn tray_update(app: &App) {
    if !app.tray {
        return;
    }
    let tip = if app.running {
        "CW Inject by W1VE - running"
    } else {
        "CW Inject by W1VE - idle"
    };
    let mut data = tray_data(app.hwnd, app.icon, tip);
    Shell_NotifyIconW(NIM_MODIFY, &mut data);
}

unsafe fn tray_remove(app: &mut App) {
    if !app.tray {
        return;
    }
    let mut data = tray_data(app.hwnd, app.icon, "");
    Shell_NotifyIconW(NIM_DELETE, &mut data);
    app.tray = false;
}

// ---------------------------------------------------------------- settings

/// %APPDATA%\cw-inject\settings.txt
fn settings_path() -> Option<std::path::PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let mut path = std::path::PathBuf::from(appdata);
    path.push("cw-inject");
    path.push("settings.txt");
    Some(path)
}

/// Read the saved ports. Each line looks like "radio=COM3".
fn load_settings() -> [Option<String>; 3] {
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

/// Write the three ports. The folder is created when it is missing.
fn save_settings(selected: &[Option<String>; 3]) {
    let path = match settings_path() {
        Some(p) => p,
        None => return,
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut text = String::from("# CW-Inject settings, written when Start is pressed\r\n");
    for (index, key) in ["radio", "cat", "key"].iter().enumerate() {
        if let Some(name) = &selected[index] {
            text.push_str(&format!("{}={}\r\n", key, name));
        }
    }
    let _ = std::fs::write(&path, text);
}

fn selected_text(sel: &Option<String>) -> &str {
    sel.as_deref().unwrap_or("(none)")
}

// --------------------------------------------------------------------- app

struct App {
    hwnd: HWND,
    instance: HINSTANCE,
    font: HFONT,
    font_bold: HFONT,
    h_title: HWND,
    labels: [HWND; 3],
    combos: [HWND; 3],
    h_status: HWND,
    h_start: HWND,
    h_stop: HWND,
    h_refresh: HWND,
    h_log: HWND,
    icon: HICON,
    tray: bool,
    ports: Vec<String>,
    selected: [Option<String>; 3],
    engine: Option<Engine>,
    running: bool,
    taskbar_message: u32,
    show_message: u32,
    log_chars: usize,
}

impl App {
    fn new(instance: HINSTANCE, icon: HICON) -> App {
        App {
            hwnd: null_mut(),
            instance,
            font: null_mut(),
            font_bold: null_mut(),
            h_title: null_mut(),
            labels: [null_mut(); 3],
            combos: [null_mut(); 3],
            h_status: null_mut(),
            h_start: null_mut(),
            h_stop: null_mut(),
            h_refresh: null_mut(),
            h_log: null_mut(),
            icon,
            tray: false,
            ports: Vec::new(),
            selected: [None, None, None],
            engine: None,
            running: false,
            taskbar_message: 0,
            show_message: 0,
            log_chars: 0,
        }
    }
}

unsafe fn child(
    instance: HINSTANCE,
    parent: HWND,
    class: &str,
    text: &str,
    style: u32,
    id: usize,
) -> HWND {
    let cls = wide(class);
    let txt = wide(text);
    CreateWindowExW(
        0,
        cls.as_ptr(),
        txt.as_ptr(),
        style,
        0,
        0,
        10,
        10,
        parent,
        id as HMENU,
        instance,
        null_mut(),
    )
}

unsafe fn append_log(app: &mut App, text: &str) {
    if text.is_empty() {
        return;
    }
    let body = wide(text);
    SendMessageW(app.h_log, EM_SETSEL, !0usize, -1);
    SendMessageW(app.h_log, EM_REPLACESEL, 0, body.as_ptr() as isize);
    SendMessageW(app.h_log, EM_SCROLLCARET, 0, 0);
    app.log_chars += text.chars().count();
    if app.log_chars > 200_000 {
        let empty = wide("");
        SendMessageW(app.h_log, EM_SETSEL, 0, 100_000);
        SendMessageW(app.h_log, EM_REPLACESEL, 0, empty.as_ptr() as isize);
        app.log_chars = app.log_chars.saturating_sub(100_000);
    }
}

unsafe fn drain_log(app: &mut App) {
    let mut batch = String::new();
    if let Ok(mut queue) = log_queue().lock() {
        if queue.is_empty() {
            return;
        }
        for line in queue.drain(..) {
            batch.push_str(&line);
        }
    }
    append_log(app, &batch);
}

/// Log a line from the UI thread and show it at once.
unsafe fn log_ui(app: &mut App, text: &str) {
    let line = format!("[{}] {}\r\n", timestamp(), text);
    append_log(app, &line);
}

unsafe fn combo_text(combo: HWND) -> Option<String> {
    let index = SendMessageW(combo, CB_GETCURSEL, 0, 0);
    if index <= 0 {
        return None;
    }
    let len = SendMessageW(combo, CB_GETLBTEXTLEN, index as usize, 0);
    if len <= 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize + 1];
    SendMessageW(combo, CB_GETLBTEXT, index as usize, buf.as_mut_ptr() as isize);
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

unsafe fn combo_select(combo: HWND, name: Option<&str>) {
    let index = match name {
        Some(n) => {
            let text = wide(n);
            let found = SendMessageW(combo, CB_FINDSTRINGEXACT, 0, text.as_ptr() as isize);
            if found < 0 {
                0
            } else {
                found as usize
            }
        }
        None => 0,
    };
    SendMessageW(combo, CB_SETCURSEL, index, 0);
}

unsafe fn fill_combo(combo: HWND, ports: &[String], selected: Option<&str>) {
    SendMessageW(combo, CB_RESETCONTENT, 0, 0);
    let none = wide("(not used)");
    SendMessageW(combo, CB_ADDSTRING, 0, none.as_ptr() as isize);
    for port in ports {
        let text = wide(port);
        SendMessageW(combo, CB_ADDSTRING, 0, text.as_ptr() as isize);
    }
    combo_select(combo, selected);
}

unsafe fn set_status(app: &App) {
    let text = if app.running {
        match (&app.selected[0], &app.selected[1], &app.selected[2]) {
            (Some(r), Some(c), Some(k)) => {
                format!("Running: radio {} <-> {}  key {}", r, c, k)
            }
            _ => "Running".to_string(),
        }
    } else {
        "Idle - select three COM ports, then press Start".to_string()
    };
    let text = wide(&text);
    SetWindowTextW(app.h_status, text.as_ptr());
}

unsafe fn update_buttons(app: &App) {
    EnableWindow(app.h_start, (!app.running) as i32);
    EnableWindow(app.h_stop, app.running as i32);
}

unsafe fn stop_engine(app: &mut App, reason: &str) {
    if let Some(mut engine) = app.engine.take() {
        engine.stop_now();
    }
    if app.running {
        app.running = false;
        log_ui(app, reason);
    }
    set_status(app);
    update_buttons(app);
    tray_update(app);
}

unsafe fn do_start(app: &mut App) {
    if app.engine.is_some() {
        return;
    }
    let radio = app.selected[0].clone();
    let cat = app.selected[1].clone();
    let key = app.selected[2].clone();
    let (radio, cat, key) = match (radio, cat, key) {
        (Some(r), Some(c), Some(k)) => (r, c, k),
        _ => {
            log_ui(app, "Select all three COM ports first");
            return;
        }
    };
    if radio == cat || radio == key || cat == key {
        log_ui(app, "Each COM port must be different");
        return;
    }
    save_settings(&app.selected);
    log_ui(
        app,
        &format!("Settings saved: radio={} cat={} key={}", radio, cat, key),
    );
    let hwnd = app.hwnd as isize;
    match start_engine(hwnd, &radio, &cat, &key) {
        Ok(engine) => {
            app.engine = Some(engine);
            app.running = true;
            set_status(app);
            update_buttons(app);
            tray_update(app);
        }
        Err(e) => {
            log_ui(app, &format!("Start failed: {}", e));
        }
    }
}

fn ports_text(app: &App) -> String {
    if app.ports.is_empty() {
        "Ports found: (none)".to_string()
    } else {
        format!("Ports found: {}", app.ports.join(", "))
    }
}

unsafe fn refresh_ports(app: &mut App) {
    // Do not rebuild a combo box while its list is open.
    for i in 0..3 {
        if SendMessageW(app.combos[i], CB_GETDROPPEDSTATE, 0, 0) != 0 {
            return;
        }
    }

    let ports = enum_serial_ports();
    if ports == app.ports {
        return;
    }
    app.ports = ports;

    // Keep a selection only if that port still exists.
    let mut lost: Vec<String> = Vec::new();
    for i in 0..3 {
        if let Some(name) = app.selected[i].clone() {
            if !app.ports.contains(&name) {
                app.selected[i] = None;
                lost.push(format!("{} port {} is gone", PORT_NAMES[i], name));
            }
        }
    }
    for i in 0..3 {
        let selected = app.selected[i].clone();
        fill_combo(app.combos[i], &app.ports, selected.as_deref());
    }
    for line in &lost {
        log_ui(app, line);
    }
    let text = ports_text(app);
    log_ui(app, &text);

    if app.running && !lost.is_empty() {
        stop_engine(app, "Ports changed - link stopped. Press Start again.");
    }
}

unsafe fn on_combo_change(app: &mut App, which: usize) {
    let new = combo_text(app.combos[which]);
    if let Some(name) = new.clone() {
        for other in 0..3 {
            if other != which && app.selected[other].as_deref() == Some(name.as_str()) {
                app.selected[other] = None;
                combo_select(app.combos[other], None);
                log_ui(
                    app,
                    &format!(
                        "{} port cleared: {} is already used by the {} port",
                        PORT_NAMES[other], name, PORT_NAMES[which]
                    ),
                );
            }
        }
    }
    let changed = app.selected[which] != new;
    app.selected[which] = new.clone();
    if changed {
        log_ui(
            app,
            &format!(
                "{} port set to {}",
                PORT_NAMES[which],
                new.unwrap_or_else(|| "(not used)".to_string())
            ),
        );
        if app.running {
            stop_engine(app, "Port changed - link stopped. Press Start again.");
        }
    }
}

unsafe fn layout(app: &App) {
    let mut rc: Rect = zeroed();
    GetClientRect(app.hwnd, &mut rc);
    let width = rc.right - rc.left;
    let height = rc.bottom - rc.top;
    let m = 16;
    let label_w = 258;
    let combo_x = m + label_w + 8;
    let combo_w = (width - m - combo_x).max(120);

    MoveWindow(app.h_title, m, 10, width - 2 * m, 20, 1);
    let mut y = 40;
    for i in 0..3 {
        MoveWindow(app.labels[i], m, y + 4, label_w, 20, 1);
        MoveWindow(app.combos[i], combo_x, y, combo_w, 240, 1);
        y += 34;
    }
    MoveWindow(app.h_status, m, y + 4, width - 2 * m, 20, 1);
    y += 32;
    MoveWindow(app.h_start, m, y, 96, 30, 1);
    MoveWindow(app.h_stop, m + 104, y, 96, 30, 1);
    MoveWindow(app.h_refresh, m + 208, y, 120, 30, 1);
    y += 42;
    let log_h = (height - y - m).max(80);
    MoveWindow(app.h_log, m, y, width - 2 * m, log_h, 1);
}

unsafe fn build_ui(app: &mut App) {
    let parent = app.hwnd;
    let instance = app.instance;
    let face = wide("Segoe UI");
    app.font = CreateFontW(
        -15, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
    );
    app.font_bold = CreateFontW(
        -16, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr(),
    );

    let base = WS_CHILD | WS_VISIBLE;

    app.h_title = child(
        instance,
        parent,
        "STATIC",
        "CW-Inject  -  CAT relay with DTR/RTS CW-key injection",
        base,
        ID_TITLE,
    );
    let label_text = [
        "Radio port (Icom, DTR/RTS out):",
        "CAT app port (radio program):",
        "CW key port (DTR/RTS source):",
    ];
    for i in 0..3 {
        app.labels[i] = child(
            instance,
            parent,
            "STATIC",
            label_text[i],
            base,
            ID_LABEL0 + i,
        );
        app.combos[i] = child(
            instance,
            parent,
            "COMBOBOX",
            "",
            base | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST,
            ID_COMBO_RADIO + i,
        );
        SendMessageW(app.combos[i], WM_SETFONT, app.font as usize, 1);
    }
    SendMessageW(app.h_title, WM_SETFONT, app.font_bold as usize, 1);
    for i in 0..3 {
        SendMessageW(app.labels[i], WM_SETFONT, app.font as usize, 1);
    }

    app.h_status = child(instance, parent, "STATIC", "", base, ID_STATUS);
    SendMessageW(app.h_status, WM_SETFONT, app.font as usize, 1);

    app.h_start = child(instance, parent, "BUTTON", "Start", base | WS_TABSTOP, ID_BTN_START);
    app.h_stop = child(instance, parent, "BUTTON", "Stop", base | WS_TABSTOP, ID_BTN_STOP);
    app.h_refresh = child(
        instance,
        parent,
        "BUTTON",
        "Refresh ports",
        base | WS_TABSTOP,
        ID_BTN_REFRESH,
    );
    for h in [app.h_start, app.h_stop, app.h_refresh] {
        SendMessageW(h, WM_SETFONT, app.font as usize, 1);
    }

    // Log box with a sunken edge.
    let edit_style = WS_CHILD
        | WS_VISIBLE
        | WS_VSCROLL
        | ES_MULTILINE
        | ES_AUTOVSCROLL
        | ES_READONLY
        | ES_NOHIDESEL;
    let edit_class = wide("EDIT");
    let empty = wide("");
    app.h_log = CreateWindowExW(
        WS_EX_CLIENTEDGE,
        edit_class.as_ptr(),
        empty.as_ptr(),
        edit_style,
        0,
        0,
        10,
        10,
        parent,
        ID_LOG as HMENU,
        instance,
        null_mut(),
    );
    SendMessageW(app.h_log, WM_SETFONT, app.font as usize, 1);

    // Start with the ports from the last Start, if they still exist.
    app.ports = enum_serial_ports();
    let saved = load_settings();
    for i in 0..3 {
        if let Some(name) = &saved[i] {
            if app.ports.iter().any(|p| p == name) {
                app.selected[i] = Some(name.clone());
            }
        }
        let selected = app.selected[i].clone();
        fill_combo(app.combos[i], &app.ports, selected.as_deref());
    }

    set_status(app);
    update_buttons(app);
    layout(app);

    log_ui(app, "CW-Inject started");
    let text = ports_text(app);
    log_ui(app, &text);
    match settings_path() {
        Some(p) => log_ui(app, &format!("Settings file: {}", p.display())),
        None => log_ui(app, "Settings file: APPDATA is not set, nothing is saved"),
    }
    if app.selected.iter().any(|s| s.is_some()) {
        log_ui(
            app,
            &format!(
                "Loaded ports: radio={} cat={} key={}",
                selected_text(&app.selected[0]),
                selected_text(&app.selected[1]),
                selected_text(&app.selected[2])
            ),
        );
    }
    log_ui(
        app,
        "Key port: the peer's RTS arrives as CTS, the peer's DTR arrives as DSR. \
         Both are copied to the radio port's DTR/RTS.",
    );
}

unsafe fn restore_window(app: &mut App) {
    ShowWindow(app.hwnd, SW_RESTORE);
    ShowWindow(app.hwnd, SW_SHOW);
    SetForegroundWindow(app.hwnd);
    tray_remove(app);
}

unsafe fn minimize_to_tray(app: &mut App) {
    tray_add(app);
    if app.tray {
        ShowWindow(app.hwnd, SW_HIDE);
        log_ui(app, "Minimized to tray - click the CW icon to open the window");
    } else {
        // Without an icon the window could not be reached again, so it stays.
        log_ui(
            app,
            "Could not add the tray icon - the window stays in the taskbar",
        );
    }
}

unsafe fn tray_menu(app: &mut App) {
    let menu = CreatePopupMenu();
    if menu == null_mut() {
        return;
    }
    let show = wide("Show");
    let exit = wide("Exit");
    AppendMenuW(menu, MF_STRING, MENU_SHOW, show.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, MENU_EXIT, exit.as_ptr());

    let mut pt: Point = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(app.hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        app.hwnd,
        null(),
    );
    PostMessageW(app.hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);

    match cmd as usize {
        MENU_SHOW => restore_window(app),
        MENU_EXIT => {
            DestroyWindow(app.hwnd);
        }
        _ => {}
    }
}

unsafe fn on_command(app: &mut App, id: usize, code: u32) {
    match id {
        ID_COMBO_RADIO | ID_COMBO_CAT | ID_COMBO_KEY if code == CBN_SELCHANGE => {
            on_combo_change(app, id - ID_COMBO_RADIO);
        }
        ID_BTN_START => do_start(app),
        ID_BTN_STOP => stop_engine(app, "Stopped by user"),
        ID_BTN_REFRESH => {
            app.ports.clear(); // force a rebuild
            refresh_ports(app);
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_GETMINMAXINFO {
        let info = lp as *mut MinMaxInfo;
        if !info.is_null() {
            (*info).min_track_size = Point { x: 560, y: 440 };
            return 0;
        }
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let app = &mut *ptr;

    match msg {
        WM_SIZE => {
            if wp == SIZE_MINIMIZED {
                minimize_to_tray(app);
            } else {
                layout(app);
            }
            0
        }
        WM_TIMER if wp == TIMER_TICK => {
            refresh_ports(app);
            0
        }
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let code = ((wp >> 16) & 0xFFFF) as u32;
            on_command(app, id, code);
            0
        }
        WM_LOG => {
            drain_log(app);
            0
        }
        WM_TRAY => {
            match lp as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => restore_window(app),
                WM_RBUTTONUP => tray_menu(app),
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_TICK);
            tray_remove(app);
            if let Some(mut engine) = app.engine.take() {
                engine.stop_now();
            }
            app.running = false;
            if !app.font.is_null() {
                DeleteObject(app.font as HGDIOBJ);
                app.font = null_mut();
            }
            if !app.font_bold.is_null() {
                DeleteObject(app.font_bold as HGDIOBJ);
                app.font_bold = null_mut();
            }
            if !app.icon.is_null() {
                DestroyIcon(app.icon);
                app.icon = null_mut();
            }
            PostQuitMessage(0);
            0
        }
        _ => {
            if app.taskbar_message != 0 && msg == app.taskbar_message {
                // Explorer restarted: the tray icon must be added again.
                app.tray = false;
                tray_add(app);
                return 0;
            }
            if app.show_message != 0 && msg == app.show_message {
                // A second copy of the program asked us to show the window.
                restore_window(app);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

fn main() {
    unsafe {
        let instance = GetModuleHandleW(null());
        let icon = make_cw_icon();
        let class_name = wide("CWInjectMainWindow");
        let mut wc: WndClassW = zeroed();
        wc.style = CS_HREDRAW | CS_VREDRAW;
        wc.wnd_proc = Some(wndproc);
        wc.instance = instance;
        wc.icon = icon;
        wc.cursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.background = COLOR_WINDOW_BRUSH as HBRUSH;
        wc.class_name = class_name.as_ptr();
        if RegisterClassW(&wc) == 0 {
            MessageBoxW(
                null_mut(),
                wide("Could not register the window class.").as_ptr(),
                wide("CW Inject by W1VE").as_ptr(),
                0x10,
            );
            return;
        }

        // One copy only: a second copy shows the window of the first one.
        let mutex_name = wide("Local\\CWInjectSingleInstance");
        let _mutex = CreateMutexW(null_mut(), 0, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(class_name.as_ptr(), null());
            if other != null_mut() {
                let show = RegisterWindowMessageW(wide("CWInjectShowWindow").as_ptr());
                PostMessageW(other, show, 0, 0);
            }
            return;
        }

        let state = Box::into_raw(Box::new(App::new(instance, icon)));
        let title = wide("CW Inject by W1VE");
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;

        let mut rc = Rect { left: 0, top: 0, right: 680, bottom: 620 };
        AdjustWindowRectEx(&mut rc, style, 0, WS_EX_CONTROLPARENT);

        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rc.right - rc.left,
            rc.bottom - rc.top,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        );
        if hwnd == null_mut() {
            let _ = Box::from_raw(state);
            MessageBoxW(
                null_mut(),
                wide("Could not create the window.").as_ptr(),
                wide("CW Inject by W1VE").as_ptr(),
                0x10,
            );
            return;
        }

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
        (*state).hwnd = hwnd;
        (*state).taskbar_message = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        (*state).show_message = RegisterWindowMessageW(wide("CWInjectShowWindow").as_ptr());

        build_ui(&mut *state);
        // Keep the tray icon, with its Show/Exit menu, for the whole run.
        tray_add(&mut *state);
        ShowWindow(hwnd, SW_SHOW);
        if IsWindowVisible(hwnd) == 0 {
            // The first ShowWindow call follows the launcher's wish; ask again.
            ShowWindow(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
        UpdateWindow(hwnd);
        SetTimer(hwnd, TIMER_TICK, 1000, null_mut());

        let mut msg: Msg = zeroed();
        loop {
            let res = GetMessageW(&mut msg, null_mut(), 0, 0);
            if res <= 0 {
                break;
            }
            if IsDialogMessageW(hwnd, &mut msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        // Clean up anything that is still open.
        let app = &mut *state;
        if let Some(mut engine) = app.engine.take() {
            engine.stop_now();
        }
        let _ = Box::from_raw(state);
    }
}
