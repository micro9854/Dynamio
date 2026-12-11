//! Master volume of the default playback device via `IAudioEndpointVolume`.
//! Not `Send`: create and use it on one COM-initialised thread.

use anyhow::Result;
use dynamio_core::AudioState;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

pub struct Audio {
    enumerator: IMMDeviceEnumerator,
}

impl Audio {
    /// Requires COM on this thread (see [`crate::com_init_mta`]).
    pub fn new() -> Result<Self> {
        let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        Ok(Self { enumerator })
    }

    /// Re-resolved every call so switching output devices (headphones, HDMI) just works.
    fn endpoint(&self) -> Result<IAudioEndpointVolume> {
        unsafe {
            let dev = self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            Ok(dev.Activate(CLSCTX_ALL, None)?)
        }
    }

    pub fn state(&self) -> Result<AudioState> {
        let ep = self.endpoint()?;
        unsafe { Ok(AudioState { volume: ep.GetMasterVolumeLevelScalar()?, muted: ep.GetMute()?.as_bool() }) }
    }

    pub fn set_volume(&self, v: f32) -> Result<()> {
        let ep = self.endpoint()?;
        unsafe {
            ep.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null())?;
            if v > 0.0 && ep.GetMute()?.as_bool() {
                ep.SetMute(false, std::ptr::null())?;
            }
        }
        Ok(())
    }

    pub fn toggle_mute(&self) -> Result<()> {
        let ep = self.endpoint()?;
        unsafe {
            let m = ep.GetMute()?.as_bool();
            ep.SetMute(!m, std::ptr::null())?;
        }
        Ok(())
    }
}
