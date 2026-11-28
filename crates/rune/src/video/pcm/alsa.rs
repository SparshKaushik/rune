use std::ffi::{CStr, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::OnceLock;

/// The few libasound calls a blocking writer needs.
struct Alsa {
    open: unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int,
    set_params: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
    prepare: unsafe extern "C" fn(*mut c_void) -> c_int,
    writei: unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong) -> c_long,
    recover: unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int,
    delay: unsafe extern "C" fn(*mut c_void, *mut c_long) -> c_int,
    drop: unsafe extern "C" fn(*mut c_void) -> c_int,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
    strerror: unsafe extern "C" fn(c_int) -> *const c_char,
    _lib: libloading::Library,
}

fn alsa() -> Result<&'static Alsa, String> {
    static ALSA: OnceLock<Result<Alsa, String>> = OnceLock::new();
    ALSA.get_or_init(|| {
        let missing = |e: libloading::Error| format!("no audio output (libasound.so.2): {e}");
        // SAFETY: libasound's initializers have no preconditions, and each symbol below is
        // typed as alsa/pcm.h declares it.
        unsafe {
            let lib = libloading::Library::new("libasound.so.2").map_err(missing)?;
            unsafe fn sym<T: Copy>(lib: &libloading::Library, name: &[u8]) -> Result<T, libloading::Error> {
                unsafe { lib.get::<T>(name).map(|s| *s) }
            }
            Ok(Alsa {
                open: sym(&lib, b"snd_pcm_open\0").map_err(missing)?,
                set_params: sym(&lib, b"snd_pcm_set_params\0").map_err(missing)?,
                prepare: sym(&lib, b"snd_pcm_prepare\0").map_err(missing)?,
                writei: sym(&lib, b"snd_pcm_writei\0").map_err(missing)?,
                recover: sym(&lib, b"snd_pcm_recover\0").map_err(missing)?,
                delay: sym(&lib, b"snd_pcm_delay\0").map_err(missing)?,
                drop: sym(&lib, b"snd_pcm_drop\0").map_err(missing)?,
                close: sym(&lib, b"snd_pcm_close\0").map_err(missing)?,
                strerror: sym(&lib, b"snd_strerror\0").map_err(missing)?,
                _lib: lib,
            })
        }
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// An open playback stream on ALSA's default device, closed when dropped.
pub(super) struct Device {
    alsa: &'static Alsa,
    pcm: *mut c_void,
    channels: usize,
}

impl Device {
    pub(super) fn open(channels: usize, rate: u32) -> Result<Self, String> {
        let alsa = alsa()?;
        let mut pcm = std::ptr::null_mut();
        // SND_PCM_STREAM_PLAYBACK, blocking.
        check(alsa, unsafe { (alsa.open)(&mut pcm, c"default".as_ptr(), 0, 0) })?;
        let device = Self { alsa, pcm, channels };
        // SND_PCM_FORMAT_S16 in native byte order, SND_PCM_ACCESS_RW_INTERLEAVED, resampled
        // when the device runs at another rate, 100 ms of latency.
        let format = if cfg!(target_endian = "little") { 2 } else { 3 };
        check(alsa, unsafe { (alsa.set_params)(pcm, format, 3, channels as c_uint, rate, 1, 100_000) })?;
        Ok(device)
    }

    /// Blocks until the device takes some of `samples`; returns the frames it took.
    pub(super) fn write(&mut self, samples: &[i16]) -> Result<usize, String> {
        let frames = (samples.len() / self.channels) as c_ulong;
        let n = unsafe { (self.alsa.writei)(self.pcm, samples.as_ptr().cast(), frames) };
        if n >= 0 {
            return Ok(n as usize);
        }
        // An underrun (or a suspend) restarts the stream.
        check(self.alsa, unsafe { (self.alsa.recover)(self.pcm, n as c_int, 1) }).map(|()| 0)
    }

    /// Frames written but not yet heard.
    pub(super) fn delay(&mut self) -> Result<usize, String> {
        let mut delay: c_long = 0;
        let ok = unsafe { (self.alsa.delay)(self.pcm, &mut delay) } == 0;
        Ok(if ok { delay.max(0) as usize } else { 0 })
    }

    /// Drops what the device holds, for a seek.
    pub(super) fn flush(&mut self) -> Result<(), String> {
        unsafe {
            (self.alsa.drop)(self.pcm);
            (self.alsa.prepare)(self.pcm);
        }
        Ok(())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            (self.alsa.drop)(self.pcm);
            (self.alsa.close)(self.pcm);
        }
    }
}

fn check(alsa: &Alsa, code: c_int) -> Result<(), String> {
    if code >= 0 {
        return Ok(());
    }
    let reason = unsafe { CStr::from_ptr((alsa.strerror)(code)) };
    Err(format!("audio output: {}", reason.to_string_lossy()))
}
