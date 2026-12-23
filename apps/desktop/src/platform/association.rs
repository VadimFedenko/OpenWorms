// SPDX-License-Identifier: 0BSD
//! Register a per-user handler. Windows owns the final default-app choice.
use super::*;
use windows_sys::Win32::System::Registry::*;

fn set(key: &str, name: &str, value: &OsStr) -> io::Result<()> {
    let value = nul_terminated_utf16(value);
    // SAFETY: all strings include their terminators and remain live for the call.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            nul_terminated_utf16(key).as_ptr(),
            nul_terminated_utf16(name).as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            std::mem::size_of_val(value.as_slice()) as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

fn command(exe: &Path) -> OsString {
    let mut cmd = OsString::from("\"");
    cmd.push(exe);
    cmd.push("\" \"%1\"");
    cmd
}

fn register(exe: &Path) -> io::Result<()> {
    const CAPS: &str = r"Software\OpenWorms\Capabilities";
    const PROG: &str = "OpenWorms.Replay";
    set(
        r"Software\Classes\OpenWorms.Replay",
        "",
        OsStr::new("Worms Armageddon replay"),
    )?;
    set(
        r"Software\Classes\OpenWorms.Replay\shell\open\command",
        "",
        &command(exe),
    )?;
    set(CAPS, "ApplicationName", OsStr::new("OpenWorms"))?;
    set(
        CAPS,
        "ApplicationDescription",
        OsStr::new("Play Worms Armageddon replays."),
    )?;
    set(
        r"Software\OpenWorms\Capabilities\FileAssociations",
        ".WAgame",
        OsStr::new(PROG),
    )?;
    set(
        r"Software\RegisteredApplications",
        "OpenWorms",
        OsStr::new(CAPS),
    )?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
    Ok(())
}

pub(crate) fn offer(hwnd: HWND, exe: &Path, language: &Language) {
    // SAFETY: the owner window is alive until the exit dialog returns.
    unsafe {
        if RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\OpenWorms"),
            w!("ReplayDefaultAsked"),
            RRF_RT_ANY,
            null_mut(),
            null_mut(),
            null_mut(),
        ) != ERROR_FILE_NOT_FOUND
        {
            return;
        }
        let mut current = vec![0u16; 32768];
        let mut len = current.len() as u32;
        if AssocQueryStringW(
            0,
            ASSOCSTR_EXECUTABLE,
            w!(".WAgame"),
            w!("open"),
            current.as_mut_ptr(),
            &mut len,
        ) == 0
            && len > 0
            && Path::new(&OsString::from_wide(&current[..len as usize - 1])) == exe
        {
            return;
        }
        let result = MessageBoxW(
            hwnd,
            w!(
                "Make OpenWorms the default app for Worms Armageddon replays (.WAgame)?\n\nChoose Yes to select OpenWorms for .WAgame in Windows Settings. We’ll only ask once."
            ),
            w!("OpenWorms"),
            MB_ICONQUESTION | MB_YESNO | MB_DEFBUTTON2,
        );
        if !matches!(result, IDYES | IDNO) {
            return;
        }
        if set(r"Software\OpenWorms", "ReplayDefaultAsked", OsStr::new("1")).is_err() {
            alert(hwnd, "Could not save your preference.", language);
        }
        if result == IDNO {
            return;
        }
        if register(exe).is_err() {
            alert(
                hwnd,
                "Could not register OpenWorms for .WAgame files.",
                language,
            );
            return;
        }
        if ShellExecuteW(
            hwnd,
            w!("open"),
            w!("ms-settings:defaultapps?registeredAppUser=OpenWorms"),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
            <= 32
        {
            information(
                hwnd,
                "Open Windows Settings > Apps > Default apps and select OpenWorms for .WAgame.",
                language,
            );
        }
    }
}

#[test]
fn command_quotes_both_paths() {
    assert_eq!(
        command(Path::new(r"D:\My Games\Игра\openworms.exe")),
        OsStr::new(r#""D:\My Games\Игра\openworms.exe" "%1""#)
    );
}
