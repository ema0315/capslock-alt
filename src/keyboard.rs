use crate::settings;
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::ptr::null_mut;
use std::sync::{LazyLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

// Keep the deadline chosen at each press, even if the setting changes later.
static SEND_AT: LazyLock<mpsc::Sender<Instant>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<Instant>();
    thread::spawn(move || {
        let mut pending = BinaryHeap::new();
        while wait_for_next(&rx, &mut pending).is_some() {
            send_shortcut();
        }
    });
    tx
});

fn wait_for_next(
    rx: &mpsc::Receiver<Instant>,
    pending: &mut BinaryHeap<Reverse<Instant>>,
) -> Option<Instant> {
    loop {
        let Some(&Reverse(next)) = pending.peek() else {
            pending.push(Reverse(rx.recv().ok()?));
            continue;
        };
        let now = Instant::now();
        if next <= now {
            pending.pop();
            return Some(next);
        }
        // A shorter delay can put the next press ahead of this one.
        match rx.recv_timeout(next - now) {
            Ok(deadline) => pending.push(Reverse(deadline)),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

thread_local! {
    static CAPS_DOWN: Cell<bool> = const { Cell::new(false) };
}

pub fn install(instance: HINSTANCE) -> HHOOK {
    LazyLock::force(&SEND_AT);
    settings::delay_ms(); // Read the registry before installing the hook.
    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), instance, 0) }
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
        match CAPS_DOWN.with(|pressed| classify(event, pressed)) {
            Action::Schedule => {
                let delay = Duration::from_millis(settings::delay_ms().into());
                if SEND_AT.send(Instant::now() + delay).is_ok() {
                    return 1;
                }
            }
            Action::Suppress => return 1,
            Action::Pass => {}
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
