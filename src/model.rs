//! PyTorch checkpoint import, streaming inference and six-voice note decoding.
// The streaming adapter and note decoder draw on gdi2m 0.1.0.
// https://github.com/maximmashkov1/gdi2m/blob/0.1.0/tools/gdi2m/gdi2m_core.h
// Copyright (c) 2026 Maxim Mashkov
// MIT License — see scripts/licenses/gdi2m.txt.

#[path = "gdi2m.rs"]
mod gdi2m;
use ort::{
    session::{Session, SessionInputValue},
    value::{DynValue, Tensor},
};
use std::{io::Read, path::Path, sync::Arc};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const HOP: usize = 128;
const P: usize = 53;
const ONSET: f32 = 0.85;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
fn read_checkpoint(path: &Path) -> Result<Vec<u8>> {
    if !path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("pt"))
    {
        return Err("expected .pt".into());
    }
    let mut data = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > MAX_BYTES {
        return Err("package too large".into());
    }
    Ok(data)
}
pub(crate) fn installed() -> Result<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    let base = std::env::home_dir()
        .ok_or("missing home directory")?
        .join("Library/Application Support");
    #[cfg(not(target_os = "macos"))]
    let base = std::env::var_os("LOCALAPPDATA").ok_or("missing LOCALAPPDATA")?;
    Ok(Path::new(&base).join("gt2midi/model.pt"))
}
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn import(path: &Path, dest: &Path) -> Result<()> {
    let data = read_checkpoint(path)?;
    init_runtime()?;
    let mut candidate = Model::from_checkpoint(&data, 1)?;
    candidate.step(&[0.; HOP], |_, _| {})?;
    let parent = dest.parent().ok_or("missing model directory")?;
    std::fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        "import-{}-{:?}.tmp",
        std::process::id(),
        std::thread::current().id()
    ));
    use std::io::Write;
    let mut f = std::fs::File::create_new(&tmp)?;
    let result = f.write_all(&data).and_then(|_| f.sync_all());
    drop(f);
    if let Err(err) = result.and_then(|_| std::fs::rename(&tmp, dest)) {
        let _ = std::fs::remove_file(tmp);
        return Err(err.into());
    }
    Ok(())
}
#[cfg(windows)]
fn bundled_runtime() -> Option<std::path::PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    // current_exe() points at the DAW. Resolve the module containing this code.
    let mut module = std::ptr::null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let mut path = vec![0u16; 32768];
    // SAFETY: FROM_ADDRESS treats the pointer as an address within this loaded
    // module. The handle is borrowed and the output buffer holds len WCHARs.
    let n = unsafe {
        if GetModuleHandleExW(
            flags,
            bundled_runtime as *const () as *const u16,
            &mut module,
        ) == 0
        {
            return None;
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    if n == 0 || n >= path.len() {
        return None;
    }
    let dll = PathBuf::from(OsString::from_wide(&path[..n])).with_file_name("onnxruntime.dll");
    dll.is_file().then_some(dll)
}

#[cfg(target_os = "macos")]
fn bundled_runtime() -> Option<std::path::PathBuf> {
    use std::{ffi::CStr, os::unix::ffi::OsStrExt};
    let mut info = std::mem::MaybeUninit::uninit();
    // SAFETY: the function belongs to the loaded plugin. dladdr initializes info
    // on success and its image name remains valid while this code is running.
    let name = unsafe {
        if libc::dladdr(bundled_runtime as *const _, info.as_mut_ptr()) == 0 {
            return None;
        }
        let ptr = info.assume_init().dli_fname;
        if ptr.is_null() {
            return None;
        }
        CStr::from_ptr(ptr)
    };
    let image = Path::new(std::ffi::OsStr::from_bytes(name.to_bytes()));
    let path = image
        .parent()?
        .parent()?
        .join("Frameworks/libonnxruntime.dylib");
    path.is_file().then_some(path)
}

pub(crate) fn init_runtime() -> Result<()> {
    let dll = std::env::var_os("ORT_DYLIB_PATH").map(std::path::PathBuf::from);
    #[cfg(any(windows, target_os = "macos"))]
    let dll = bundled_runtime().or(dll);
    let dll = dll.ok_or("missing ONNX Runtime library")?;
    if !dll.is_absolute() || !dll.is_file() {
        return Err("invalid ONNX Runtime path".into());
    }
    ort::init_from(dll.to_str().ok_or("invalid ONNX Runtime path")?).commit()?;
    Ok(())
}

#[derive(Default)]
struct Key {
    blocked: bool,
    held: bool,
    quiet: u8,
}
pub struct Model {
    front: gdi2m::Front,
    session: Session,
    states: Vec<DynValue>,
    keys: [Key; P],
}
impl Model {
    pub fn load(root: &Path, threads: usize) -> Result<Self> {
        Self::from_checkpoint(&read_checkpoint(root)?, threads)
    }
    fn from_checkpoint(data: &[u8], threads: usize) -> Result<Self> {
        let gdi2m::Network {
            graph,
            states: shapes,
            front,
        } = gdi2m::load(data)?;
        let session = Session::builder()?
            .with_intra_threads(threads)?
            .commit_from_memory(&graph)?;
        let mut states = Vec::new();
        for shape in shapes {
            let size = shape.iter().product();
            states.push(Tensor::from_array((shape, vec![0f32; size]))?.into_dyn());
        }
        Ok(Self {
            front,
            session,
            states,
            keys: std::array::from_fn(|_| Key::default()),
        })
    }
    /// One 24 kHz hop. The callback receives (MIDI note, is_on).
    pub fn step(&mut self, x: &[f32; HOP], mut event: impl FnMut(u8, bool)) -> Result<()> {
        let spec = Tensor::from_array(([1, 2, 256, 1], self.front.features(x)))?;
        let mut feed: Vec<SessionInputValue> = vec![spec.into()];
        feed.extend(self.states.iter().map(SessionInputValue::from));
        let outputs = self.session.run(feed.as_slice())?;
        let prob = |index: usize| -> Result<[f32; P]> {
            let (_, data) = outputs[index].try_extract_tensor::<f32>()?;
            let values: [f32; P] = data.try_into()?;
            if !values.iter().all(|x| x.is_finite()) {
                return Err("non-finite model output".into());
            }
            Ok(values.map(|x| 1. / (1. + (-x).exp())))
        };
        let on = prob(0)?;
        let sus = prob(1)?;
        drop(feed);
        self.states = outputs.into_iter().skip(2).map(|(_, x)| x).collect();
        let mut count = 0;
        for (i, k) in self.keys.iter_mut().enumerate() {
            if on[i] < ONSET / 2. {
                k.blocked = false
            }
            k.quiet = if sus[i] < 0.35 {
                k.quiet.saturating_add(1)
            } else {
                0
            };
            if k.held && k.quiet >= 8 {
                k.held = false;
                event(i as u8 + 36, false)
            }
            count += usize::from(k.held);
        }
        let mut order: [usize; P] = std::array::from_fn(|i| i);
        order.sort_unstable_by(|&i, &j| on[j].total_cmp(&on[i]));
        for i in order {
            if on[i] < ONSET {
                break;
            }
            let k = &mut self.keys[i];
            if k.blocked {
                continue;
            }
            if k.held {
                event(i as u8 + 36, false)
            } else if count >= 6 {
                continue;
            } else {
                count += 1
            }
            *k = Key {
                held: true,
                blocked: true,
                quiet: 0,
            };
            event(i as u8 + 36, true);
        }
        Ok(())
    }
}

use crossbeam_queue::ArrayQueue;
use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::Duration,
};

struct Shared {
    epoch: AtomicU64,
    stop: AtomicBool,
    audio: ArrayQueue<(u64, [f32; 256])>,
    results: ArrayQueue<(u64, Changes)>,
}
pub(crate) type Changes = [(u8, bool, f32); 12];
pub(crate) struct Worker {
    shared: Arc<Shared>,
    handle: Option<thread::JoinHandle<()>>,
    block: [f32; 256],
    pos: usize,
    epoch: u64,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
impl Worker {
    #[cfg(test)]
    pub(crate) fn simulated() -> Self {
        let shared = Arc::new(Shared {
            epoch: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            audio: ArrayQueue::new(4),
            results: ArrayQueue::new(4),
        });
        let q = shared.clone();
        let handle = thread::spawn(move || {
            while !q.stop.load(Ordering::Acquire) {
                thread::yield_now();
            }
        });
        Self {
            shared,
            handle: Some(handle),
            block: [0.; 256],
            pos: 0,
            epoch: 0,
        }
    }
    #[cfg(test)]
    pub(crate) fn inject_attack(&self, peak: f32) {
        let mut changes = [(0, false, 0.); 12];
        changes[0] = (60, true, peak);
        self.shared.results.push((self.epoch, changes)).unwrap();
    }
    #[cfg(test)]
    pub(crate) fn stop_for_test(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        while !self.handle.as_ref().unwrap().is_finished() {
            thread::yield_now();
        }
    }

    pub(crate) fn start(root: &Path, max_block: usize) -> Result<Self> {
        // Reserve one host callback plus headroom for the previous callback.
        let capacity = (2 * max_block.div_ceil(256)).max(4);
        if capacity > 8192 {
            return Err("host block size exceeds the inference queue memory limit".into());
        }
        let mut model = Model::load(root, 4)?;
        for _ in 0..80 {
            model.step(&[0.; 128], |_, _| {})?;
        }
        let mut warm = Vec::new();
        for state in &model.states {
            let (shape, values) = state.try_extract_tensor::<f32>()?;
            warm.push((shape.to_vec(), values.to_vec()));
        }
        let shared = Arc::new(Shared {
            epoch: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            audio: ArrayQueue::new(capacity),
            results: ArrayQueue::new(capacity),
        });
        let q = shared.clone();
        let handle = thread::Builder::new()
            .name("gt2midi-ort".into())
            .spawn(move || {
                let mut generation = 0;
                let mut samples = [0.; 296];
                while !q.stop.load(Ordering::Acquire) {
                    let Some((epoch, block)) = q.audio.pop() else {
                        thread::sleep(Duration::from_micros(200));
                        continue;
                    };
                    if epoch != q.epoch.load(Ordering::Acquire) {
                        continue;
                    }
                    if generation != epoch {
                        generation = epoch;
                        samples.fill(0.);
                        model.front.history.fill(0.);
                        model.keys = std::array::from_fn(|_| Key::default());
                        for (state, (shape, values)) in model.states.iter_mut().zip(&warm) {
                            let Ok(t) = Tensor::from_array((shape.clone(), values.clone())) else {
                                return;
                            };
                            *state = t.into_dyn();
                        }
                    }
                    samples.copy_within(256.., 0);
                    samples[40..].copy_from_slice(&block);
                    let x = std::array::from_fn(|i| halfband(&samples[2 * i..2 * i + 41]));
                    let peak = block.into_iter().map(f32::abs).fold(0., f32::max);
                    let mut changes = [(0, false, 0.); 12];
                    let mut len = 0;
                    if model
                        .step(&x, |note, on| {
                            changes[len] = (note, on, peak);
                            len += 1;
                        })
                        .is_err()
                    {
                        return;
                    }
                    if len > 0 && q.results.push((epoch, changes)).is_err() {
                        // A lost release invalidates this generation.
                        q.epoch
                            .compare_exchange(
                                epoch,
                                epoch.wrapping_add(1),
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            )
                            .ok();
                    }
                }
            })?;
        Ok(Self {
            shared,
            handle: Some(handle),
            block: [0.; 256],
            pos: 0,
            epoch: 0,
        })
    }
    pub(crate) fn reset(&mut self) {
        self.epoch = self
            .shared
            .epoch
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        self.pos = 0;
    }
    pub(crate) fn push(&mut self, x: f32) -> bool {
        self.block[self.pos] = x;
        self.pos += 1;
        if self.pos < 256 {
            return true;
        }
        self.pos = 0;
        self.shared.audio.push((self.epoch, self.block)).is_ok()
    }
    pub(crate) fn running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }
    pub(crate) fn capacity(&self) -> usize {
        self.shared.results.capacity()
    }
    pub(crate) fn poll(&self) -> std::result::Result<Option<Changes>, ()> {
        if self.shared.epoch.load(Ordering::Acquire) != self.epoch {
            return Err(());
        }
        for _ in 0..self.capacity() {
            let Some((epoch, changes)) = self.shared.results.pop() else {
                break;
            };
            if epoch == self.epoch {
                return Ok(Some(changes));
            }
        }
        Ok(None)
    }
}

// 41-tap Kaiser half-band, 20 samples of group delay at 48 kHz.
pub fn halfband(samples: &[f32]) -> f32 {
    let odd = [
        0.31670035,
        -0.1009302,
        0.055288285,
        -0.03434018,
        0.02202312,
        -0.013989973,
        0.008556559,
        -0.0048948345,
        0.0025089667,
        -0.0010514588,
    ];
    let mut y = samples[20] * 0.50025874;
    for (k, c) in odd.iter().enumerate() {
        let d = 2 * k + 1;
        y += c * (samples[20 - d] + samples[20 + d]);
    }
    y
}
