// SPDX-License-Identifier: Apache-2.0
//! Who is behind an audio session: executable path, display name and the
//! AppUserModelID SMTC knows the app by.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::model::ProcInfo;

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn lookup(pid: u32) -> ProcInfo {
    // SAFETY: querying a process we only read from.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return ProcInfo::default();
    };
    let process = Process(handle);
    let exe_path = image_path(&process);
    let description = exe_path.as_deref().and_then(file_description);
    let aumid = app_user_model_id(&process);
    let taskbar_id = exe_path.as_deref().and_then(firefox_taskbar_id);
    ProcInfo { exe_path, description, aumid, taskbar_id }
}

fn image_path(p: &Process) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` u16s.
    unsafe { QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn app_user_model_id(p: &Process) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` u16s; fails for unpackaged apps.
    let err = unsafe { GetApplicationUserModelId(p.0, &mut len, Some(PWSTR(buf.as_mut_ptr()))) };
    (err == ERROR_SUCCESS).then(|| wide_to_string(&buf)).filter(|s| !s.is_empty())
}

/// The executable's `FileDescription`, e.g. "Google Chrome", "Spotify".
fn file_description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: standard version-info reads into a buffer of the reported size;
    // the pointers VerQueryValueW hands back point into that buffer.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;

        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let mut langs: Vec<(u16, u16)> = Vec::new();
        if VerQueryValueW(data.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len).as_bool()
            && !ptr.is_null()
        {
            let pairs = std::slice::from_raw_parts(ptr as *const u16, (len / 2) as usize);
            langs.extend(pairs.chunks_exact(2).map(|c| (c[0], c[1])));
        }
        // US English / Unicode, the usual fallback.
        langs.push((0x0409, 0x04b0));
        for (lang, cp) in langs {
            let key = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\FileDescription"));
            if VerQueryValueW(data.as_ptr().cast(), &key, &mut ptr, &mut len).as_bool() && !ptr.is_null() && len > 0 {
                let s = wide_to_string(std::slice::from_raw_parts(ptr as *const u16, len as usize));
                let s = s.trim();
                if !s.is_empty() {
                    return Some(s.to_owned());
                }
            }
        }
        None
    }
}

/// Firefox sets its own AppUserModelID, a hash of its install directory,
/// recorded under `Software\Mozilla\Firefox\TaskBarIDs`.
fn firefox_taskbar_id(exe_path: &str) -> Option<String> {
    let (dir, file) = exe_path.rsplit_once('\\')?;
    if !file.eq_ignore_ascii_case("firefox.exe") {
        return None;
    }
    let dir = HSTRING::from(dir);
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER].into_iter().find_map(|root| reg_string(root, &dir))
}

fn reg_string(root: HKEY, value: &HSTRING) -> Option<String> {
    let mut buf = [0u16; 128];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: `buf` holds `size` bytes.
    let err = unsafe {
        RegGetValueW(
            root,
            w!("SOFTWARE\\Mozilla\\Firefox\\TaskBarIDs"),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    (err == ERROR_SUCCESS).then(|| wide_to_string(&buf)).filter(|s| !s.is_empty())
}
