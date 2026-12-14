use super::{render, Document, Frame, Rendered, Result};
use std::{collections::VecDeque, path::PathBuf, sync::{Arc, Condvar, Mutex}};

const MAX_FRAMES: usize = 6;
const MAX_BYTES: usize = 64 * 1024 * 1024;

// At whole-page fit the two offsets cannot change any pixels. Keep them
// in the live viewport for future zooms, but share the cached raster.
fn key(mut f: Frame) -> Frame {
    if f.zoom == 0 && !f.fit_width {
        f.x = 5000;
        f.y = 0;
    }
    f
}

pub(super) struct FrameCache {
    recent: VecDeque<(Frame, Rendered)>,
    prefetch: Prefetch,
}

impl FrameCache {
    pub(super) fn new(file: PathBuf, format: &str) -> Self {
        Self { recent: VecDeque::new(), prefetch: Prefetch::start(file, format.to_owned()) }
    }

    pub(super) fn get(&mut self, doc: &Document, frame: Frame, format: &str) -> Result<Rendered> {
        let frame = key(frame);
        if let Some(i) = self.recent.iter().position(|(k,_)| *k == frame) {
            return Ok(self.recent.remove(i).unwrap().1);
        }
        if let Some(image) = self.prefetch.get(frame) { return Ok(image); }
        render(doc, frame, format)
    }

    pub(super) fn remember(&mut self, f: Frame, image: Rendered, backwards: bool, count: usize) {
        // Bound retained allocations even for noisy, multi-megabyte Sixel frames.
        if image.bytes.capacity() <= MAX_BYTES {
            self.recent.push_front((key(f), image));
            let mut remaining = MAX_BYTES;
            self.recent.truncate(MAX_FRAMES);
            let keep = self.recent.iter().take_while(|(_,r)| {
                let Some(left) = remaining.checked_sub(r.bytes.capacity()) else { return false };
                remaining = left;
                true
            }).count();
            self.recent.truncate(keep);
        }
        let page = if backwards { f.page.checked_sub(1) } else { f.page.checked_add(1) };
        let next = page.filter(|p| f.zoom == 0 && (1..=count).contains(p))
            .map(|page| key(Frame { page, y: if backwards { 10000 } else { 0 }, ..f }))
            .filter(|next| !self.recent.iter().any(|(k,_)| k == next));
        self.prefetch.schedule(next);
    }
}

// Only one speculative render runs. A new request replaces stale queued work;
// foreground rendering doesn't wait on a prefetch for a different page.
#[derive(Default)]
struct PrefetchState {
    queued: Option<Frame>,
    active: Option<Frame>,
    ready: Option<(Frame, Rendered)>,
    done: bool,
}
struct Prefetch(Arc<(Mutex<PrefetchState>, Condvar)>, Option<std::thread::JoinHandle<()>>);
impl Prefetch {
    fn start(file: PathBuf, format: String) -> Self {
        let shared = Arc::new((Mutex::new(PrefetchState::default()), Condvar::new()));
        let worker = Arc::clone(&shared);
        let handle = std::thread::spawn(move || {
            let (lock, cv) = &*worker;
            let mut doc = None;
            loop {
                let mut state = cv.wait_while(lock.lock().unwrap(), |s| !s.done && s.queued.is_none()).unwrap();
                if state.done { break; }
                let frame = state.queued.take().unwrap();
                state.active = Some(frame);
                drop(state);
                if doc.is_none() { doc = Document::open(&file).ok(); }
                let rendered = doc.as_ref().and_then(|d| render(d, frame, &format).ok());
                let mut state = lock.lock().unwrap();
                state.active = None;
                if let Some(bytes) = rendered.filter(|r| r.bytes.capacity() <= MAX_BYTES) { state.ready = Some((frame, bytes)); }
                cv.notify_all();
            }
        });
        Self(shared, Some(handle))
    }
    fn get(&self, frame: Frame) -> Option<Rendered> {
        let (lock, cv) = &*self.0;
        let mut s = lock.lock().unwrap();
        // Removing the queued request avoids starting it while foreground renders it.
        if s.queued == Some(frame) { s.queued = None; }
        if s.active == Some(frame) {
            s = cv.wait_while(s, |s| s.active == Some(frame)).unwrap();
        }
        if s.ready.as_ref().is_some_and(|(f,_)| *f == frame) {
            s.ready.take().map(|(_,bytes)| bytes)
        } else { None }
    }
    fn schedule(&self, next: Option<Frame>) {
        let (lock, cv) = &*self.0;
        let mut s = lock.lock().unwrap();
        s.queued = None;
        if !s.ready.as_ref().is_some_and(|(f,_)| Some(*f) == next) { s.ready = None; }
        if next.is_some() && s.active != next && s.ready.is_none() {
            s.queued = next;
            cv.notify_one();
        }
    }
}
impl Drop for Prefetch {
    fn drop(&mut self) {
        let (lock,cv) = &*self.0;
        lock.lock().unwrap().done = true;
        cv.notify_one();
        // Finish native rendering before process-wide library teardown.
        if let Some(handle) = self.1.take() { let _ = handle.join(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Area;

    fn frame(page: usize) -> Frame {
        Frame { inset:0, page, cols:100, rows:40, zoom:0, x:5000, y:0,
            fit_width:false, compact:false, cell_w:10, cell_h:20 }
    }

    #[test]
    fn only_whole_page_fit_ignores_offsets() {
        let f = frame(2);
        assert_eq!(key(Frame { y:10000, x:0, ..f }), key(f));
        for f in [Frame { zoom:1, ..f }, Frame { fit_width:true, ..f }] {
            assert_ne!(key(Frame { y:10000, ..f }), key(f));
        }
    }

    #[test]
    fn recent_views_evict_the_oldest() {
        let mut cache = FrameCache::new(PathBuf::new(), "kitty");
        for page in 1..=MAX_FRAMES+1 {
            let image = Rendered { area:Area { left:1,width:1,height:1 }, full:(1,1),
                bytes:vec![0], scroll_step:0, pan_step:0 };
            cache.remember(Frame { zoom:1, ..frame(page) }, image, false, MAX_FRAMES+1);
        }
        assert_eq!(cache.recent.len(), MAX_FRAMES);
        assert_eq!(cache.recent.back().unwrap().0.page, 2);
    }
}
