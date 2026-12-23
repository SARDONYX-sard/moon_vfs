//! Starting a process with `usvfsCreateProcessHooked` (same contract as `CreateProcessW`).

use std::{
    ffi::OsStr,
    os::windows::io::{FromRawHandle as _, OwnedHandle},
};

use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::Threading::{CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW},
};

use super::{ffi::Api, last_error, wide};
use crate::{LaunchSpec, Running, error::Result};

pub(super) fn create_hooked(api: &Api, spec: &LaunchSpec) -> Result<Running> {
    let program = wide(spec.program.as_os_str());
    // CreateProcessW may write into the command line buffer, so it must be mutable and owned.
    let mut command_line = command_line(spec);
    let cwd = spec.working_dir().map(|d| wide(d.as_os_str()));
    // Null inherits our environment; extra variables need a whole block.
    let env = (!spec.env.is_empty()).then(|| environment_block(&spec.env));

    let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is valid for the call; optional ones are null.
    let ok = unsafe {
        (api.create_process_hooked)(
            program.as_ptr(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            if env.is_some() { CREATE_UNICODE_ENVIRONMENT } else { 0 },
            env.as_ref().map_or(std::ptr::null(), |e| e.as_ptr().cast()),
            cwd.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            &raw const startup,
            &raw mut info,
        )
    };
    if ok == 0 {
        return Err(last_error("usvfsCreateProcessHooked"));
    }
    // SAFETY: on success both handles are owned by us; the thread handle is not needed.
    unsafe { CloseHandle(info.hThread) };
    // SAFETY: `hProcess` is a valid handle we own from here on.
    let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
    Ok(Running::handle(process, info.dwProcessId))
}

/// A `CreateProcessW` environment block: our variables with `extra` applied, each
/// `NAME=value\0`, ending with an extra `\0`.
fn environment_block(extra: &[(std::ffi::OsString, std::ffi::OsString)]) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt as _;
    let mut vars: Vec<(std::ffi::OsString, std::ffi::OsString)> =
        std::env::vars_os().filter(|(k, _)| !extra.iter().any(|(e, _)| e.eq_ignore_ascii_case(k))).collect();
    vars.extend(extra.iter().cloned());
    // CreateProcessW wants the block sorted by name, case-insensitively; a variable appended
    // out of order may not be found by every reader (the Steam API looks up `SteamAppId`).
    vars.sort_by_cached_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (k, v) in &vars {
        block.extend(k.encode_wide());
        block.push(u16::from(b'='));
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// Build a Windows command line: program first, each argument quoted when needed.
fn command_line(spec: &LaunchSpec) -> Vec<u16> {
    let mut line = Vec::new();
    quote(spec.program.as_os_str(), &mut line);
    for arg in &spec.args {
        line.push(u16::from(b' '));
        quote(arg, &mut line);
    }
    line.push(0);
    line
}

/// Quote one argument by the rules of `CommandLineToArgvW`: backslashes are literal except
/// before a quote, where they must be doubled.
fn quote(arg: &OsStr, out: &mut Vec<u16>) {
    use std::os::windows::ffi::OsStrExt as _;
    let units: Vec<u16> = arg.encode_wide().collect();
    let needs = units.is_empty()
        || units.iter().any(|&c| c == u16::from(b' ') || c == u16::from(b'\t') || c == u16::from(b'"'));
    if !needs {
        out.extend(units);
        return;
    }
    out.push(u16::from(b'"'));
    let mut backslashes = 0usize;
    for c in units {
        if c == u16::from(b'\\') {
            backslashes = backslashes.saturating_add(1);
        } else {
            if c == u16::from(b'"') {
                // Double the pending backslashes and escape the quote.
                out.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes.saturating_add(1)));
            }
            backslashes = 0;
        }
        out.push(c);
    }
    // Backslashes before the closing quote must be doubled too.
    out.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes));
    out.push(u16::from(b'"'));
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "an overflow fails the test")]
mod tests {
    use super::*;

    fn line(program: &str, args: &[&str]) -> String {
        let spec = LaunchSpec {
            program: program.into(),
            args: args.iter().map(Into::into).collect(),
            ..LaunchSpec::default()
        };
        let units = command_line(&spec);
        String::from_utf16(&units[..units.len() - 1]).unwrap()
    }

    #[test]
    fn quotes_like_command_line_to_argv() {
        assert_eq!(line(r"C:\Games\game.exe", &["-a"]), r"C:\Games\game.exe -a");
        assert_eq!(
            line(r"C:\My Games\g.exe", &[r#"say "hi""#, r"a b\"]),
            r#""C:\My Games\g.exe" "say \"hi\"" "a b\\""#
        );
        assert_eq!(line("g", &[""]), r#"g """#);
    }
}
