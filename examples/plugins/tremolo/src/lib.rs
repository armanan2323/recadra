//! Example of an audio plugin for Recadra.
//!
//! It changes the volume periodically. The functions below are the complete interface,
//! which is described in `docs/PLUGINS.md`.

#![no_std]

use core::cell::UnsafeCell;

const MAX_CHANNELS: usize = 8;
const MAX_FRAMES: usize = 4096;

struct State {
    buffers: [[f32; MAX_FRAMES]; MAX_CHANNELS],
    channels: usize,
    sample_rate: f32,
    /// Changes per second.
    rate: f32,
    /// 0 changes nothing, 1 goes down to silence.
    depth: f32,
    /// Position within one period, from 0 to 1.
    phase: f32,
}

struct Shared(UnsafeCell<State>);

// SAFETY: a plugin has only one thread, and Recadra calls one function at a time.
unsafe impl Sync for Shared {}

static STATE: Shared = Shared(UnsafeCell::new(State {
    buffers: [[0.0; MAX_FRAMES]; MAX_CHANNELS],
    channels: 0,
    sample_rate: 48_000.0,
    rate: 5.0,
    depth: 0.5,
    phase: 0.0,
}));

fn state() -> &'static mut State {
    // SAFETY: every exported function calls this once and does not call the others, so
    // there is never a second reference.
    unsafe { &mut *STATE.0.get() }
}

#[link(wasm_import_module = "recadra")]
unsafe extern "C" {
    safe fn log(pointer: *const u8, len: usize);
}

/// The version of the interface this plugin was written for.
#[unsafe(no_mangle)]
pub extern "C" fn recadra_api_version() -> i32 {
    2
}

/// Called once before anything else. Returns 0 when the format is supported.
#[unsafe(no_mangle)]
pub extern "C" fn recadra_init(sample_rate: f32, channels: i32, max_frames: i32) -> i32 {
    if !(1..=MAX_CHANNELS as i32).contains(&channels) || max_frames > MAX_FRAMES as i32 {
        return 1;
    }
    let state = state();
    state.sample_rate = sample_rate;
    state.channels = channels as usize;
    let message = "tremolo is ready";
    log(message.as_ptr(), message.len());
    0
}

/// Where Recadra puts the samples of a channel and reads them again.
#[unsafe(no_mangle)]
pub extern "C" fn recadra_buffer(channel: i32) -> *mut f32 {
    state().buffers[channel as usize].as_mut_ptr()
}

/// Changes a setting. The index is its position in `plugin.json`.
#[unsafe(no_mangle)]
pub extern "C" fn recadra_set_param(index: i32, value: f32) {
    match index {
        0 => state().rate = value,
        1 => state().depth = value,
        _ => {}
    }
}

/// Changes the samples in the buffers.
#[unsafe(no_mangle)]
pub extern "C" fn recadra_process(frames: i32) {
    let state = state();
    let step = state.rate / state.sample_rate;
    for i in 0..(frames as usize).min(MAX_FRAMES) {
        // A smooth wave from 0 to 1 and back, close to a sine.
        let triangle = if state.phase < 0.5 {
            state.phase * 2.0
        } else {
            2.0 - state.phase * 2.0
        };
        let wave = triangle * triangle * (3.0 - 2.0 * triangle);
        let gain = 1.0 - state.depth * wave;
        for buffer in &mut state.buffers[..state.channels] {
            buffer[i] *= gain;
        }
        state.phase += step;
        if state.phase >= 1.0 {
            state.phase -= 1.0;
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // Stops the plugin. Recadra then switches it off and explains it to the user.
    core::arch::wasm32::unreachable()
}
