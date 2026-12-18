//! The decoder lends an immutable CVPixelBuffer. One pending raw picture, one worker,
//! at most two compressed access units. No locks held across VideoToolbox calls.
use std::ffi::c_void;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicI32, Ordering},
    mpsc::{Receiver, SyncSender, sync_channel},
};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn CFRetain(image: *mut c_void) -> *mut c_void;
    fn CFRelease(image: *mut c_void);
    fn duo_vt_create(image: *mut c_void) -> *mut c_void;
    fn duo_vt_destroy(codec: *mut c_void);
    fn duo_vt_encode(
        codec: *mut c_void,
        image: *mut c_void,
        pts: i64,
        rate: i32,
        force: bool,
        dst: *mut u8,
        cap: usize,
        idr: *mut bool,
    ) -> usize;
}

struct Picture {
    image: *mut c_void,
    pts: u64,
    received: Instant,
}
// SAFETY: the producer retains a read-only CoreVideo image until the worker releases it.
unsafe impl Send for Picture {}
impl Drop for Picture {
    fn drop(&mut self) {
        unsafe { CFRelease(self.image) }
    }
}
struct Session(*mut c_void);
impl Drop for Session {
    fn drop(&mut self) {
        unsafe { duo_vt_destroy(self.0) }
    }
}

static INPUT: Mutex<Option<SyncSender<Picture>>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// # Safety
/// image must be an immutable live CVPixelBuffer for the duration of this call.
pub unsafe fn submit(image: *mut c_void, ns: u64) {
    if !ACTIVE.load(Ordering::Relaxed) || image.is_null() {
        return;
    }
    let Ok(input) = INPUT.try_lock() else { return };
    if let Some(tx) = input.as_ref() {
        let pts = ((ns as u128 * 90_000 + 500_000_000) / 1_000_000_000) as u64;
        let _ = tx.try_send(Picture {
            image: unsafe { CFRetain(image) },
            pts,
            received: Instant::now(),
        });
    }
}

pub(crate) struct Unit {
    pub data: Arc<[u8]>,
    pub pts: u64,
    pub idr: bool,
    pub received: Instant,
    pub cost_us: u64,
}
pub(crate) struct Encoder {
    pub output: Receiver<Unit>,
    rate: Arc<AtomicI32>,
    force: Arc<AtomicBool>,
}
impl Encoder {
    pub fn start(rate: i32) -> Option<Self> {
        let (tx, rx) = sync_channel::<Picture>(1);
        let (encoded, output) = sync_channel(2);
        let rate = Arc::new(AtomicI32::new(rate));
        let force = Arc::new(AtomicBool::new(true));
        let target = rate.clone();
        let key = force.clone();
        let mut input = INPUT.lock().ok()?;
        if input.is_some() {
            return None;
        }
        std::thread::Builder::new()
            .name("duo-vt".into())
            .spawn(move || {
                let mut codec = None;
                let mut dst = vec![0; 1024 * 1024];
                let mut next = 0u64;
                while let Ok(pic) = rx.recv() {
                    if pic.received.elapsed() > Duration::from_millis(30) {
                        continue;
                    }
                    // Keep 60 Hz pacing despite modest RTP timestamp jitter.
                    if pic.pts.saturating_add(180) < next {
                        continue;
                    }
                    if codec.is_none() {
                        let ptr = unsafe { duo_vt_create(pic.image) };
                        if ptr.is_null() {
                            break;
                        }
                        codec = Some(Session(ptr));
                        if pic.received.elapsed() > Duration::from_millis(30) {
                            continue;
                        }
                    }
                    let start = Instant::now();
                    let mut idr = false;
                    let force = key.swap(false, Ordering::AcqRel);
                    let len = unsafe {
                        duo_vt_encode(
                            codec.as_ref().unwrap().0,
                            pic.image,
                            pic.pts as i64,
                            target.load(Ordering::Relaxed),
                            force,
                            dst.as_mut_ptr(),
                            dst.len(),
                            &mut idr,
                        )
                    };
                    if len == 0 || len > dst.len() {
                        break;
                    }
                    next = next.max(pic.pts.saturating_sub(180)).saturating_add(1500);
                    let cost_us = start.elapsed().as_micros() as u64;
                    if pic.received.elapsed() > Duration::from_millis(50)
                        || encoded
                            .try_send(Unit {
                                data: Arc::from(&dst[..len]),
                                pts: pic.pts,
                                idr,
                                received: pic.received,
                                cost_us,
                            })
                            .is_err()
                    {
                        key.store(true, Ordering::Release);
                    }
                }
            })
            .ok()?;
        *input = Some(tx);
        ACTIVE.store(true, Ordering::Release);
        Some(Self {
            output,
            rate,
            force,
        })
    }
    pub fn bitrate(&self, rate: i32) {
        self.rate.store(rate, Ordering::Relaxed)
    }
    pub fn refresh(&self) {
        self.force.store(true, Ordering::Release)
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
        *INPUT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        // Closing the input lets the worker tear down VT without blocking the host.
    }
}
