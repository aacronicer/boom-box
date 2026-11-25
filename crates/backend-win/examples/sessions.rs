// SPDX-License-Identifier: Apache-2.0
//! Read-only: every output (any state) with its audio sessions, raw, plus
//! each app's per-app output setting. For debugging routing.
//! `cargo run -p boombox-backend-win --example sessions`

#[cfg(windows)]
#[allow(unsafe_code)]
fn main() -> windows::core::Result<()> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE, DEVICE_STATEMASK_ALL, IAudioSessionControl2,
        IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ};
    use windows::core::{GUID, Interface};

    const FRIENDLY_NAME: PROPERTYKEY =
        PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let default = en.GetDefaultAudioEndpoint(eRender, eConsole)?.GetId()?.to_string()?;
        let list = en.EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
        let mut pids = std::collections::BTreeSet::new();
        for i in 0..list.GetCount()? {
            let d = list.Item(i)?;
            let id = d.GetId()?.to_string()?;
            let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&FRIENDLY_NAME)?.to_string();
            let state = d.GetState()?;
            println!("OUTPUT {name:?} state={} default={} id={id}", state.0, id == default);
            let Ok(mgr) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let sessions = mgr.GetSessionEnumerator()?;
            for j in 0..sessions.GetCount()? {
                let s = sessions.GetSession(j)?;
                let st = s.GetState()?;
                if st == AudioSessionStateExpired {
                    continue;
                }
                let s2: IAudioSessionControl2 = s.cast()?;
                let pid = s2.GetProcessId().unwrap_or(0);
                pids.insert(pid);
                println!("    session pid={pid} {}", if st == AudioSessionStateActive { "ACTIVE" } else { "inactive" });
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
fn main() {}
