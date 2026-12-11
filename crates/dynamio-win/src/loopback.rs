//! WASAPI loopback capture: whatever the default output device is playing, as mono f32.
//! Not `Send`: create and use on one COM-initialised thread.

use anyhow::Result;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const BUFFERFLAGS_SILENT: u32 = 0x2;

#[derive(Clone, Copy, Debug)]
enum Sample {
    F32,
    I16,
    I32,
}

pub struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    sample: Sample,
    pub rate: u32,
}

impl Loopback {
    pub fn new() -> Result<Self> {
        unsafe {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let pwfx = client.GetMixFormat()?;
            let wfx: WAVEFORMATEX = *pwfx;
            let init = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                1_000_000, // 100 ms buffer (100-ns units)
                0,
                pwfx,
                None,
            );
            CoTaskMemFree(Some(pwfx as *const _));
            init?;
            let tag = wfx.wFormatTag;
            let bits = wfx.wBitsPerSample;
            let sample = match (tag, bits) {
                (WAVE_FORMAT_IEEE_FLOAT, _) | (WAVE_FORMAT_EXTENSIBLE, 32) => Sample::F32, // shared-mode mix is float in practice
                (WAVE_FORMAT_PCM, 16) | (WAVE_FORMAT_EXTENSIBLE, 16) => Sample::I16,
                (WAVE_FORMAT_PCM, 32) => Sample::I32,
                _ => anyhow::bail!("unsupported mix format tag={tag:#x} bits={bits}"),
            };
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture, channels: wfx.nChannels.max(1) as usize, sample, rate: wfx.nSamplesPerSec })
        }
    }

    /// Drains available packets into `out` (mono, -1..1). Errors mean the device went
    /// away (e.g. output switched): drop this and create a new one.
    pub fn read(&self, out: &mut Vec<f32>) -> Result<()> {
        unsafe {
            loop {
                let packet = self.capture.GetNextPacketSize()?;
                if packet == 0 {
                    return Ok(());
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let n = frames as usize;
                let ch = self.channels;
                if flags & BUFFERFLAGS_SILENT != 0 || data.is_null() {
                    out.extend(std::iter::repeat_n(0.0, n));
                } else {
                    match self.sample {
                        Sample::F32 => {
                            let s = std::slice::from_raw_parts(data as *const f32, n * ch);
                            out.extend(s.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
                        }
                        Sample::I16 => {
                            let s = std::slice::from_raw_parts(data as *const i16, n * ch);
                            out.extend(s.chunks_exact(ch).map(|f| f.iter().map(|&v| v as f32 / 32768.0).sum::<f32>() / ch as f32));
                        }
                        Sample::I32 => {
                            let s = std::slice::from_raw_parts(data as *const i32, n * ch);
                            out.extend(s.chunks_exact(ch).map(|f| f.iter().map(|&v| v as f32 / 2_147_483_648.0).sum::<f32>() / ch as f32));
                        }
                    }
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}
