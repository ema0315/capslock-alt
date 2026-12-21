use crate::{keyboard, settings, startup};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::LazyLock;
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{
            Controls::{BST_CHECKED, BST_UNCHECKED, CheckDlgButton, IsDlgButtonChecked},
            Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled, SetFocus},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const TRAY_MESSAGE: u32 = WM_APP + 1;
const OPEN_SETTINGS: i32 = 10;
const EXIT: i32 = 11;
const DELAY_FIELD: i32 = 100;
const STARTUP_CHECK: i32 = 101;
const ENABLED_CHECK: i32 = 102;

static TASKBAR_CREATED: LazyLock<u32> =
    LazyLock::new(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });

pub fn run() {
    unsafe {
        let mutex = CreateMutexW(null(), 0, w!("Local\\capslock-alt"));
        if mutex.is_null() {
            error(null_mut(), w!("起動できませんでした。"));
            return;
        }
        let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
        let _guard = OwnedHandle::from_raw_handle(mutex);
        if already_running {
            return;
        }

        let instance = GetModuleHandleW(null());
        // The hidden settings dialog also owns the notification icon.
        let hwnd = CreateDialogParamW(instance, w!("SETTINGS"), null_mut(), Some(dialog_proc), 0);
        if hwnd.is_null() || !tray_icon(hwnd, NIM_ADD) {
            error(null_mut(), w!("通知領域にアイコンを作成できませんでした。"));
            return;
        }

        if keyboard::set_enabled(settings::enabled_on_start()).is_err() {
            error(hwnd, w!("キーボードの監視を開始できませんでした。"));
        } else {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if IsDialogMessageW(hwnd, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let _ = keyboard::set_enabled(false);
        }
        tray_icon(hwnd, NIM_DELETE);
        DestroyWindow(hwnd);
    }
}

fn tray_icon(hwnd: HWND, action: NOTIFY_ICON_MESSAGE) -> bool {
    unsafe {
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_MESSAGE,
            hIcon: LoadIconW(GetModuleHandleW(null()), w!("APP_ICON")),
            ..Default::default()
        };
        for (dest, unit) in icon.szTip.iter_mut().zip("capslock-alt".encode_utf16()) {
            *dest = unit;
        }
        Shell_NotifyIconW(action, &icon) != 0
    }
}

unsafe extern "system" fn dialog_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        match msg {
            TRAY_MESSAGE if lp as u32 == WM_RBUTTONUP => show_menu(hwnd),
            WM_COMMAND if wp as i32 == IDOK => save_settings(hwnd),
            WM_COMMAND if wp as i32 == IDCANCEL => {
                ShowWindow(hwnd, SW_HIDE);
            }
            WM_CLOSE => {
                ShowWindow(hwnd, SW_HIDE);
            }
            _ if msg != 0 && msg == *TASKBAR_CREATED => {
                // Explorer discarded notification icons when it restarted.
                tray_icon(hwnd, NIM_ADD);
            }
            _ => return 0,
        }
    }
    1
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, OPEN_SETTINGS as usize, w!("設定"));
        AppendMenuW(menu, MF_STRING, EXIT as usize, w!("終了"));
        let mut point = POINT::default();
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);

        match command {
            OPEN_SETTINGS => {
                let enabled = if keyboard::is_enabled() {
                    BST_CHECKED
                } else {
                    BST_UNCHECKED
                };
                CheckDlgButton(hwnd, ENABLED_CHECK, enabled);
                SetDlgItemInt(hwnd, DELAY_FIELD, settings::delay_ms(), 0);
                let startup = startup::registered();
                EnableWindow(GetDlgItem(hwnd, STARTUP_CHECK), startup.is_ok().into());
                let state = if matches!(startup, Ok(true)) {
                    BST_CHECKED
                } else {
                    BST_UNCHECKED
                };
                CheckDlgButton(hwnd, STARTUP_CHECK, state);
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                SetFocus(GetDlgItem(hwnd, DELAY_FIELD));
                if startup.is_err() {
                    error(
                        hwnd,
                        w!(
                            "スタートアップの登録状態を確認できませんでした。CapsLock の設定のみ変更できます。"
                        ),
                    );
                }
            }
            EXIT => PostQuitMessage(0),
            _ => {}
        }
    }
}

fn save_settings(hwnd: HWND) {
    // Read one extra digit so an overlong value cannot be silently truncated.
    let mut text = [0u16; 6];
    let len = unsafe { GetDlgItemTextW(hwnd, DELAY_FIELD, text.as_mut_ptr(), text.len() as i32) }
        as usize;
    let Some(ms) = settings::parse_ms(&String::from_utf16_lossy(&text[..len])) else {
        error(hwnd, w!("0 ～ 1000 の整数を入力してください。"));
        return;
    };
    let enabled = unsafe { IsDlgButtonChecked(hwnd, ENABLED_CHECK) } == BST_CHECKED;
    let was_enabled = keyboard::is_enabled();
    if keyboard::set_enabled(enabled).is_err() {
        error(hwnd, w!("CapsLock の変換を切り替えられませんでした。"));
        return;
    }
    if settings::save(ms, enabled).is_err() {
        let _ = keyboard::set_enabled(was_enabled);
        error(hwnd, w!("CapsLock の設定を保存できませんでした。"));
        return;
    }
    if unsafe { IsWindowEnabled(GetDlgItem(hwnd, STARTUP_CHECK)) } != 0 {
        let checked = unsafe { IsDlgButtonChecked(hwnd, STARTUP_CHECK) } == BST_CHECKED;
        if let Err(e) = startup::set_registered(checked) {
            let message = if e.kind() == std::io::ErrorKind::InvalidInput {
                w!(
                    "CapsLock の設定を保存しました。自動起動には、実行ファイルを短いパスに移してから再度登録してください。"
                )
            } else {
                w!("CapsLock の設定を保存しましたが、スタートアップの登録を変更できませんでした。")
            };
            error(hwnd, message);
            return;
        }
    }
    unsafe { ShowWindow(hwnd, SW_HIDE) };
}

fn error(hwnd: HWND, message: PCWSTR) {
    unsafe { MessageBoxW(hwnd, message, w!("capslock-alt"), MB_OK | MB_ICONERROR) };
}
