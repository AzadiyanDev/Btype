use crate::injector::{
    is_terminal_class_or_exe, resolve_settle_delay_ms, DisplayServer, InjectionMode,
    InjectionNotice, InjectionNoticeKind, InjectionRequest,
};
use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VK_CONTROL, VK_INSERT, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIB: u32 = 8;
const VK_V: u16 = 0x56;

/// Executes Windows 10/11 OS text injection with full UTF-16 BMP+surrogate `SendInput`,
/// terminal paste detection, 5-step atomic Clipboard-Swap, and UIPI elevation detection.
pub fn inject(req: &InjectionRequest) -> Option<InjectionNotice> {
    let fg_hwnd = unsafe { GetForegroundWindow() };
    if fg_hwnd.is_null() {
        let _ = write_clipboard_with_exclusions(&req.text);
        return None;
    }

    let mut fg_pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(fg_hwnd, &mut fg_pid);
    }
    if fg_pid == std::process::id() {
        // Never self-inject into Btype Studio / Overlay
        return None;
    }

    let fg_exe = query_process_exe(fg_pid).unwrap_or_default();
    let is_terminal = req.force_terminal_paste || is_terminal_class_or_exe(&fg_exe);

    wait_for_modifiers_released(Duration::from_millis(150));

    let utf16_units: Vec<u16> = req.text.encode_utf16().collect();
    let prefer_unicode_sendinput = req.mode == InjectionMode::AutoType
        && !is_terminal
        && utf16_units.len() <= 256
        && !req.text.contains('\n')
        && !req.text.contains('\r');

    if prefer_unicode_sendinput {
        if send_unicode_utf16(&utf16_units) {
            return None;
        }
        // `SendInput` returned < expected -> likely UIPI admin-elevated target window!
        let _ = write_clipboard_with_exclusions(&req.text);
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::UipiBlocked,
            message: "Admin window detected — text copied, press Ctrl+V.".into(),
        });
    }

    // 5-Step Clipboard-Swap path (Clipboard-Safe, bursts > 32 chars, multi-line, or terminals).
    inject_via_clipboard_swap(req, fg_hwnd, is_terminal, &utf16_units)
}

fn inject_via_clipboard_swap(
    req: &InjectionRequest,
    initial_hwnd: HWND,
    is_terminal: bool,
    utf16_units: &[u16],
) -> Option<InjectionNotice> {
    // Step 1: Snapshot & binary/file-drop protection (`CF_HDROP` or `CF_DIB` without text).
    if has_non_restorable_clipboard() {
        // Never clobber file drops; fall back to direct SendInput if single-line
        if !req.text.contains('\n') && send_unicode_utf16(utf16_units) {
            return None;
        }
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::ClipboardPreservedBinary,
            message: "Preserved file/image on clipboard instead of overwriting it.".into(),
        });
    }
    let previous_text = read_clipboard_unicode_text();

    // Step 2: Write UTF-16 payload with Windows clipboard history/cloud exclusion hints.
    let Ok(seq_after_write) = write_clipboard_with_exclusions(&req.text) else {
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::UipiBlocked,
            message: "Clipboard is busy — text remains available in Btype.".into(),
        });
    };

    // Step 3: Focus & modifier guard + send paste chord.
    wait_for_modifiers_released(Duration::from_millis(150));
    let current_hwnd = unsafe { GetForegroundWindow() };
    if current_hwnd.is_null() {
        conditional_restore_win32(previous_text.as_deref(), seq_after_write);
        return None;
    }
    let mut current_pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(current_hwnd, &mut current_pid);
    }
    if current_pid == std::process::id() || current_hwnd != initial_hwnd {
        conditional_restore_win32(previous_text.as_deref(), seq_after_write);
        return None;
    }

    let paste_ok = if is_terminal {
        send_shift_insert()
    } else {
        send_ctrl_v()
    };

    if !paste_ok {
        // UIPI blocked paste — keep dictated text on clipboard so user can press Ctrl+V!
        return Some(InjectionNotice {
            kind: InjectionNoticeKind::UipiBlocked,
            message: "Admin window detected — text copied, press Ctrl+V.".into(),
        });
    }

    // Step 4: Settle delay (`120 ms` default or `60..=400 ms` override).
    let settle_ms = resolve_settle_delay_ms(req.clipboard_restore_delay_ms, DisplayServer::Windows);
    thread::sleep(Duration::from_millis(settle_ms));

    // Step 5: Sequence-number guarded conditional restore.
    conditional_restore_win32(previous_text.as_deref(), seq_after_write);
    None
}

fn send_unicode_utf16(units: &[u16]) -> bool {
    if units.is_empty() {
        return true;
    }
    let mut inputs = Vec::with_capacity(units.len() * 2);
    for &unit in units {
        inputs.push(make_unicode_input(unit, 0));
        inputs.push(make_unicode_input(unit, KEYEVENTF_KEYUP));
    }
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    sent as usize == inputs.len()
}

fn send_ctrl_v() -> bool {
    let inputs = [
        make_vk_input(VK_CONTROL, 0),
        make_vk_input(VK_V, 0),
        make_vk_input(VK_V, KEYEVENTF_KEYUP),
        make_vk_input(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    sent as usize == inputs.len()
}

fn send_shift_insert() -> bool {
    let inputs = [
        make_vk_input(VK_SHIFT, 0),
        make_vk_input(VK_INSERT, 0),
        make_vk_input(VK_INSERT, KEYEVENTF_KEYUP),
        make_vk_input(VK_SHIFT, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    sent as usize == inputs.len()
}

fn make_unicode_input(scan: u16, extra_flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: scan,
                dwFlags: KEYEVENTF_UNICODE | extra_flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn make_vk_input(vk: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn wait_for_modifiers_released(timeout: Duration) {
    let vks = [VK_MENU, VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN];
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let any_down = vks
            .iter()
            .any(|&vk| (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0);
        if !any_down {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn query_process_exe(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle: HANDLE = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 || len == 0 {
        return None;
    }
    let os = OsString::from_wide(&buf[..len as usize]);
    Some(os.to_string_lossy().to_string())
}

fn open_clipboard_with_retry() -> bool {
    for _ in 0..5 {
        if unsafe { OpenClipboard(null_mut()) } != 0 {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

fn has_non_restorable_clipboard() -> bool {
    unsafe {
        let has_hdrop = IsClipboardFormatAvailable(CF_HDROP) != 0;
        let has_dib = IsClipboardFormatAvailable(CF_DIB) != 0;
        let has_text = IsClipboardFormatAvailable(CF_UNICODETEXT) != 0;
        has_hdrop || (has_dib && !has_text)
    }
}

fn read_clipboard_unicode_text() -> Option<String> {
    if !open_clipboard_with_retry() {
        return None;
    }
    let result = unsafe {
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            None
        } else {
            let ptr = GlobalLock(handle as HGLOBAL) as *const u16;
            if ptr.is_null() {
                None
            } else {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = String::from_utf16_lossy(slice);
                GlobalUnlock(handle as HGLOBAL);
                Some(text)
            }
        }
    };
    unsafe {
        CloseClipboard();
    }
    result
}

fn write_clipboard_with_exclusions(text: &str) -> Result<u32, ()> {
    if !open_clipboard_with_retry() {
        return Err(());
    }
    let result = unsafe {
        if EmptyClipboard() == 0 {
            Err(())
        } else {
            let mut utf16: Vec<u16> = text.encode_utf16().collect();
            utf16.push(0);
            let byte_len = utf16.len() * size_of::<u16>();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                Err(())
            } else {
                let ptr = GlobalLock(hmem) as *mut u16;
                if ptr.is_null() {
                    Err(())
                } else {
                    copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
                    GlobalUnlock(hmem);
                    if SetClipboardData(CF_UNICODETEXT, hmem as HANDLE).is_null() {
                        Err(())
                    } else {
                        set_dword_exclusion("ExcludeClipboardContentFromMonitorProcessing", 1);
                        set_dword_exclusion("CanIncludeInClipboardHistory", 0);
                        set_dword_exclusion("CanUploadToCloudClipboard", 0);
                        Ok(())
                    }
                }
            }
        }
    };
    unsafe {
        CloseClipboard();
    }
    result.map(|_| unsafe { GetClipboardSequenceNumber() })
}

unsafe fn set_dword_exclusion(format_name: &str, value: u32) {
    let wide: Vec<u16> = format_name.encode_utf16().chain(Some(0)).collect();
    let fmt = RegisterClipboardFormatW(wide.as_ptr());
    if fmt == 0 {
        return;
    }
    let hmem = GlobalAlloc(GMEM_MOVEABLE, size_of::<u32>());
    if hmem.is_null() {
        return;
    }
    let ptr = GlobalLock(hmem) as *mut u32;
    if !ptr.is_null() {
        *ptr = value;
        GlobalUnlock(hmem);
        let _ = SetClipboardData(fmt, hmem as HANDLE);
    }
}

fn conditional_restore_win32(previous_text: Option<&str>, expected_seq: u32) {
    let current_seq = unsafe { GetClipboardSequenceNumber() };
    if current_seq != expected_seq {
        // User or another app changed clipboard during settle window — do not overwrite!
        return;
    }
    match previous_text {
        Some(prev) => {
            let _ = write_clipboard_with_exclusions(prev);
        }
        None => {
            if open_clipboard_with_retry() {
                unsafe {
                    let _ = EmptyClipboard();
                    CloseClipboard();
                }
            }
        }
    }
}
