// SPDX-License-Identifier: Apache-2.0
//! Process loopback capture: records the audio one app (and its child
//! processes) plays, before Windows mixes it into an output. Windows 10
//! 2004+ / Windows 11. This is how one app gets played on several devices at
//! once: Windows gives each app a single output, so Boom Box captures the app
//! and renders the copies itself.

use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient,
    IAudioClient, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, IUnknown, Interface, Ref, implement};

/// Captured audio is always delivered as 48 kHz stereo `f32`, interleaved.
pub const RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);
/// Shared-mode buffer the engine fills between our reads.
const BUFFER_100NS: i64 = 200 * 10_000;

pub fn float_format(rate: u32, channels: u16) -> WAVEFORMATEX {
    let block = channels * 4;
    WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: channels,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * u32::from(block),
        nBlockAlign: block,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _op: Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// A running capture of one process tree. Lives on the thread that made it
/// (COM must be initialised there).
pub struct ProcessCapture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

impl ProcessCapture {
    /// Starts capturing `pid` and its children.
    pub fn start(pid: u32) -> windows::core::Result<Self> {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        // Never dropped: PROPVARIANT's Drop would PropVariantClear the blob,
        // i.e. CoTaskMemFree our stack copy of `params`.
        let prop = std::mem::ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 {
                        blob: BLOB {
                            cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                            pBlobData: (&raw mut params).cast(),
                        },
                    },
                }),
            },
        });
        let (tx, rx) = mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();
        // SAFETY: `params` and `prop` outlive the activation, which we wait for.
        unsafe {
            let op =
                ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*prop), &handler)?;
            rx.recv_timeout(ACTIVATE_TIMEOUT).map_err(|_| windows::core::Error::from(HRESULT(0x8000_000Eu32 as i32)))?;
            let mut hr = HRESULT(0);
            let mut unk: Option<IUnknown> = None;
            op.GetActivateResult(&mut hr, &mut unk)?;
            hr.ok()?;
            let client: IAudioClient = unk.ok_or_else(|| windows::core::Error::from(HRESULT(0x8000_4005u32 as i32)))?.cast()?;
            let format = float_format(RATE, CHANNELS);
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                BUFFER_100NS,
                0,
                &format,
                None,
            )?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture })
        }
    }

    /// Appends everything captured since the last call to `out`
    /// (interleaved stereo). Silence the app didn't play comes as zeros.
    pub fn read(&mut self, out: &mut Vec<f32>) -> windows::core::Result<()> {
        self.read_packets(|frames, _| out.extend_from_slice(frames))
    }

    /// Hands every packet captured since the last call to `f`: interleaved
    /// stereo samples and the time of the packet's first frame (QPC, in
    /// 100 ns units), i.e. when the audio engine mixed it for the app's output.
    pub fn read_packets(&mut self, mut f: impl FnMut(&[f32], u64)) -> windows::core::Result<()> {
        let mut silence = Vec::new();
        // SAFETY: the buffer pointer is valid for `frames * CHANNELS` floats
        // until ReleaseBuffer.
        unsafe {
            loop {
                if self.capture.GetNextPacketSize()? == 0 {
                    return Ok(());
                }
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                let mut qpc = 0u64;
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))?;
                let n = frames as usize * CHANNELS as usize;
                // AUDCLNT_BUFFERFLAGS_SILENT
                if flags & 0x2 != 0 || data.is_null() {
                    silence.resize(n, 0.0);
                    f(&silence, qpc);
                } else {
                    f(std::slice::from_raw_parts(data as *const f32, n), qpc);
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
    }
}

impl Drop for ProcessCapture {
    fn drop(&mut self) {
        // SAFETY: stopping our own stream.
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
