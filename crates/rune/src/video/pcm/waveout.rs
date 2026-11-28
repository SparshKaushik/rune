//! WinMM playback on the PCM worker. Three buffers keep the default device fed while bounding
//! the queued audio that a pause, seek, or rate change has to discard.

use std::cell::UnsafeCell;
use std::collections::VecDeque;
use std::ptr::null;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Media::Audio::{
    CALLBACK_EVENT, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR,
    WAVERR_STILLPLAYING, waveOutClose, waveOutGetErrorTextW, waveOutOpen,
    waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite,
};
use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};

const BUFFER_COUNT: usize = 3;
const HEADER_SIZE: u32 = std::mem::size_of::<WAVEHDR>() as u32;

struct Buffer {
    header: Box<UnsafeCell<WAVEHDR>>,
    samples: Vec<i16>,
}

impl Default for Buffer {
    fn default() -> Self {
        // A WAVEHDR starts with null pointers and all flags clear.
        Self { header: Box::new(UnsafeCell::new(unsafe { std::mem::zeroed() })), samples: Vec::new() }
    }
}

pub(super) struct Device {
    output: HWAVEOUT,
    event: HANDLE,
    channels: usize,
    pending: VecDeque<Buffer>,
    free: Vec<Buffer>,
}

impl Device {
    pub(super) fn open(channels: usize, rate: u32) -> Result<Self, String> {
        let block = u16::try_from(channels.saturating_mul(2)).ok().filter(|&size| size > 0)
            .ok_or_else(|| "invalid audio channel count".to_owned())?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: (block / 2),
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate.checked_mul(u32::from(block)).ok_or_else(|| "invalid audio sample rate".to_owned())?,
            nBlockAlign: block,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(format!("audio output: {}", std::io::Error::last_os_error()));
        }
        let mut output = std::ptr::null_mut();
        let result = unsafe { waveOutOpen(&mut output, WAVE_MAPPER, &format, event as usize, 0, CALLBACK_EVENT) };
        if let Err(error) = check(result) {
            unsafe { CloseHandle(event) };
            return Err(error);
        }
        Ok(Self { output, event, channels, pending: VecDeque::with_capacity(BUFFER_COUNT), free: Vec::with_capacity(BUFFER_COUNT) })
    }

    pub(super) fn write(&mut self, samples: &[i16]) -> Result<usize, String> {
        self.reclaim()?;
        while self.pending.len() == BUFFER_COUNT {
            if unsafe { ResetEvent(self.event) } == 0 {
                return Err(format!("audio output: {}", std::io::Error::last_os_error()));
            }
            // Reset before rechecking so a completion between the check and the wait wakes us.
            self.reclaim()?;
            if self.pending.len() == BUFFER_COUNT && unsafe { WaitForSingleObject(self.event, 3000) } != WAIT_OBJECT_0 {
                return Err("audio output stopped responding".into());
            }
        }
        let mut buffer = self.free.pop().unwrap_or_default();
        buffer.samples.clear();
        buffer.samples.extend_from_slice(samples);
        let header = buffer.header.get_mut();
        *header = unsafe { std::mem::zeroed() };
        header.lpData = buffer.samples.as_mut_ptr().cast();
        header.dwBufferLength = std::mem::size_of_val(samples) as u32;
        let header = buffer.header.get();
        // WinMM owns accesses to the header and sample memory from prepare through unprepare.
        check(unsafe { waveOutPrepareHeader(self.output, header, HEADER_SIZE) })?;
        self.pending.push_back(buffer);
        check(unsafe { waveOutWrite(self.output, header, HEADER_SIZE) })?;
        Ok(samples.len() / self.channels)
    }

    fn reclaim(&mut self) -> Result<(), String> {
        while let Some(buffer) = self.pending.front() {
            let code = unsafe { waveOutUnprepareHeader(self.output, buffer.header.get(), HEADER_SIZE) };
            if code == WAVERR_STILLPLAYING {
                break;
            }
            check(code)?;
            self.free.push(self.pending.pop_front().unwrap());
        }
        Ok(())
    }

    pub(super) fn delay(&mut self) -> Result<usize, String> {
        self.reclaim()?;
        Ok(self.pending.iter().map(|b| b.samples.len() / self.channels).sum())
    }

    pub(super) fn flush(&mut self) -> Result<(), String> {
        check(unsafe { waveOutReset(self.output) })?;
        self.reclaim()
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.flush();
        // Keep any buffers the driver failed to release alive rather than freeing their memory.
        for buffer in self.pending.drain(..) {
            std::mem::forget(buffer);
        }
        if unsafe { waveOutClose(self.output) } == 0 {
            unsafe { CloseHandle(self.event) };
        }
    }
}

fn check(code: u32) -> Result<(), String> {
    if code == 0 {
        return Ok(());
    }
    let mut message = [0u16; 256];
    let reason = if unsafe { waveOutGetErrorTextW(code, message.as_mut_ptr(), message.len() as u32) } == 0 {
        let end = message.iter().position(|&c| c == 0).unwrap_or(message.len());
        String::from_utf16_lossy(&message[..end])
    } else {
        format!("WinMM error {code}")
    };
    Err(format!("audio output: {reason}"))
}
