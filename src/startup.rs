use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "capslock-alt";

pub fn registered() -> io::Result<bool> {
    Ok(read(&RegKey::predef(HKEY_CURRENT_USER))?.is_some())
}

pub fn set_registered(enabled: bool) -> io::Result<()> {
    let command = if enabled {
        Some(launch_command(&std::env::current_exe()?)?)
    } else {
        None
    };
    update(&RegKey::predef(HKEY_CURRENT_USER), command)
}

fn launch_command(exe: &Path) -> io::Result<OsString> {
    let mut command = OsString::from("\"");
    command.push(exe);
    command.push("\"");
    // Windows limits Run command lines to 260 characters.
    if command.encode_wide().count() > 260 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(command)
}

fn read(root: &RegKey) -> io::Result<Option<OsString>> {
    match root
        .open_subkey_with_flags(RUN, KEY_QUERY_VALUE)
        .and_then(|key| key.get_value(NAME))
    {
        Ok(command) => Ok(Some(command)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn update(root: &RegKey, command: Option<OsString>) -> io::Result<()> {
    if read(root)? == command {
        return Ok(());
    }
    match command {
        Some(command) => {
            let (key, _) = root.create_subkey_with_flags(RUN, KEY_SET_VALUE)?;
            key.set_value(NAME, &command)
        }
        None => root
            .open_subkey_with_flags(RUN, KEY_SET_VALUE)?
            .delete_value(NAME),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_the_full_path_and_checks_the_run_limit() {
        let path = Path::new(r"C:\テスト フォルダ\capslock-alt.exe");
        assert_eq!(
            launch_command(path).unwrap(),
            r#""C:\テスト フォルダ\capslock-alt.exe""#
        );
        assert!(launch_command(Path::new(&"a".repeat(259))).is_err());
    }

    #[test]
    fn register_move_and_remove_only_our_entry() -> io::Result<()> {
        // Use an isolated root so tests never change the user's startup programs.
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let path = format!(r"Software\capslock-alt-test-{}", std::process::id());
        let (root, _) = user.create_subkey(&path)?;
        assert_eq!(read(&root)?, None);
        update(&root, None)?;
        let (run, _) = root.create_subkey(RUN)?;
        run.set_value("other", &"keep")?;
        for location in [
            r"C:\old\capslock-alt.exe",
            r"C:\new folder\capslock-alt.exe",
        ] {
            let command = launch_command(Path::new(location))?;
            update(&root, Some(command.clone()))?;
            assert_eq!(read(&root)?, Some(command));
        }
        update(&root, None)?;
        assert_eq!(read(&root)?, None);
        assert_eq!(run.get_value::<String, _>("other")?, "keep");
        user.delete_subkey_all(path)
    }
}
