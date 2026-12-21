use std::cell::Cell;
use std::io;
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const KEY: &str = r"Software\capslock-alt";
const DELAY_VALUE: &str = "DelayMs";
const ENABLED_VALUE: &str = "Enabled";
const DEFAULT_MS: u32 = 10;
const MAX_MS: u32 = 1000;

// Both the dialog and the low-level hook run on the message loop thread.
thread_local! {
    static DELAY_MS: Cell<u32> = Cell::new(effective_delay(read(DELAY_VALUE)));
}

pub fn delay_ms() -> u32 {
    DELAY_MS.get()
}

pub fn enabled_on_start() -> bool {
    read(ENABLED_VALUE) != Some(0)
}

fn read(name: &str) -> Option<u32> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(KEY)
        .and_then(|key| key.get_value(name))
        .ok()
}

fn effective_delay(saved: Option<u32>) -> u32 {
    saved.filter(|&ms| ms <= MAX_MS).unwrap_or(DEFAULT_MS)
}

pub fn parse_ms(text: &str) -> Option<u32> {
    if text.len() > 4 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>().ok().filter(|&ms| ms <= MAX_MS)
}

pub fn save(ms: u32, enabled: bool) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(KEY)?;
    key.set_value(DELAY_VALUE, &ms)?;
    key.set_value(ENABLED_VALUE, &u32::from(enabled))?;
    DELAY_MS.set(ms);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_ten_ms_without_overriding_saved_delays() {
        assert_eq!(effective_delay(None), 10);
        assert_eq!(effective_delay(Some(1001)), 10);
        assert_eq!(effective_delay(Some(0)), 0);
        assert_eq!(effective_delay(Some(17)), 17);
    }

    #[test]
    fn accepts_only_delays_in_range() {
        assert_eq!(parse_ms("0"), Some(0));
        assert_eq!(parse_ms("17"), Some(17));
        assert_eq!(parse_ms("1000"), Some(1000));
        for invalid in [
            "",
            "-1",
            "1.5",
            "17ms",
            "+10",
            "000012345",
            "1001",
            "4294967296",
        ] {
            assert_eq!(parse_ms(invalid), None);
        }
    }
}
