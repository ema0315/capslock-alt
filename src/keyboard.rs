use crate::settings;
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::io;
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

struct Remapper {
    hook: HHOOK,
    pressed: Cell<bool>,
    send_at: mpsc::Sender<Instant>,
}

// Windows delivers low-level hook callbacks on the installing thread.
thread_local! {
    static ACTIVE: RefCell<Option<Remapper>> = const { RefCell::new(None) };
}

pub fn is_enabled() -> bool {
    ACTIVE.with_borrow(Option::is_some)
}

pub fn set_enabled(enabled: bool) -> io::Result<()> {
    if !enabled {
        let Some(active) = ACTIVE.take() else {
            return Ok(());
        };
        if unsafe { UnhookWindowsHookEx(active.hook) } == 0 {
            let error = io::Error::last_os_error();
            ACTIVE.set(Some(active));
            return Err(error);
        }
        // Dropping the only sender cancels this session's pending shortcuts.
        return Ok(());
    }
    if is_enabled() {
        return Ok(());
    }

    settings::delay_ms(); // Read the registry before installing the hook.
    let (tx, rx) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        let mut pending = BinaryHeap::new();
        while wait_for_next(&rx, &mut pending).is_some() {
            send_shortcut();
        }
    })?;
    let handle =
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), GetModuleHandleW(null()), 0) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    ACTIVE.set(Some(Remapper {
        hook: handle,
        pressed: Cell::new(false),
        send_at: tx,
    }));
    Ok(())
}

fn wait_for_next(
    rx: &mpsc::Receiver<Instant>,
    pending: &mut BinaryHeap<Reverse<Instant>>,
) -> Option<Instant> {
    loop {
        let Some(&Reverse(next)) = pending.peek() else {
            pending.push(Reverse(rx.recv().ok()?));
            continue;
        };
        // Even for a due shortcut, check for disconnection before sending.
        match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(deadline) => pending.push(Reverse(deadline)),
            Err(mpsc::RecvTimeoutError::Timeout) => return pending.pop().map(|Reverse(t)| t),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Action {
    Pass,
    Suppress,
    Schedule,
}

fn classify(event: &KBDLLHOOKSTRUCT, pressed: &Cell<bool>) -> Action {
    if event.vkCode != u32::from(VK_CAPITAL) || event.flags & LLKHF_INJECTED != 0 {
        return Action::Pass;
    }
    let down = event.flags & LLKHF_UP == 0;
    let was_down = pressed.replace(down);
    if down && !was_down {
        Action::Schedule
    } else {
        Action::Suppress
    }
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // WH_KEYBOARD_LL guarantees a valid KBDLLHOOKSTRUCT for HC_ACTION.
        let event = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let suppress = ACTIVE.with_borrow(|active| {
            let Some(active) = active else { return false };
            match classify(event, &active.pressed) {
                Action::Schedule => {
                    let delay = Duration::from_millis(settings::delay_ms().into());
                    active.send_at.send(Instant::now() + delay).is_ok()
                }
                Action::Suppress => true,
                Action::Pass => false,
            }
        });
        if suppress {
            return 1;
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

fn key(vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn send_shortcut() {
    let keys = [
        key(VK_MENU, 0),
        key(VK_OEM_3, 0),
        key(VK_OEM_3, KEYEVENTF_KEYUP),
        key(VK_MENU, KEYEVENTF_KEYUP),
    ];
    // Send the chord as a single batch. Leave a physically held Alt alone.
    let inputs = if unsafe { GetAsyncKeyState(VK_MENU.into()) } < 0 {
        &keys[1..3]
    } else {
        &keys[..]
    };
    let sent = send(inputs);
    // A partial batch can leave an injected key held down.
    if sent > 0 && sent < inputs.len() {
        let release_from = sent.max(inputs.len() - sent);
        send(&inputs[release_from..]);
    }
}

fn send(inputs: &[INPUT]) -> usize {
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        ) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabling_cancels_queued_shortcuts_even_if_already_due() {
        let (tx, rx) = mpsc::channel();
        let mut pending = BinaryHeap::from([Reverse(Instant::now())]);
        tx.send(Instant::now() + Duration::from_secs(1)).unwrap();
        drop(tx);
        assert_eq!(wait_for_next(&rx, &mut pending), None);
    }

    #[test]
    fn shorter_delay_preempts_a_pending_press_without_cancelling_it() {
        let (tx, rx) = mpsc::channel();
        let mut pending = BinaryHeap::new();
        let now = Instant::now();
        let later = now + Duration::from_secs(1);
        tx.send(later).unwrap();
        tx.send(now).unwrap();

        assert_eq!(wait_for_next(&rx, &mut pending), Some(now));
        assert_eq!(pending.pop(), Some(Reverse(later)));
    }

    fn event(key: VIRTUAL_KEY, flags: u32) -> KBDLLHOOKSTRUCT {
        KBDLLHOOKSTRUCT {
            vkCode: key.into(),
            flags,
            ..Default::default()
        }
    }

    #[test]
    fn one_shortcut_per_press_even_when_held() {
        let pressed = Cell::new(false);
        let down = event(VK_CAPITAL, 0);
        assert_eq!(classify(&down, &pressed), Action::Schedule);
        assert_eq!(classify(&down, &pressed), Action::Suppress);
        assert_eq!(
            classify(&event(VK_CAPITAL, LLKHF_UP), &pressed),
            Action::Suppress
        );
        assert_eq!(classify(&down, &pressed), Action::Schedule);
    }

    #[test]
    fn unrelated_and_injected_keys_leave_capslock_alone() {
        let pressed = Cell::new(true);
        for other in [
            event(VK_OEM_3, LLKHF_UP),
            event(VK_CAPITAL, LLKHF_INJECTED | LLKHF_UP),
        ] {
            assert_eq!(classify(&other, &pressed), Action::Pass);
            assert!(pressed.get());
        }
    }
}
