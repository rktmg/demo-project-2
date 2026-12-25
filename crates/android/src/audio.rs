// SPDX-License-Identifier: GPL-3.0-only
//! Loudspeaker and microphone through AAudio, the C interface that Android has since version 8.
use droiddesk_core::{Error, Result};
use droiddesk_runtime::audio::{Microphone, Speaker, RATE};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::OnceLock;

type Handle = *mut c_void;
type Set = unsafe extern "C" fn(Handle, i32);
type Step = unsafe extern "C" fn(Handle) -> i32;

const OUTPUT: i32 = 0;
const INPUT: i32 = 1;
const FORMAT_I16: i32 = 1;
const PERFORMANCE_LOW_LATENCY: i32 = 12;
const CHANNELS: usize = 2;
/// Two channels of 16 bits.
const FRAME: usize = CHANNELS * 2;
/// Long enough for a busy phone, short enough that stopping the desktop does not hang.
const LIMIT_NS: i64 = 500_000_000;

/// The functions of `libaaudio.so`. Loaded when needed, so the app has no fixed link to it.
struct Library {
    text: unsafe extern "C" fn(i32) -> *const c_char,
    builder: unsafe extern "C" fn(*mut Handle) -> i32,
    direction: Set,
    rate: Set,
    channels: Set,
    format: Set,
    performance: Set,
    open: unsafe extern "C" fn(Handle, *mut Handle) -> i32,
    delete_builder: Step,
    start: Step,
    close: Step,
    burst: Step,
    buffer: unsafe extern "C" fn(Handle, i32) -> i32,
    write: unsafe extern "C" fn(Handle, *const c_void, i32, i64) -> i32,
    read: unsafe extern "C" fn(Handle, *mut c_void, i32, i64) -> i32,
}

extern "C" {
    fn dlopen(file: *const c_char, flags: c_int) -> Handle;
    fn dlsym(library: Handle, name: *const c_char) -> Handle;
}

// The type of each function comes from its field.
#[allow(clippy::missing_transmute_annotations)]
fn load() -> Option<Library> {
    const RTLD_NOW: c_int = 2;
    // SAFETY: a library of the system, named by a constant; it is never unloaded.
    let library = unsafe { dlopen(c"libaaudio.so".as_ptr(), RTLD_NOW) };
    if library.is_null() {
        return None;
    }
    macro_rules! get {
        ($name:literal) => {{
            // SAFETY: the library is open and the name ends with a zero byte.
            let f = unsafe { dlsym(library, $name.as_ptr()) };
            if f.is_null() {
                return None;
            }
            // SAFETY: each field has the type that <aaudio/AAudio.h> gives this function.
            unsafe { std::mem::transmute::<Handle, _>(f) }
        }};
    }
    Some(Library {
        text: get!(c"AAudio_convertResultToText"),
        builder: get!(c"AAudio_createStreamBuilder"),
        direction: get!(c"AAudioStreamBuilder_setDirection"),
        rate: get!(c"AAudioStreamBuilder_setSampleRate"),
        channels: get!(c"AAudioStreamBuilder_setChannelCount"),
        format: get!(c"AAudioStreamBuilder_setFormat"),
        performance: get!(c"AAudioStreamBuilder_setPerformanceMode"),
        open: get!(c"AAudioStreamBuilder_openStream"),
        delete_builder: get!(c"AAudioStreamBuilder_delete"),
        start: get!(c"AAudioStream_requestStart"),
        close: get!(c"AAudioStream_close"),
        burst: get!(c"AAudioStream_getFramesPerBurst"),
        buffer: get!(c"AAudioStream_setBufferSizeInFrames"),
        write: get!(c"AAudioStream_write"),
        read: get!(c"AAudioStream_read"),
    })
}

fn library() -> Result<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(load)
        .as_ref()
        .ok_or_else(|| Error::other("AAudio is missing on this phone"))
}

struct Stream {
    library: &'static Library,
    handle: Handle,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: opened by `open`, closed only here.
        unsafe { (self.library.close)(self.handle) };
    }
}

fn check(library: &Library, what: &str, result: i32) -> Result<i32> {
    if result >= 0 {
        return Ok(result);
    }
    // SAFETY: returns a constant text for every number.
    let text = unsafe { CStr::from_ptr((library.text)(result)) };
    Err(Error::other(format!("{what}: {}", text.to_string_lossy())))
}

fn open(direction: i32) -> Result<Stream> {
    let l = library()?;
    let mut builder = std::ptr::null_mut();
    // SAFETY: writes the new builder into our variable.
    check(l, "AAudio", unsafe { (l.builder)(&mut builder) })?;
    let mut handle = std::ptr::null_mut();
    // SAFETY: the builder is valid until it is deleted here; the stream does not depend on it.
    let opened = unsafe {
        (l.direction)(builder, direction);
        (l.rate)(builder, RATE as i32);
        (l.channels)(builder, CHANNELS as i32);
        (l.format)(builder, FORMAT_I16);
        (l.performance)(builder, PERFORMANCE_LOW_LATENCY);
        let opened = (l.open)(builder, &mut handle);
        (l.delete_builder)(builder);
        opened
    };
    check(l, "open the sound device", opened)?;
    let stream = Stream { library: l, handle };
    // SAFETY: the stream is open.
    unsafe {
        if direction == OUTPUT {
            // Programs under PRoot are not always on time. Eight bursts are 15 to 80 ms.
            (l.buffer)(handle, (l.burst)(handle).max(96) * 8);
        }
        check(l, "start the sound device", (l.start)(handle))?;
    }
    Ok(stream)
}

pub fn speaker() -> Result<Box<dyn Speaker>> {
    Ok(Box::new(open(OUTPUT)?))
}

pub fn microphone() -> Result<Box<dyn Microphone>> {
    Ok(Box::new(open(INPUT)?))
}

impl Speaker for Stream {
    fn play(&mut self, mut samples: &[u8]) -> Result<()> {
        while samples.len() >= FRAME {
            let frames = (samples.len() / FRAME) as i32;
            // SAFETY: `samples` holds that many frames, and the call does not keep the pointer.
            let done = unsafe {
                (self.library.write)(self.handle, samples.as_ptr().cast(), frames, LIMIT_NS)
            };
            let done = check(self.library, "play sound", done)? as usize;
            if done == 0 {
                return Err(Error::other("the loudspeaker does not take any sound"));
            }
            samples = &samples[(done * FRAME).min(samples.len())..];
        }
        Ok(())
    }
}

impl Microphone for Stream {
    fn record(&mut self, mut samples: &mut [u8]) -> Result<()> {
        while samples.len() >= FRAME {
            let frames = (samples.len() / FRAME) as i32;
            // SAFETY: `samples` has room for that many frames, and the call does not keep it.
            let done = unsafe {
                (self.library.read)(self.handle, samples.as_mut_ptr().cast(), frames, LIMIT_NS)
            };
            let done = check(self.library, "record sound", done)? as usize;
            if done == 0 {
                return Err(Error::other("the microphone does not send any sound"));
            }
            let end = (done * FRAME).min(samples.len());
            samples = &mut samples[end..];
        }
        Ok(())
    }
}
