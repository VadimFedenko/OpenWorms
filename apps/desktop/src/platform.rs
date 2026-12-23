// SPDX-License-Identifier: 0BSD
//! Native I/O stays on the UI thread, outside the playback library.
use super::bindings::{Chord, WHEEL_DOWN, WHEEL_UP};
pub(crate) mod surface;
pub(crate) mod association;
use ow_scene::Language;
use std::{
    cell::{Cell, RefCell},
    ffi::{OsStr, OsString},
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
            LibraryLoader::GetModuleHandleW,
            Threading::*,
        },
        UI::{
            Controls::Dialogs::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

pub enum Event {
    Character(char),
    Key(Chord, bool),
    KeyUp(u16),
    LostFocus,
    MouseLeave,
    Down(Chord, i32, i32),
    Up(Chord, i32),
    MouseMove(i32, i32),
    Motion(i32, i32, u16),
    MouseWheel {
        chord: Chord,
        delta: i32,
        client_position: (i32, i32),
    },
    Open(PathBuf),
    Paint,
    CloseViewer,
}
thread_local! {static WINDOW_EVENT_QUEUE:RefCell<Vec<Event>>=const{RefCell::new(Vec::new())};}
fn push(event: Event) {
    WINDOW_EVENT_QUEUE.with_borrow_mut(|q| q.push(event));
}

fn nul_terminated_utf16(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}
pub fn alert(window: HWND, text: &str, language: &Language) {
    message(window, text, language, MB_ICONERROR);
}
pub fn information(window: HWND, text: &str, language: &Language) {
    message(window, text, language, MB_ICONINFORMATION);
}
fn message(window: HWND, text: &str, language: &Language, icon: u32) {
    // SAFETY: strings live through the synchronous dialog.
    unsafe {
        MessageBoxW(
            window,
            nul_terminated_utf16(text).as_ptr(),
            nul_terminated_utf16(language.text("app.title")).as_ptr(),
            icon,
        );
    }
}

pub fn confirm_graphics_program(window: HWND, name: &str, language: &Language) -> bool {
    let title = nul_terminated_utf16(language.text("dialog.program_title"));
    let body = nul_terminated_utf16(language.message("dialog.program_consent", &[("name", name)]));
    // SAFETY: both UTF-16 strings live until the owned dialog returns.
    unsafe {
        MessageBoxW(
            window,
            body.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
}

/// Native popup, anchored to the client point where the button was released.
pub fn file_menu(hwnd: HWND, x: i32, y: i32, path: &Path) -> io::Result<()> {
    let mut point = POINT { x, y };
    // SAFETY: this is the owning UI thread. TrackPopupMenu runs synchronously
    // and returns a command ID instead of forwarding it into the player's loop.
    unsafe {
        if ClientToScreen(hwnd, &mut point) == 0 {
            return Err(io::Error::last_os_error());
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return Err(io::Error::last_os_error());
        }
        if AppendMenuW(menu, MF_STRING, 1, w!("Open in Folder")) == 0 {
            let error = io::Error::last_os_error();
            DestroyMenu(menu);
            return Err(error);
        }
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        if choice != 1 {
            return Ok(());
        }
    }
    reveal_recording(path)
}
fn reveal_recording(path: &Path) -> io::Result<()> {
    let path = nul_terminated_utf16(std::path::absolute(path)?);
    // SAFETY: COM is balanced on this thread. With cidl=0 the shell selects
    // the item identified by the absolute PIDL in its parent folder.
    unsafe {
        let status = CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        if status < 0 {
            return Err(io::Error::other(format!("COM error 0x{status:08X}")));
        }
        let mut item = null_mut();
        let mut result = SHParseDisplayName(path.as_ptr(), null_mut(), &mut item, 0, null_mut());
        if result >= 0 && !item.is_null() {
            result = SHOpenFolderAndSelectItems(item, 0, null(), 0);
            CoTaskMemFree(item.cast());
        }
        CoUninitialize();
        if result < 0 || item.is_null() {
            return Err(io::Error::other(format!("Shell error 0x{result:08X}")));
        }
    }
    Ok(())
}

pub fn prompt_for_game_folder(window: HWND, language: &Language) -> io::Result<Option<PathBuf>> {
    let prompt = nul_terminated_utf16(language.text("dialog.game_folder"));
    let mut display_name = [0u16; MAX_PATH as usize];
    let mut path = vec![0u16; 32768];
    let info = BROWSEINFOW {
        hwndOwner: window,
        pszDisplayName: display_name.as_mut_ptr(),
        lpszTitle: prompt.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_EDITBOX | BIF_NEWDIALOGSTYLE | BIF_NONEWFOLDERBUTTON,
        ..Default::default()
    };
    // SAFETY: this is the UI thread, its COM initialization is balanced,
    // and both buffers outlive the dialog. The shell owns the PIDL until freed.
    unsafe {
        let status = CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        if status < 0 {
            return Err(io::Error::other(format!("COM error 0x{status:08X}")));
        }
        let item = SHBrowseForFolderW(&info);
        if item.is_null() {
            CoUninitialize();
            return Ok(None);
        }
        let found = SHGetPathFromIDListEx(item, path.as_mut_ptr(), path.len() as u32, 0);
        CoTaskMemFree(item.cast());
        CoUninitialize();
        if found == 0 {
            return Err(io::Error::other(
                "the selected item is not a filesystem folder",
            ));
        }
    }
    let len = path.iter().position(|&x| x == 0).unwrap_or(path.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&path[..len]))))
}

#[derive(Clone, Copy)]
pub enum FileDialogPurpose {
    OpenReplay,
    OpenGraphics,
    SaveMapshot,
}

pub fn choose_file(
    window: HWND,
    root: &Path,
    purpose: FileDialogPurpose,
    language: &Language,
) -> Option<PathBuf> {
    let (directory, label, pattern, extension, file_check) = match purpose {
        FileDialogPurpose::OpenReplay => (
            "",
            "dialog.replay",
            "*.WAgame",
            w!("WAgame"),
            OFN_FILEMUSTEXIST,
        ),
        FileDialogPurpose::OpenGraphics => (
            "",
            "dialog.graphics",
            "*.zip;pack.toml",
            w!("zip"),
            OFN_FILEMUSTEXIST,
        ),
        FileDialogPurpose::SaveMapshot => (
            "SavedLevels",
            "dialog.mapshot",
            "*.png",
            w!("png"),
            OFN_OVERWRITEPROMPT,
        ),
    };
    let mut name = vec![0u16; 32768];
    let directory = root.join(directory);
    if matches!(purpose, FileDialogPurpose::SaveMapshot) {
        let _ = std::fs::create_dir_all(&directory);
    }
    let dir = directory.is_dir().then(|| nul_terminated_utf16(&directory));
    let filter = nul_terminated_utf16(format!("{}\0{pattern}\0", language.text(label)));
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: window,
        lpstrFile: name.as_mut_ptr(),
        nMaxFile: name.len() as u32,
        lpstrInitialDir: dir.as_ref().map_or(null(), |dir| dir.as_ptr()),
        lpstrFilter: filter.as_ptr(),
        lpstrDefExt: extension,
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY | file_check,
        ..Default::default()
    };
    // SAFETY: the dialog owns no buffers and returns before they go out of scope.
    let ok = unsafe {
        match purpose {
            FileDialogPurpose::OpenReplay => GetOpenFileNameW(&mut dialog),
            FileDialogPurpose::OpenGraphics => GetOpenFileNameW(&mut dialog),
            FileDialogPurpose::SaveMapshot => GetSaveFileNameW(&mut dialog),
        }
    };
    if ok == 0 {
        let code = unsafe { CommDlgExtendedError() };
        if code != 0 {
            alert(
                window,
                &language.message("dialog.error", &[("code", &code.to_string())]),
                language,
            );
        }
        return None;
    }
    let len = name.iter().position(|&x| x == 0)?;
    Some(PathBuf::from(OsString::from_wide(&name[..len])))
}

thread_local! {
    static CLIP: Cell<Option<[i32; 4]>> = const { Cell::new(None) };
}

fn relative() -> bool {
    CLIP.get().is_some()
}

pub(super) fn release_pointer() {
    if CLIP.take().is_some() {
        unsafe {
            ClipCursor(null());
            SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
        }
    }
}

// Read once: a queued move from our own warp then has zero displacement.
fn read_motion(hwnd: HWND, buttons: u16) {
    let Some([l, t, r, b]) = CLIP.get() else {
        return;
    };
    let (x, y) = ((l + r) / 2, (t + b) / 2);
    let mut p = POINT::default();
    unsafe {
        if GetForegroundWindow() == hwnd
            && GetCursorPos(&mut p) != 0
            && (p.x, p.y) != (x, y)
            && SetCursorPos(x, y) != 0
        {
            push(Event::Motion(p.x - x, p.y - y, buttons));
        }
    }
}

pub struct PointerCapture;
impl Drop for PointerCapture {
    fn drop(&mut self) {
        release_pointer();
    }
}
impl PointerCapture {
    pub fn relative(&self) -> bool {
        relative()
    }

    pub fn sync(&self, window: &Window, [l, t, r, b]: [i32; 4]) {
        let mut origin = POINT::default();
        unsafe {
            if l >= r
                || t >= b
                || !window.foreground()
                || IsIconic(window.handle) != 0
                || IsWindowEnabled(window.handle) == 0
                || GetFocus() != window.handle
                || ClientToScreen(window.handle, &mut origin) == 0
            {
                release_pointer();
                return;
            }
            let mut clip = RECT {
                left: l + origin.x,
                top: t + origin.y,
                right: r + origin.x,
                bottom: b + origin.y,
            };
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(MonitorFromRect(&clip, MONITOR_DEFAULTTONULL), &mut info) == 0 {
                release_pointer();
                return;
            }
            let m = info.rcMonitor;
            clip.left = clip.left.max(m.left);
            clip.right = clip.right.min(m.right);
            clip.top = clip.top.max(m.top);
            clip.bottom = clip.bottom.min(m.bottom);
            if clip.right - clip.left < 2 || clip.bottom - clip.top < 2 {
                release_pointer();
                return;
            }
            let next = [clip.left, clip.top, clip.right, clip.bottom];
            if CLIP.get() == Some(next) {
                return;
            }
            if ClipCursor(&clip) == 0 {
                release_pointer();
                return;
            }
            CLIP.set(Some(next));
            if SetCursorPos((clip.left + clip.right) / 2, (clip.top + clip.bottom) / 2) == 0 {
                release_pointer();
                return;
            }
            SetCursor(null_mut());
        }
    }
}

// SAFETY: Windows invokes this on the creating thread. The queue is borrowed
// only while pushing, never across a re-entrant Windows call.
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = lp as i16 as i32;
    let y = (lp >> 16) as i16 as i32;
    unsafe {
        match msg {
            WM_CLOSE => push(Event::CloseViewer),
            WM_PAINT => {
                ValidateRect(hwnd, null());
                push(Event::Paint);
            }
            WM_SIZE => push(Event::Paint),
            WM_ERASEBKGND => return 1,
            WM_GETMINMAXINFO => {
                let limits = &mut *(lp as *mut MINMAXINFO);
                limits.ptMinTrackSize = POINT { x: 320, y: 240 };
            }
            WM_SYSKEYDOWN if wp as u16 == VK_F4 => {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            WM_CHAR => {
                if let Some(c) = char::from_u32(wp as u32) {
                    push(Event::Character(c));
                }
            }
            WM_KILLFOCUS => {
                release_pointer();
                push(Event::LostFocus);
            }
            WM_ACTIVATEAPP if wp == 0 => {
                release_pointer();
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            WM_ENTERSIZEMOVE | WM_DESTROY | WM_CANCELMODE => {
                release_pointer();
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            WM_SETCURSOR if lp as u16 == HTCLIENT as u16 && relative() => {
                SetCursor(null_mut());
                return 1;
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                let key = if (lp >> 16) & 0xff == 0x29 {
                    VK_OEM_3
                } else {
                    wp as u16
                };
                if matches!(msg, WM_KEYUP | WM_SYSKEYUP) {
                    push(Event::KeyUp(key));
                } else {
                    push(Event::Key(
                        crate::bindings::current_chord(key),
                        lp & (1 << 30) != 0,
                    ));
                }
            }
            WM_DROPFILES => {
                let drop = wp as HDROP;
                let mut file = vec![0u16; 32768];
                let len = DragQueryFileW(drop, 0, file.as_mut_ptr(), file.len() as u32) as usize;
                DragFinish(drop);
                if len > 0 && len < file.len() {
                    push(Event::Open(OsString::from_wide(&file[..len]).into()));
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                read_motion(hwnd, wp as u16);
                SetCapture(hwnd);
                let key = match msg {
                    WM_LBUTTONDOWN => VK_LBUTTON,
                    WM_RBUTTONDOWN => VK_RBUTTON,
                    _ => VK_MBUTTON,
                };
                push(Event::Down(crate::bindings::current_chord(key), x, y));
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                read_motion(hwnd, wp as u16);
                if wp & 0x13 == 0 {
                    ReleaseCapture();
                }
                let key = match msg {
                    WM_LBUTTONUP => VK_LBUTTON,
                    WM_RBUTTONUP => VK_RBUTTON,
                    _ => VK_MBUTTON,
                };
                push(Event::Up(crate::bindings::current_chord(key), x));
            }
            WM_MOUSEMOVE if relative() => read_motion(hwnd, wp as u16),
            WM_MOUSEMOVE => {
                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                });
                push(Event::MouseMove(x, y));
            }
            windows_sys::Win32::UI::Controls::WM_MOUSELEAVE => push(Event::MouseLeave),
            WM_MOUSEWHEEL => {
                let mut p = POINT { x, y };
                ScreenToClient(hwnd, &mut p);
                let delta = (wp >> 16) as i16 as i32;
                let key = if delta > 0 { WHEEL_UP } else { WHEEL_DOWN };
                push(Event::MouseWheel {
                    chord: crate::bindings::current_chord(key),
                    delta,
                    client_position: (p.x, p.y),
                });
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    0
}

pub struct Window {
    gpu: Option<surface::Display>,
    pub handle: HWND,
    rect: Option<RECT>,
    pub font: HFONT,
    timer: HANDLE,
}
impl Window {
    pub fn new(language: &Language, width: i32, height: i32) -> io::Result<Self> {
        // SAFETY: class data contains only static pointers. All window handles
        // are used on this thread until Drop.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance = GetModuleHandleW(null());
            // Shared handles live with the executable. Load the small frame separately
            // so the title bar uses the hand-drawn 16/24 px artwork.
            let icon = |size| {
                LoadImageW(
                    instance,
                    std::ptr::without_provenance(1),
                    IMAGE_ICON,
                    size,
                    size,
                    LR_SHARED,
                )
            };
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                hIcon: icon(GetSystemMetrics(SM_CXICON)),
                hIconSm: icon(GetSystemMetrics(SM_CXSMICON)),
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: w!("OpenWormsReplay"),
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 {
                return Err(io::Error::last_os_error());
            }
            let width = width.min(GetSystemMetrics(SM_CXSCREEN) - 40).max(1);
            let height = height.min(GetSystemMetrics(SM_CYSCREEN) - 80).max(1);
            let handle = CreateWindowExW(
                WS_EX_ACCEPTFILES,
                class.lpszClassName,
                nul_terminated_utf16(language.text("app.title")).as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width,
                height,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let font = CreateFontW(
                -14,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET.into(),
                0,
                0,
                CLEARTYPE_QUALITY.into(),
                0,
                w!("Segoe UI"),
            );
            Ok(Self {
                gpu: surface::Display::new(handle, instance),
                handle,
                rect: None,
                font,
                timer: CreateWaitableTimerExW(
                    null(),
                    null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                ),
            })
        }
    }

    pub fn show(&self, path: Option<(&Path, &str)>, language: &Language) {
        let app = language.text("app.title");
        let title = path.map_or_else(
            || app.to_owned(),
            |(path, context)| {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                language.message(
                    "app.replay_title",
                    &[("app", app), ("context", context), ("name", &name)],
                )
            },
        );
        unsafe {
            SetWindowTextW(self.handle, nul_terminated_utf16(title).as_ptr());
            ShowWindow(self.handle, SW_SHOW);
        }
    }

    pub fn foreground(&self) -> bool {
        // SAFETY: this only compares the current foreground HWND with our own.
        unsafe { GetForegroundWindow() == self.handle }
    }

    pub fn minimize(&self) {
        unsafe {
            ShowWindow(self.handle, SW_MINIMIZE);
        }
    }

    pub fn size(&self) -> (i32, i32) {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.handle, &mut r);
        }
        (r.right, r.bottom)
    }

    pub fn fullscreen(&mut self) {
        unsafe {
            let (style, r) = if let Some(old) = self.rect.take() {
                (WS_OVERLAPPEDWINDOW, old)
            } else {
                let mut r = RECT::default();
                GetWindowRect(self.handle, &mut r);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(
                    MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST),
                    &mut info,
                ) == 0
                {
                    return;
                }
                self.rect = Some(r);
                (WS_POPUP, info.rcMonitor)
            };
            SetWindowLongW(self.handle, GWL_STYLE, (style | WS_VISIBLE) as i32);
            SetWindowPos(
                self.handle,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_FRAMECHANGED | SWP_NOZORDER,
            );
        }
    }

    pub fn events(&self) -> Vec<Event> {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    return vec![Event::CloseViewer];
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        WINDOW_EVENT_QUEUE.with_borrow_mut(std::mem::take)
    }

    pub fn display_refresh_rate(&self) -> u32 {
        // SAFETY: release the DC on this same UI thread.
        unsafe {
            let dc = GetDC(self.handle);
            if dc.is_null() {
                return 60;
            }
            let rate = GetDeviceCaps(dc, VREFRESH as i32);
            ReleaseDC(self.handle, dc);
            if rate > 1 { rate as u32 } else { 60 }
        }
    }

    pub fn wait_frame(&self, remaining: std::time::Duration) {
        if remaining.is_zero() {
            return;
        }
        let due = -(remaining.as_nanos().div_ceil(100) as i64);
        // SAFETY: the unnamed timer belongs to this window. A queued UI
        // message wakes the same wait even at very low requested FPS.
        unsafe {
            if !self.timer.is_null() && SetWaitableTimer(self.timer, &due, 0, None, null(), 0) != 0
            {
                MsgWaitForMultipleObjectsEx(1, &self.timer, 1000, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                return;
            }
        }
        self.wait_for_input_or_timeout(remaining.as_millis().max(1) as u32);
    }

    pub fn wait_for_input_or_timeout(&self, timeout_ms: u32) {
        unsafe {
            MsgWaitForMultipleObjectsEx(0, null(), timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }

    pub fn present(
        &self,
        pixels: &[u32],
        source: (usize, usize),
        height: i32,
        overlay: bool,
        paint: impl FnOnce(HDC),
    ) {
        let (w, h) = self.size();
        if w <= 0
            || h <= 0
            || height <= 0
            || source.0.checked_mul(source.1) != Some(pixels.len())
            || pixels.is_empty()
        {
            return;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: source.0 as i32,
                biHeight: -(source.1 as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a complete top-down 32-bit image is borrowed for this call.
        // Restore the original GDI objects before releasing the back buffer.
        unsafe {
            let screen = GetDC(self.handle);
            if screen.is_null() {
                return;
            }
            let dc = CreateCompatibleDC(screen);
            // Keep only the controls double buffered unless a popup overlaps the game.
            let offset = if overlay { 0 } else { height };
            let bitmap = CreateCompatibleBitmap(screen, w, h - offset);
            if !dc.is_null() && !bitmap.is_null() {
                let old = SelectObject(dc, bitmap);
                let font = SelectObject(dc, self.font);
                SetBkMode(dc, TRANSPARENT as i32);
                StretchDIBits(
                    if overlay { dc } else { screen },
                    0,
                    0,
                    w,
                    height,
                    0,
                    0,
                    source.0 as i32,
                    source.1 as i32,
                    pixels.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                SetViewportOrgEx(dc, 0, -offset, null_mut());
                paint(dc);
                BitBlt(screen, 0, offset, w, h - offset, dc, 0, offset, SRCCOPY);
                SelectObject(dc, font);
                SelectObject(dc, old);
            }
            DeleteObject(bitmap);
            DeleteDC(dc);
            ReleaseDC(self.handle, screen);
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        // The raw Win32 handle must outlive the swap chain.
        self.gpu.take();
        unsafe {
            if !self.timer.is_null() {
                CloseHandle(self.timer);
            }
            DeleteObject(self.font);
            DestroyWindow(self.handle);
        }
    }
}
