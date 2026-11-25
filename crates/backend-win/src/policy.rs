// SPDX-License-Identifier: Apache-2.0
//! Per-app output device through `IAudioPolicyConfigFactory`.
//!
//! Undocumented: it is what the *Settings → Sound → Volume mixer* page uses
//! (and EarTrumpet, SoundSwitch…). The interface id changed in Windows 10
//! 21H2; the method layout did not. A Windows update may break it, which is
//! why it lives here, behind [`PolicyConfig`], and nowhere else.
//!
//! Windows remembers the choice per app (by executable), across restarts, and
//! moves the app's running streams itself.

use std::ffi::c_void;

use windows::Win32::Media::Audio::{EDataFlow, ERole, eCommunications, eConsole, eMultimedia, eRender};
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::core::{HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, interface};

/// `\\?\SWD#MMDEVAPI#` + endpoint id + `#` + `DEVINTERFACE_AUDIO_RENDER`.
const MMDEVAPI_TOKEN: &str = r"\\?\SWD#MMDEVAPI#";
const DEVINTERFACE_AUDIO_RENDER: &str = "#{e6327cad-dcec-4949-ae8a-991e976a79d2}";

// Method names follow the COM vtable.
#[allow(non_snake_case)]
mod vtable {
use super::*;
macro_rules! policy_interface {
    ($name:ident, $iid:literal) => {
        // The factory is an IInspectable; its three methods come first.
        #[interface($iid)]
        pub unsafe trait $name: IUnknown {
            pub unsafe fn GetIids(&self) -> HRESULT;
            pub unsafe fn GetRuntimeClassName(&self) -> HRESULT;
            pub unsafe fn GetTrustLevel(&self) -> HRESULT;
            pub unsafe fn add_CtxVolumeChange(&self) -> HRESULT;
            pub unsafe fn remove_CtxVolumeChanged(&self) -> HRESULT;
            pub unsafe fn add_RingerVibrateStateChanged(&self) -> HRESULT;
            pub unsafe fn remove_RingerVibrateStateChange(&self) -> HRESULT;
            pub unsafe fn SetVolumeGroupGainForId(&self) -> HRESULT;
            pub unsafe fn GetVolumeGroupGainForId(&self) -> HRESULT;
            pub unsafe fn GetActiveVolumeGroupForEndpointId(&self) -> HRESULT;
            pub unsafe fn GetVolumeGroupsForEndpoint(&self) -> HRESULT;
            pub unsafe fn GetCurrentVolumeContext(&self) -> HRESULT;
            pub unsafe fn SetVolumeGroupMuteForId(&self) -> HRESULT;
            pub unsafe fn GetVolumeGroupMuteForId(&self) -> HRESULT;
            pub unsafe fn SetRingerVibrateState(&self) -> HRESULT;
            pub unsafe fn GetRingerVibrateState(&self) -> HRESULT;
            pub unsafe fn SetPreferredChatApplication(&self) -> HRESULT;
            pub unsafe fn ResetPreferredChatApplication(&self) -> HRESULT;
            pub unsafe fn GetPreferredChatApplication(&self) -> HRESULT;
            pub unsafe fn GetCurrentChatApplications(&self) -> HRESULT;
            pub unsafe fn add_ChatContextChanged(&self) -> HRESULT;
            pub unsafe fn remove_ChatContextChanged(&self) -> HRESULT;
            /// `device`: an `HSTRING` device interface path, or null to clear.
            pub unsafe fn SetPersistedDefaultAudioEndpoint(
                &self,
                pid: u32,
                flow: EDataFlow,
                role: ERole,
                device: *mut c_void,
            ) -> HRESULT;
            pub unsafe fn GetPersistedDefaultAudioEndpoint(
                &self,
                pid: u32,
                flow: EDataFlow,
                role: ERole,
                device: *mut *mut c_void,
            ) -> HRESULT;
            pub unsafe fn ClearAllPersistedApplicationDefaultEndpoints(&self) -> HRESULT;
        }
    };
}

policy_interface!(IAudioPolicyConfigFactory21H2, "ab3d4648-e242-459f-b02f-541c70306324");
policy_interface!(IAudioPolicyConfigFactoryDownlevel, "2a59116d-6c4f-45e0-a74f-707e3fef9258");
}
use vtable::{IAudioPolicyConfigFactory21H2, IAudioPolicyConfigFactoryDownlevel};

enum Factory {
    Current(IAudioPolicyConfigFactory21H2),
    Downlevel(IAudioPolicyConfigFactoryDownlevel),
}

/// The audio policy factory. Lives on the audio thread (COM MTA).
pub struct PolicyConfig(Factory);

const ROLES: [ERole; 3] = [eConsole, eMultimedia, eCommunications];

/// Takes ownership of a raw `HSTRING` handle.
///
/// # Safety
/// `raw` must be null or an `HSTRING` the caller owns.
unsafe fn hstring_from_raw(raw: *mut c_void) -> HSTRING {
    // SAFETY: HSTRING is a transparent wrapper over the handle (null = empty).
    unsafe { std::mem::transmute::<*mut c_void, HSTRING>(raw) }
}

fn hstring_as_raw(s: &HSTRING) -> *mut c_void {
    // SAFETY: borrows the handle without changing its reference count; the
    // callee does not take ownership.
    unsafe { std::mem::transmute_copy::<HSTRING, *mut c_void>(s) }
}

/// `{0.0.0.00000000}.{guid}` → the device interface path the policy wants.
pub fn interface_path(endpoint_id: &str) -> String {
    format!("{MMDEVAPI_TOKEN}{endpoint_id}{DEVINTERFACE_AUDIO_RENDER}")
}

/// The inverse of [`interface_path`]; `None` for anything else.
pub fn endpoint_from_path(path: &str) -> Option<&str> {
    let rest = path.strip_prefix(MMDEVAPI_TOKEN)?;
    let (id, suffix) = rest.split_once('#')?;
    suffix.eq_ignore_ascii_case(&DEVINTERFACE_AUDIO_RENDER[1..]).then_some(id)
}

impl PolicyConfig {
    pub fn new() -> windows::core::Result<Self> {
        let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        // SAFETY: plain WinRT activation; COM is initialised on this thread.
        unsafe {
            match RoGetActivationFactory::<IAudioPolicyConfigFactory21H2>(&class) {
                Ok(f) => Ok(Self(Factory::Current(f))),
                Err(_) => RoGetActivationFactory::<IAudioPolicyConfigFactoryDownlevel>(&class)
                    .map(|f| Self(Factory::Downlevel(f))),
            }
        }
    }

    fn set_one(&self, pid: u32, role: ERole, device: *mut c_void) -> HRESULT {
        // SAFETY: `device` is null or a live HSTRING borrowed for the call.
        unsafe {
            match &self.0 {
                Factory::Current(f) => f.SetPersistedDefaultAudioEndpoint(pid, eRender, role, device),
                Factory::Downlevel(f) => f.SetPersistedDefaultAudioEndpoint(pid, eRender, role, device),
            }
        }
    }

    /// Sends the app behind `pid` to `endpoint_id`, or back to the default
    /// device with `None`.
    pub fn set_app_output(&self, pid: u32, endpoint_id: Option<&str>) -> windows::core::Result<()> {
        let path = endpoint_id.map(|id| HSTRING::from(interface_path(id)));
        let raw = path.as_ref().map_or(std::ptr::null_mut(), hstring_as_raw);
        for role in ROLES {
            self.set_one(pid, role, raw).ok()?;
        }
        Ok(())
    }

    /// The endpoint the app behind `pid` is pinned to, if any.
    pub fn app_output(&self, pid: u32) -> windows::core::Result<Option<String>> {
        let mut raw: *mut c_void = std::ptr::null_mut();
        // SAFETY: on success `raw` receives an HSTRING we own.
        let path = unsafe {
            match &self.0 {
                Factory::Current(f) => f.GetPersistedDefaultAudioEndpoint(pid, eRender, eMultimedia, &mut raw),
                Factory::Downlevel(f) => f.GetPersistedDefaultAudioEndpoint(pid, eRender, eMultimedia, &mut raw),
            }
            .ok()?;
            hstring_from_raw(raw)
        };
        Ok(endpoint_from_path(&path.to_string_lossy()).map(str::to_owned))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip() {
        let id = "{0.0.0.00000000}.{11112222-3333-4444-5555-666677778888}";
        let p = interface_path(id);
        assert_eq!(p, r"\\?\SWD#MMDEVAPI#{0.0.0.00000000}.{11112222-3333-4444-5555-666677778888}#{e6327cad-dcec-4949-ae8a-991e976a79d2}");
        assert_eq!(endpoint_from_path(&p), Some(id));
        assert_eq!(endpoint_from_path(""), None);
        assert_eq!(endpoint_from_path(r"\\?\SWD#MMDEVAPI#x#{2eef81be-33fa-4800-9670-1cd474972c3f}"), None);
    }
}
