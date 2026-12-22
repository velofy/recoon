//! The door between the apps and the engine. The engine is the `.rt` files, unchanged.
//! The Mac app comes in through the C functions below, which only turn C pointers into slices,
//! because the Rattle dialect does not allow that. The Windows app is Rust and uses the modules.
#![allow(dead_code)]

mod kernel {
    include!(concat!(env!("OUT_DIR"), "/kernel.rs"));
}
#[path = "../src/checks.rt"]
mod checks;
#[path = "../src/mixer.rt"]
pub mod mixer;
#[path = "../src/picture.rt"]
pub mod picture;
#[path = "../src/timeline.rt"]
pub mod timeline;

pub struct Engine {
    timeline: timeline::Timeline,
    mixer: mixer::Mixer,
}

#[repr(C)]
pub struct RecoonPlan {
    width: u32,
    height: u32,
    hevc: bool,
    bits_per_second: u64,
}

#[no_mangle]
pub extern "C" fn recoon_plan(width: u32, height: u32, fps: u32) -> RecoonPlan {
    let p = picture::plan(width, height, fps);
    RecoonPlan { width: p.width, height: p.height, hevc: p.hevc, bits_per_second: p.bits_per_second }
}

#[no_mangle]
pub extern "C" fn recoon_new() -> *mut Engine {
    Box::into_raw(Box::new(Engine { timeline: timeline::Timeline::new(), mixer: mixer::Mixer::new(2) }))
}

/// # Safety
/// `e` came from `recoon_new` and is not used again. The same holds for `e` in every call below,
/// and one engine is used from one thread at a time.
#[no_mangle]
pub unsafe extern "C" fn recoon_free(e: *mut Engine) {
    drop(Box::from_raw(e));
}

#[no_mangle]
pub unsafe extern "C" fn recoon_begin(e: *mut Engine, t: u64) {
    (*e).timeline.begin(t)
}

#[no_mangle]
pub unsafe extern "C" fn recoon_pause(e: *mut Engine, t: u64) {
    (*e).timeline.pause(t)
}

#[no_mangle]
pub unsafe extern "C" fn recoon_resume(e: *mut Engine, t: u64) {
    (*e).timeline.resume(t)
}

#[no_mangle]
pub unsafe extern "C" fn recoon_elapsed(e: *const Engine, t: u64) -> u64 {
    (*e).timeline.elapsed(t)
}

/// False when the moment is not in the video. `out` is written only when true.
#[no_mangle]
pub unsafe extern "C" fn recoon_map(e: *const Engine, t: u64, out: *mut u64) -> bool {
    match (*e).timeline.map(t) {
        Some(v) => {
            *out = v;
            true
        }
        None => false,
    }
}

/// `samples` holds `count` floats.
#[no_mangle]
pub unsafe extern "C" fn recoon_add(e: *mut Engine, source: usize, samples: *const f32, count: usize, at: u64) {
    (*e).mixer.add(source, std::slice::from_raw_parts(samples, count), at)
}

#[no_mangle]
pub unsafe extern "C" fn recoon_position(e: *const Engine) -> u64 {
    (*e).mixer.position()
}

/// Writes at most `room` floats to `out` and returns how many.
#[no_mangle]
pub unsafe extern "C" fn recoon_take(e: *mut Engine, frame: u64, out: *mut f32, room: usize) -> usize {
    let taken = (*e).mixer.take(frame, room);
    assert!(taken.len() <= room);
    std::ptr::copy_nonoverlapping(taken.as_ptr(), out, taken.len());
    taken.len()
}

#[cfg(test)]
mod tests {
    #[test]
    fn engine() {
        assert_eq!(crate::checks::run(), Vec::<&str>::new());
    }

    #[test]
    fn through_the_door() {
        unsafe {
            let e = crate::recoon_new();
            crate::recoon_begin(e, 1_000);
            let mut t = 0;
            assert!(!crate::recoon_map(e, 999, &mut t));
            assert!(crate::recoon_map(e, 1_500, &mut t));
            assert_eq!(t, 500);
            let tone = [0.5f32; 20];
            crate::recoon_add(e, 0, tone.as_ptr(), tone.len(), 0);
            let mut out = [9.0f32; 24];
            assert_eq!(crate::recoon_take(e, 10, out.as_mut_ptr(), 24), 20);
            assert!((out[19] - 0.5).abs() < 0.0001 && out[20] == 9.0);
            crate::recoon_free(e);
        }
    }
}
