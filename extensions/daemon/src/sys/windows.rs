//! Windows system calls: ConPTY, console modes, the named pipe ACL, randomness, and process
//! queries. Windows has these only through FFI, so this is the one module that allows `unsafe`.
#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree, STILL_ACTIVE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::System::Console::{
    CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO, COORD, ClosePseudoConsole, CreatePseudoConsole,
    ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT,
    ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
    GetConsoleScreenBufferInfo, GetStdHandle, HPCON, INPUT_RECORD, KEY_EVENT, PeekConsoleInputW,
    ReadConsoleInputW, ReadConsoleW, ResizePseudoConsole, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    SetConsoleMode,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn last_error() -> io::Error {
    io::Error::last_os_error()
}

pub fn fill_random(out: &mut [u8]) -> io::Result<()> {
    // SAFETY: the buffer is valid for `out.len()` bytes; a null algorithm with the system
    // preferred RNG flag is the documented use.
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            out.as_mut_ptr(),
            out.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "BCryptGenRandom failed: {status:#x}"
        )))
    }
}

/// The id of the process that started this one, from a process snapshot.
pub fn parent_pid() -> u32 {
    let me = std::process::id();
    // SAFETY: a snapshot of all processes; the handle is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return 0;
    }
    // SAFETY: PROCESSENTRY32W is plain data; `dwSize` is set before the first call as required.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut parent = 0;
    // SAFETY: `snapshot` is valid and `entry` is initialized with its size.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32ProcessID == me {
            parent = entry.th32ParentProcessID;
            break;
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    // SAFETY: the snapshot handle is owned here.
    unsafe { CloseHandle(snapshot) };
    parent
}

pub fn process_alive(pid: u32) -> bool {
    // SAFETY: query-only access; the handle is closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let mut code = 0u32;
    // SAFETY: `handle` is a valid process handle and `code` a valid out pointer.
    let ok = unsafe { GetExitCodeProcess(handle, &mut code) } != 0;
    // SAFETY: the handle is owned here.
    unsafe { CloseHandle(handle) };
    ok && code == STILL_ACTIVE as u32
}

pub fn memory_bytes() -> Option<u64> {
    None
}

/// The executable of a process, as for finding the pi that started this extension.
pub fn process_path(pid: u32) -> Option<std::path::PathBuf> {
    // SAFETY: query-only access; the handle is closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` wide characters; the handle is valid.
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
    } != 0;
    // SAFETY: the handle is owned here.
    unsafe { CloseHandle(handle) };
    ok.then(|| std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}

/// Ends a process by id. Callers still hold a handle of the process (a `Child` that is not
/// dropped), so the id cannot belong to another process yet.
pub fn terminate_process(pid: u32) {
    // SAFETY: terminate-only access; the handle is closed below.
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if handle.is_null() {
        return;
    }
    // SAFETY: `handle` is a valid process handle owned here.
    unsafe {
        TerminateProcess(handle, 1);
        CloseHandle(handle);
    }
}

/// The string SID of the user of this process, for the pipe ACL.
fn user_sid() -> io::Result<String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: the pseudo handle of the current process; `token` receives a handle we close.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(last_error());
    }
    let mut len = 0u32;
    // SAFETY: a size query with a null buffer, as documented.
    unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len) };
    let mut buf = vec![0u8; len as usize];
    // SAFETY: `buf` holds `len` bytes, the size the first call returned.
    let ok =
        unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) }
            != 0;
    // SAFETY: the token handle is owned here.
    unsafe { CloseHandle(token) };
    if !ok {
        return Err(last_error());
    }
    // SAFETY: on success the buffer starts with a TOKEN_USER whose SID points into the buffer.
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut text: *mut u16 = null_mut();
    // SAFETY: the SID is valid while `buf` lives; `text` receives a LocalAlloc string.
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) } == 0 {
        return Err(last_error());
    }
    // SAFETY: `text` is a NUL-terminated UTF-16 string from the call above.
    let sid = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    };
    // SAFETY: the string was allocated by ConvertSidToStringSidW with LocalAlloc.
    unsafe { LocalFree(text.cast()) };
    Ok(sid)
}

/// A pipe server instance that only this user and SYSTEM can open. The default pipe ACL also
/// gives read access to Everyone and anonymous users.
pub fn create_pipe_server(
    name: &str,
    first: bool,
) -> io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    static SDDL: OnceLock<Result<Vec<u16>, String>> = OnceLock::new();
    let sddl = SDDL
        .get_or_init(|| {
            user_sid()
                .map(|sid| wide(&format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)")))
                .map_err(|err| err.to_string())
        })
        .as_ref()
        .map_err(|err| io::Error::other(err.clone()))?;
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `sddl` is NUL-terminated; `descriptor` receives a LocalAlloc block freed below.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    } != 0;
    if !ok {
        return Err(last_error());
    }
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let mut options = tokio::net::windows::named_pipe::ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true);
    // SAFETY: `attributes` points to a valid SECURITY_ATTRIBUTES whose descriptor lives until
    // after the call; CreateNamedPipeW copies what it needs.
    let server = unsafe {
        options.create_with_security_attributes_raw(
            name,
            (&mut attributes as *mut SECURITY_ATTRIBUTES).cast(),
        )
    };
    // SAFETY: the descriptor came from ConvertStringSecurityDescriptorToSecurityDescriptorW.
    unsafe { LocalFree(descriptor) };
    server
}

/// The console modes of stdin and stdout before [`RawConsole::enable`] changed them.
pub struct RawConsole {
    input: (isize, CONSOLE_MODE),
    output: (isize, CONSOLE_MODE),
}

impl RawConsole {
    /// Turns off line input, echo, and Ctrl+C processing, and turns on VT input and output, so
    /// keys arrive as the escape sequences a Unix terminal sends.
    pub fn enable() -> io::Result<RawConsole> {
        // SAFETY: standard handles of this process; GetConsoleMode fails for non-consoles.
        unsafe {
            let input = GetStdHandle(STD_INPUT_HANDLE);
            let output = GetStdHandle(STD_OUTPUT_HANDLE);
            let (mut in_mode, mut out_mode) = (0, 0);
            if GetConsoleMode(input, &mut in_mode) == 0
                || GetConsoleMode(output, &mut out_mode) == 0
            {
                return Err(last_error());
            }
            let raw_in = (in_mode
                & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT))
                | ENABLE_VIRTUAL_TERMINAL_INPUT;
            let raw_out = out_mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
            if SetConsoleMode(input, raw_in) == 0 || SetConsoleMode(output, raw_out) == 0 {
                let err = last_error();
                SetConsoleMode(input, in_mode);
                return Err(err);
            }
            Ok(RawConsole {
                input: (input as isize, in_mode),
                output: (output as isize, out_mode),
            })
        }
    }
}

impl Drop for RawConsole {
    fn drop(&mut self) {
        // SAFETY: the handles are this process's standard handles, still open.
        unsafe {
            SetConsoleMode(self.input.0 as HANDLE, self.input.1);
            SetConsoleMode(self.output.0 as HANDLE, self.output.1);
        }
    }
}

/// Columns and rows of the console window.
pub fn console_size() -> Option<(u16, u16)> {
    // SAFETY: CONSOLE_SCREEN_BUFFER_INFO is plain data filled by the call.
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) == 0 {
            return None;
        }
        let cols = (info.srWindow.Right - info.srWindow.Left + 1).max(1) as u16;
        let rows = (info.srWindow.Bottom - info.srWindow.Top + 1).max(1) as u16;
        Some((cols, rows))
    }
}

/// Waits up to `ms` for console input that a read returns. Other input records (focus, mouse,
/// key releases) are taken out, so they do not wake the wait again.
pub fn stdin_ready(ms: u32) -> bool {
    // SAFETY: the standard input handle is valid for the life of the process.
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    // SAFETY: waiting on a valid handle.
    if unsafe { WaitForSingleObject(handle, ms) } != WAIT_OBJECT_0 {
        return false;
    }
    let mut records: [INPUT_RECORD; 64] = [INPUT_RECORD::default(); 64];
    let mut count = 0u32;
    // SAFETY: `records` holds 64 records and `count` is a valid out pointer.
    if unsafe {
        PeekConsoleInputW(
            handle,
            records.as_mut_ptr(),
            records.len() as u32,
            &mut count,
        )
    } == 0
    {
        // Not a console (a pipe): a read does not block now.
        return true;
    }
    let peeked = &records[..count as usize];
    let has_text = peeked.iter().any(|record| {
        record.EventType as u32 == KEY_EVENT && {
            // SAFETY: the union holds a key event when EventType is KEY_EVENT.
            let key = unsafe { record.Event.KeyEvent };
            // SAFETY: both union fields are 16-bit; UnicodeChar is the one written for W calls.
            key.bKeyDown != 0 && unsafe { key.uChar.UnicodeChar } != 0
        }
    });
    if has_text {
        return true;
    }
    let mut taken = 0u32;
    // SAFETY: removes at most the records peeked above.
    unsafe { ReadConsoleInputW(handle, records.as_mut_ptr(), count, &mut taken) };
    false
}

/// Reads console input as UTF-8. With virtual terminal input on, keys arrive as escape sequences.
pub fn read_console(buf: &mut [u8]) -> io::Result<usize> {
    static PENDING: Mutex<Option<u16>> = Mutex::new(None);
    // SAFETY: the standard input handle is valid for the life of the process.
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let mut wide = vec![0u16; (buf.len() / 4).max(2)];
    let mut start = 0;
    if let Some(high) = PENDING.lock().unwrap().take() {
        wide[0] = high;
        start = 1;
    }
    let mut read = 0u32;
    // SAFETY: `wide[start..]` is writable for the given length.
    let ok = unsafe {
        ReadConsoleW(
            handle,
            wide[start..].as_mut_ptr().cast(),
            (wide.len() - start) as u32,
            &mut read,
            null(),
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    let mut units = &wide[..start + read as usize];
    // A surrogate pair split across reads: keep the high half for the next read.
    if let Some(&last) = units.last()
        && (0xD800..0xDC00).contains(&last)
    {
        *PENDING.lock().unwrap() = Some(last);
        units = &units[..units.len() - 1];
    }
    let text = String::from_utf16_lossy(units);
    let bytes = text.as_bytes();
    let n = bytes.len().min(buf.len());
    buf[..n].copy_from_slice(&bytes[..n]);
    Ok(n)
}

/// A program in a pseudo console.
pub struct ConPty {
    console: Mutex<Option<isize>>,
    process: isize,
    pid: u32,
}

// SAFETY: the handles are kernel handles usable from any thread; the console handle is guarded by
// a mutex because ClosePseudoConsole and ResizePseudoConsole must not race.
unsafe impl Send for ConPty {}
// SAFETY: as above.
unsafe impl Sync for ConPty {}

fn pipe() -> io::Result<(HANDLE, HANDLE)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: both out pointers are valid; default security, no inheritance.
    if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
        return Err(last_error());
    }
    Ok((read, write))
}

fn handle_file(handle: HANDLE) -> File {
    // SAFETY: the handle is a fresh pipe end owned by nobody else.
    File::from(unsafe { OwnedHandle::from_raw_handle(handle) })
}

impl ConPty {
    /// Starts `command_line` in a new pseudo console of `cols` by `rows`. Returns the console,
    /// the writer of its input, and the reader of its output.
    pub fn spawn(
        command_line: &str,
        cwd: &Path,
        env: &BTreeMap<String, String>,
        cols: u16,
        rows: u16,
    ) -> io::Result<(ConPty, File, File)> {
        let (in_read, in_write) = pipe()?;
        let (out_read, out_write) = match pipe() {
            Ok(ends) => ends,
            Err(err) => {
                // SAFETY: both ends are owned here.
                unsafe {
                    CloseHandle(in_read);
                    CloseHandle(in_write);
                }
                return Err(err);
            }
        };
        let size = COORD {
            X: cols.max(1) as i16,
            Y: rows.max(1) as i16,
        };
        let mut console: HPCON = 0;
        // SAFETY: the pipe ends are valid; ConPTY duplicates them.
        let hr = unsafe { CreatePseudoConsole(size, in_read, out_write, 0, &mut console) };
        // SAFETY: ConPTY holds its own copies; ours are no longer needed.
        unsafe {
            CloseHandle(in_read);
            CloseHandle(out_write);
        }
        let input = handle_file(in_write);
        let output = handle_file(out_read);
        if hr < 0 {
            return Err(io::Error::other(format!(
                "CreatePseudoConsole failed: {hr:#x}"
            )));
        }
        match start_process(command_line, cwd, env, console) {
            Ok((process, pid)) => Ok((
                ConPty {
                    console: Mutex::new(Some(console)),
                    process: process as isize,
                    pid,
                },
                input,
                output,
            )),
            Err(err) => {
                // SAFETY: the console was created above and is not shared yet.
                unsafe { ClosePseudoConsole(console) };
                Err(err)
            }
        }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let console = self.console.lock().unwrap();
        let Some(console) = *console else {
            return Ok(());
        };
        let size = COORD {
            X: cols.max(1) as i16,
            Y: rows.max(1) as i16,
        };
        // SAFETY: the console is open while the mutex holds `Some`.
        let hr = unsafe { ResizePseudoConsole(console, size) };
        if hr < 0 {
            return Err(io::Error::other(format!(
                "ResizePseudoConsole failed: {hr:#x}"
            )));
        }
        Ok(())
    }

    /// Closes the pseudo console, which sends CTRL_CLOSE_EVENT to its programs.
    pub fn close(&self) {
        if let Some(console) = self.console.lock().unwrap().take() {
            // SAFETY: taken out of the mutex, so no other call uses it.
            unsafe { ClosePseudoConsole(console) };
        }
    }

    pub fn kill(&self) {
        // SAFETY: the process handle stays open until drop.
        unsafe { TerminateProcess(self.process as HANDLE, 1) };
    }

    /// Blocks until the program exits and returns its exit code.
    pub fn wait(&self) -> Option<i32> {
        let mut code = 0u32;
        // SAFETY: the process handle stays open until drop.
        unsafe {
            WaitForSingleObject(self.process as HANDLE, INFINITE);
            if GetExitCodeProcess(self.process as HANDLE, &mut code) == 0 {
                return None;
            }
        }
        Some(code as i32)
    }
}

impl Drop for ConPty {
    fn drop(&mut self) {
        self.close();
        // SAFETY: the process handle is owned by this value.
        unsafe { CloseHandle(self.process as HANDLE) };
    }
}

fn env_block(env: &BTreeMap<String, String>) -> Vec<u16> {
    let mut block = Vec::new();
    let mut entries: Vec<_> = env.iter().collect();
    entries.sort_by_key(|(key, _)| key.to_uppercase());
    for (key, value) in entries {
        block.extend(std::ffi::OsStr::new(&format!("{key}={value}")).encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

fn start_process(
    command_line: &str,
    cwd: &Path,
    env: &BTreeMap<String, String>,
    console: HPCON,
) -> io::Result<(HANDLE, u32)> {
    let mut size = 0usize;
    // SAFETY: a size query with a null list, as documented; it fails with a size.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size) };
    let mut list_buf = vec![0u8; size];
    let list = list_buf.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
    // SAFETY: `list_buf` holds `size` bytes, the size the query returned.
    if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
        return Err(last_error());
    }
    // SAFETY: the attribute value is the console handle itself, as ConPTY documents.
    let ok = unsafe {
        UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console as *const c_void,
            std::mem::size_of::<HPCON>(),
            null_mut(),
            null(),
        )
    } != 0;
    if !ok {
        let err = last_error();
        // SAFETY: the list was initialized above.
        unsafe { DeleteProcThreadAttributeList(list) };
        return Err(err);
    }
    // SAFETY: plain data; the fields that matter are set below.
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    // Without this the child would use the daemon's redirected handles instead of the console.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    startup.lpAttributeList = list;
    let mut command = wide(command_line);
    let cwd = wide(&cwd.to_string_lossy());
    let env = env_block(env);
    // SAFETY: plain data filled by CreateProcessW.
    let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: every pointer is valid for the call: the mutable command line buffer, the
    // NUL-terminated directory, the double-NUL environment block, and the startup info.
    let ok = unsafe {
        CreateProcessW(
            null(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr() as *const c_void,
            cwd.as_ptr(),
            &startup.StartupInfo,
            &mut info,
        )
    } != 0;
    let err = (!ok).then(last_error);
    // SAFETY: the list was initialized above and is no longer used.
    unsafe { DeleteProcThreadAttributeList(list) };
    if let Some(err) = err {
        return Err(err);
    }
    // SAFETY: the thread handle is owned here and not needed.
    unsafe { CloseHandle(info.hThread) };
    Ok((info.hProcess, info.dwProcessId))
}
