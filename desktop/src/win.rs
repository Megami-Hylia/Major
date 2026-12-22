//! The few Windows calls Major needs beyond Rust and Slint.
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::Once;
use windows_sys::core::{w, BOOL};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, InvalidateRect};
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, VK_ESCAPE, VK_F11};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// None until the event loop has created the native window.
pub fn handle(window: &slint::Window) -> Option<HWND> {
    let slint_handle = window.window_handle();
    let handle = slint_handle.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

pub fn system_is_dark() -> bool {
    let (mut value, mut size) = (1u32, 4u32);
    let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let result = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, path, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, null_mut(), &mut value as *mut _ as _, &mut size)
    };
    result == 0 && value == 0
}

pub fn dark_title_bar(window: HWND, dark: bool) {
    let value = dark as BOOL;
    unsafe { DwmSetWindowAttribute(window, 20, &value as *const _ as _, 4) };
}

/// Top-left corner that centers a window of this logical size (plus its frame) on the main screen.
pub fn centered(width: f32, height: f32) -> slint::PhysicalPosition {
    let mut area = RECT::default();
    let scale = unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut _ as _, 0);
        GetDpiForSystem() as f32 / 96.0
    };
    let place = |start: i32, end: i32, size: f32| (start + (end - start - (size * scale) as i32) / 2).max(start);
    slint::PhysicalPosition::new(place(area.left, area.right, width + 16.0), place(area.top, area.bottom, height + 39.0))
}

/// Makes `child` a modal dialog of `owner`, centered on it. Call `release` before closing it.
pub fn make_modal(owner: HWND, child: HWND) {
    unsafe {
        SetWindowLongPtrW(child, GWLP_HWNDPARENT, owner as isize);
        EnableWindow(owner, 0);
        let (mut a, mut b) = (RECT::default(), RECT::default());
        GetWindowRect(owner, &mut a);
        GetWindowRect(child, &mut b);
        let x = a.left + (a.right - a.left - (b.right - b.left)) / 2;
        let y = a.top + (a.bottom - a.top - (b.bottom - b.top)) / 2;
        SetWindowPos(child, null_mut(), x, y.max(0), 0, 0, SWP_NOSIZE | SWP_NOZORDER);
        SetForegroundWindow(child);
    }
}

pub fn release(owner: HWND) {
    unsafe {
        EnableWindow(owner, 1);
        SetForegroundWindow(owner);
    }
}

/// Follows theme changes and Windows shutdown, which Slint does not report.
pub fn watch_system(window: HWND) {
    unsafe extern "system" fn watch(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        match message {
            WM_SETTINGCHANGE => crate::ui(|app| app.system_theme_changed()),
            WM_ENDSESSION if w != 0 => crate::App::session_ending(),
            _ => {}
        }
        DefSubclassProc(window, message, w, l)
    }
    unsafe { SetWindowSubclass(window, Some(watch), 1, 0) };
}

/// The native window UxPlay draws the Apple video in.
pub struct VideoHost(pub HWND);

impl VideoHost {
    pub fn new(parent: HWND) -> io::Result<Self> {
        unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            // Without a key repeat: F11 and Esc also work with the focus on the video.
            if message == WM_KEYDOWN && l & 0x4000_0000 == 0 {
                match w as u16 {
                    VK_F11 => crate::ui(|app| app.toggle_fullscreen()),
                    VK_ESCAPE => crate::ui(|app| app.leave_fullscreen()),
                    _ => {}
                }
            }
            DefWindowProcW(window, message, w, l)
        }
        static REGISTER: Once = Once::new();
        let class = w!("MajorAirPlayCanvas");
        unsafe {
            let instance = GetModuleHandleW(null());
            REGISTER.call_once(|| {
                RegisterClassExW(&WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(procedure),
                    hInstance: instance,
                    hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                    hbrBackground: CreateSolidBrush(0x121110),
                    lpszClassName: class,
                    ..Default::default()
                });
            });
            let window = CreateWindowExW(0, class, w!("Schermo iPhone/iPad"), WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, 1, 1, parent, null_mut(), instance, null());
            if window.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(VideoHost(window))
        }
    }
    pub fn place(&self, x: i32, y: i32, width: i32, height: i32) {
        unsafe { MoveWindow(self.0, x, y, width.max(1), height.max(1), 1) };
    }
    pub fn show(&self, visible: bool) {
        unsafe { ShowWindow(self.0, if visible { SW_SHOWNA } else { SW_HIDE }) };
    }
    pub fn clear(&self) {
        unsafe { InvalidateRect(self.0, null(), 1) };
    }
}

/// Closing it ends every process inside: nothing survives Major, not even if it is killed.
pub struct Job(HANDLE);
unsafe impl Send for Job {}

impl Job {
    pub fn new() -> io::Result<Self> {
        unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(job);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of_val(&limits) as u32;
            if SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, &limits as *const _ as _, size) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }
    pub fn add(&self, process: &impl AsRawHandle) -> io::Result<()> {
        match unsafe { AssignProcessToJobObject(self.0, process.as_raw_handle() as HANDLE) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub fn wait(process: &impl AsRawHandle, milliseconds: u32) -> bool {
    unsafe { WaitForSingleObject(process.as_raw_handle() as HANDLE, milliseconds) == WAIT_OBJECT_0 }
}

pub fn terminate(process: &OwnedHandle) {
    unsafe { TerminateProcess(process.as_raw_handle() as HANDLE, 1) };
}

/// Asks the windows of a process to close, as clicking their X does. False when it has none.
pub fn close_windows(process: u32) -> bool {
    struct Search(u32, bool);
    unsafe extern "system" fn each(window: HWND, search: LPARAM) -> BOOL {
        let search = &mut *(search as *mut Search);
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        if owner == search.0 && IsWindowVisible(window) != 0 {
            search.1 |= PostMessageW(window, WM_CLOSE, 0, 0) != 0;
        }
        1
    }
    let mut search = Search(process, false);
    unsafe { EnumWindows(Some(each), &mut search as *mut _ as LPARAM) };
    search.1
}

/// Encrypts for the current Windows user.
pub fn protect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    crypt(bytes, |input, output| unsafe {
        CryptProtectData(input, w!("Major receiver"), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, output)
    })
}

pub fn unprotect(bytes: &[u8]) -> io::Result<Vec<u8>> {
    crypt(bytes, |input, output| unsafe {
        CryptUnprotectData(input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, output)
    })
}

fn crypt(bytes: &[u8], call: impl Fn(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> BOOL) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    if call(&input, &mut output) == 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as *mut c_void);
        Ok(result)
    }
}

pub fn now() -> SYSTEMTIME {
    let mut time = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut time) };
    time
}

pub fn clock() -> String {
    let t = now();
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}
